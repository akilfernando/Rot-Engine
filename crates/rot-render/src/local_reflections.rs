//! Shared local specular cubemaps and per-view, per-instance reflection influences.
use super::{frustum, ibl_gpu, occlusion, DrawGroup, Instance, SharedResources};
use glam::{DVec3, Mat4, Vec3};
use rot_assets::{ResourcePin, Texture, TextureFormat};
use rot_scene::ResolvedReflectionProbe;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Weak},
};
use wgpu::util::DeviceExt;

const MAX_MAPS: u32 = 32;
const MAX_IDENTITIES: usize = 1024;
const SOURCE_EDGE: u32 = 512;
pub(super) const PACKET_BYTES: u64 = size_of::<[f32; 4]>() as u64;

#[derive(Default)]
pub(super) struct Plan {
    probes: Vec<Probe>,
    images: Vec<Arc<Texture>>,
}

struct Probe {
    center: DVec3,
    radius: f64,
    blend: f64,
    image: usize,
    direction: [f32; 2],
    intensity: f32,
}

impl Plan {
    pub(super) fn new(
        probes: &[ResolvedReflectionProbe],
        textures: &BTreeMap<String, Arc<Texture>>,
    ) -> Self {
        if probes.is_empty() {
            return Self::default();
        }
        let mut plan = Self::default();
        let mut images = BTreeMap::new();
        let mut probes: Vec<_> = probes.iter().collect();
        probes.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        for resolved in probes {
            let probe = &resolved.probe;
            let Some(id) = probe.panorama.as_deref() else {
                continue;
            };
            let Some(texture) = textures
                .get(id)
                .filter(|t| t.format == TextureFormat::Rgba16Float)
            else {
                continue;
            };
            let image = *images.entry(id).or_insert_with(|| {
                plan.images.push(Arc::clone(texture));
                plan.images.len() - 1
            });
            let (sin, cos) = probe.yaw_degrees.to_radians().sin_cos();
            plan.probes.push(Probe {
                center: DVec3::from_array(resolved.center.map(f64::from)),
                radius: f64::from(probe.radius),
                blend: f64::from(probe.blend_distance),
                image,
                direction: [cos, sin],
                intensity: probe.intensity,
            });
        }
        plan
    }

    pub(super) fn images(&self) -> &[Arc<Texture>] {
        &self.images
    }

    /// What a kept image compares (`still_image`).
    pub(super) fn sum(&self, sum: &mut crate::still_image::Sum) {
        for probe in &self.probes {
            sum.bytes(&probe.center.to_array());
            sum.bytes(&[probe.radius, probe.blend]);
            sum.bytes(&[probe.direction[0], probe.direction[1], probe.intensity]);
            sum.add(probe.image);
        }
        for image in &self.images {
            sum.shared(image);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.probes.is_empty()
    }

    fn influences(&self, point: Vec3, slots: &[Option<u32>], table: usize) -> [f32; 4] {
        let point = point.as_dvec3();
        let mut best = [(0usize, 0.0), (0, 0.0)];
        for (index, probe) in self.probes.iter().enumerate() {
            if slots[probe.image].is_none() {
                continue;
            }
            let distance_sq = point.distance_squared(probe.center);
            if distance_sq >= probe.radius * probe.radius {
                continue;
            }
            let inner = probe.radius - probe.blend;
            let weight = if distance_sq <= inner * inner {
                1.0
            } else {
                let t = ((probe.radius - distance_sq.sqrt()) / probe.blend).clamp(0.0, 1.0);
                (t * t * (3.0 - 2.0 * t)) as f32
            };
            // The list is in stable ID order, so the first equal weight wins.
            if weight > best[0].1 {
                best[1] = best[0];
                best[0] = (index, weight);
            } else if weight > best[1].1 {
                best[1] = (index, weight);
            }
        }
        let scale = (best[0].1 + best[1].1).max(1.0);
        [
            (table + best[0].0) as f32,
            (table + best[1].0) as f32,
            best[0].1 / scale,
            best[1].1 / scale,
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn packets(
        &self,
        slots: &[Option<u32>],
        resources: &SharedResources,
        groups: &[DrawGroup],
        skin_matrices: &[Mat4],
        color_ranges: &occlusion::ColorRanges,
        total_instances: usize,
        packets: &mut Vec<[f32; 4]>,
    ) {
        packets.clear();
        packets.reserve(total_instances + self.probes.len());
        for group in groups {
            let mesh = resources.builtins.group_mesh(group, &resources.meshes);
            let [mut min, mut max] = mesh.bounds;
            if let Some([lo, hi]) = group.lod_bounds {
                min = min.min(lo);
                max = max.max(hi);
            }
            let center = (min + max) * 0.5;
            let joint_bounds = mesh
                .skin
                .as_ref()
                .and(group.mesh.as_deref())
                .and_then(frustum::mesh_joint_bounds);
            packets.extend(group.instances.iter().map(|instance| {
                if instance.response[0] != 1.0 {
                    return [0.0; 4];
                }
                let center = world_center(instance, center, joint_bounds.as_deref(), skin_matrices);
                self.influences(center, slots, total_instances)
            }));
        }
        debug_assert_eq!(packets.len() + color_ranges.appended.len(), total_instances);
        debug_assert_eq!(
            color_ranges.appended_sources.len(),
            color_ranges.appended.len()
        );
        for &source in &color_ranges.appended_sources {
            packets.push(packets[source as usize]);
        }
        packets.extend(self.probes.iter().map(|probe| {
            let [cos, sin] = probe.direction;
            [
                slots[probe.image].unwrap_or(0) as f32,
                cos,
                sin,
                probe.intensity,
            ]
        }));
    }
}

pub(super) fn world_center(
    instance: &Instance,
    center: Vec3,
    joint_bounds: Option<&[Option<(Vec3, Vec3)>]>,
    skin_matrices: &[Mat4],
) -> Vec3 {
    let offset = instance.normal[0][3].to_bits() as usize;
    let len = crate::shape_gpu::joint_count(instance);
    if let Some((center, _)) = joint_bounds.and_then(|joint_bounds| {
        frustum::skinned_world_aabb(joint_bounds, skin_matrices.get(offset..offset + len)?)
    }) {
        return center;
    }
    Mat4::from_cols_array_2d(&instance.model).transform_point3(center)
}

type Fingerprint = [(u32, u32, [u8; 32])];

struct Resident {
    fingerprint: Arc<Fingerprint>,
    used_at: u64,
}

struct Identity {
    source: Weak<Texture>,
    fingerprint: Arc<Fingerprint>,
    slot: Option<u32>,
}

#[derive(Default)]
pub(super) struct Cache {
    atlas: Option<Atlas>,
    /// Number of actual GGX map passes (one bake includes all faces and mips).
    pub(super) bakes: u64,
}

struct Atlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    entries: Vec<Option<Resident>>,
    identities: HashMap<usize, Identity>,
    frame: u64,
}

impl Cache {
    pub(super) fn view(&self) -> Option<&wgpu::TextureView> {
        self.atlas.as_ref().map(|atlas| &atlas.view)
    }

    pub(super) fn clear(&mut self) {
        self.atlas = None;
    }

    pub(super) fn bytes(&self) -> u64 {
        self.atlas.as_ref().map_or(0, |atlas| {
            let pixels: u64 = (0..ibl_gpu::CUBE_MIPS)
                .map(|mip| u64::from((ibl_gpu::CUBE_SIZE >> mip).pow(2)))
                .sum();
            pixels * 6 * 8 * atlas.entries.len() as u64
        })
    }

    pub(super) fn admit(
        &mut self,
        device: &wgpu::Device,
        frame: u64,
        images: &[Arc<Texture>],
        mut bake: impl FnMut(&Texture, usize, &wgpu::Texture, u32) -> bool,
    ) -> Vec<Option<u32>> {
        let capacity = (device.limits().max_texture_array_layers / 6).min(MAX_MAPS);
        let mut slots = vec![None; images.len()];
        if capacity == 0 {
            return slots;
        }
        let atlas = self
            .atlas
            .get_or_insert_with(|| Atlas::new(device, capacity));
        atlas.frame = frame;

        // Protect every already-resident image used by this view before
        // uploading any new image. Later views share this frame's protection
        // and fall back when their combined requests exceed device capacity.
        for (image, slot) in images.iter().zip(&mut slots) {
            *slot = atlas.find_identity(image);
        }
        for (image, slot) in images
            .iter()
            .zip(&mut slots)
            .filter(|(_, slot)| slot.is_none())
        {
            let Some(fingerprint) = atlas.fingerprint(image) else {
                continue;
            };
            let first_level = image.mips.len() - fingerprint.len();
            if let Some(found) = atlas.find_content(image, &fingerprint) {
                *slot = Some(found);
                continue;
            }
            let Some(index) = atlas.victim() else {
                continue;
            };
            if bake(image, first_level, &atlas.texture, index) {
                for identity in atlas.identities.values_mut() {
                    if identity.slot == Some(index) {
                        identity.slot = None;
                    }
                }
                atlas.entries[index as usize] = Some(Resident {
                    fingerprint,
                    used_at: atlas.frame,
                });
                atlas.remember_slot(image, index);
                *slot = Some(index);
                self.bakes += 1;
            }
        }
        slots
    }
}

impl Atlas {
    fn new(device: &wgpu::Device, capacity: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("local reflection cubes"),
            size: wgpu::Extent3d {
                width: ibl_gpu::CUBE_SIZE,
                height: ibl_gpu::CUBE_SIZE,
                depth_or_array_layers: capacity * 6,
            },
            mip_level_count: ibl_gpu::CUBE_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self {
            texture,
            view,
            entries: (0..capacity).map(|_| None).collect(),
            identities: HashMap::new(),
            frame: 0,
        }
    }

    fn find_identity(&mut self, image: &Arc<Texture>) -> Option<u32> {
        let slot = self.identities.get(&(Arc::as_ptr(image) as usize))?.slot?;
        self.entries[slot as usize].as_mut()?.used_at = self.frame;
        Some(slot)
    }

    fn find_content(&mut self, image: &Arc<Texture>, fingerprint: &Fingerprint) -> Option<u32> {
        let (index, entry) = self
            .entries
            .iter_mut()
            .enumerate()
            .find_map(|(index, slot)| {
                let entry = slot.as_mut()?;
                (entry.fingerprint.as_ref() == fingerprint).then_some((index, entry))
            })?;
        entry.used_at = self.frame;
        let slot = index as u32;
        self.remember_slot(image, slot);
        Some(slot)
    }

    fn fingerprint(&mut self, image: &Arc<Texture>) -> Option<Arc<Fingerprint>> {
        let id = Arc::as_ptr(image) as usize;
        if let Some(identity) = self.identities.get(&id) {
            return Some(Arc::clone(&identity.fingerprint));
        }
        let first = image
            .mips
            .iter()
            .position(|mip| mip.width.max(mip.height) <= SOURCE_EDGE)?;
        let fingerprint: Arc<Fingerprint> = image.mips[first..]
            .iter()
            .map(|mip| {
                (
                    mip.width,
                    mip.height,
                    ResourcePin::texture(&mip.bytes, image.role).source_sha256(),
                )
            })
            .collect();
        if self.identities.len() >= MAX_IDENTITIES {
            self.identities
                .retain(|_, identity| identity.source.strong_count() != 0);
            if self.identities.len() >= MAX_IDENTITIES {
                self.identities.clear();
            }
        }
        self.identities.insert(
            id,
            Identity {
                source: Arc::downgrade(image),
                fingerprint: Arc::clone(&fingerprint),
                slot: None,
            },
        );
        Some(fingerprint)
    }

    fn remember_slot(&mut self, image: &Arc<Texture>, slot: u32) {
        if let Some(identity) = self.identities.get_mut(&(Arc::as_ptr(image) as usize)) {
            identity.slot = Some(slot);
        }
    }

    fn victim(&self) -> Option<u32> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| match entry {
                None => Some((index as u32, 0)),
                Some(entry) if entry.used_at != self.frame => Some((index as u32, entry.used_at)),
                _ => None,
            })
            .min_by_key(|&(_, used_at)| used_at)
            .map(|(index, _)| index)
    }
}

pub(super) struct View {
    dummy_cube: wgpu::TextureView,
    dummy_packets: wgpu::Buffer,
    atlas_view: Option<wgpu::TextureView>,
    packets: Option<(wgpu::Buffer, usize)>,
    uploaded: Vec<[f32; 4]>,
    scratch: Vec<[f32; 4]>,
    pub(super) enabled: bool,
    pub(super) unavailable: usize,
}

impl View {
    pub(super) fn new(dummy_cube: wgpu::TextureView, dummy_packets: wgpu::Buffer) -> Self {
        Self {
            dummy_cube,
            dummy_packets,
            atlas_view: None,
            packets: None,
            uploaded: Vec::new(),
            scratch: Vec::new(),
            enabled: false,
            unavailable: 0,
        }
    }

    pub(super) fn dummy_packets(device: &wgpu::Device) -> wgpu::Buffer {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("empty local reflection packets"),
            contents: bytemuck::bytes_of(&[0.0_f32; 4]),
            usage: wgpu::BufferUsages::STORAGE,
        })
    }

    pub(super) fn cube_view(&self) -> &wgpu::TextureView {
        self.atlas_view.as_ref().unwrap_or(&self.dummy_cube)
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        self.packets
            .as_ref()
            .map_or(&self.dummy_packets, |(buffer, _)| buffer)
    }

    pub(super) fn disable(&mut self) -> bool {
        self.enabled = false;
        self.unavailable = 0;
        self.uploaded.clear();
        let had_packets = self.packets.take().is_some();
        let had_atlas = self.atlas_view.take().is_some();
        had_packets || had_atlas
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: &Plan,
        slots: &[Option<u32>],
        resources: &SharedResources,
        groups: &[DrawGroup],
        skin_matrices: &[Mat4],
        color_ranges: &occlusion::ColorRanges,
        total_instances: usize,
    ) -> bool {
        let unavailable = slots.iter().filter(|slot| slot.is_none()).count();
        let capacity = total_instances + plan.probes.len();
        let limits = device.limits();
        let max = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let Some(bytes) = capacity
            .checked_mul(PACKET_BYTES as usize)
            .map(|n| n as u64)
        else {
            self.disable();
            return false;
        };
        if bytes > max || capacity > (1 << 24) {
            if self.unavailable != slots.len() {
                log::warn!("Local reflections skipped: instance influence buffer exceeds the device storage binding size.");
            }
            self.enabled = false;
            self.unavailable = slots.len();
            return false;
        }
        if unavailable != 0 && unavailable != self.unavailable {
            log::warn!("{unavailable} local reflection panorama(s) exceed the available cube layers or have invalid GPU input. Their influence uses the sky fallback.");
        }
        self.unavailable = unavailable;
        self.enabled = unavailable < slots.len();
        if !self.enabled {
            return false;
        }
        let mut changed = false;
        let atlas = resources
            .ibl_shared
            .local
            .view()
            .expect("resident local atlas");
        if self.atlas_view.as_ref() != Some(atlas) {
            self.atlas_view = Some(atlas.clone());
            changed = true;
        }
        if self
            .packets
            .as_ref()
            .is_none_or(|(_, previous)| *previous < capacity)
        {
            let allocation = capacity.next_power_of_two();
            let allocation = allocation.min((max / PACKET_BYTES) as usize);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("local reflection per-instance influences and probe parameters"),
                size: allocation as u64 * PACKET_BYTES,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.packets = Some((buffer, allocation));
            changed = true;
        }
        plan.packets(
            slots,
            resources,
            groups,
            skin_matrices,
            color_ranges,
            total_instances,
            &mut self.scratch,
        );
        if self.uploaded != self.scratch {
            queue.write_buffer(self.buffer(), 0, bytemuck::cast_slice(&self.scratch));
            std::mem::swap(&mut self.uploaded, &mut self.scratch);
        }
        changed
    }
}
