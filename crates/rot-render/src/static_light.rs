//! Baked indirect light on static scenery: per-view, per-instance rows and
//! the bake's values. The vertex stage reads each vertex's baked value or
//! lightmap coordinate; the fragment stage blends lightmap texels.
//!
//! The rows buffer is `array<u32>`: row 0 is 1 when the view draws a bake,
//! then two rows per instance: the texel of its first vertex or [`NONE`],
//! and the row of its lightmap or [`NONE`]. A lightmap's rows hold its first
//! texel, its width and height as two 16-bit halves, then two `f32` words
//! per vertex: its lightmap coordinate in texels, or [`NONE`] where the
//! vertex keeps its per-vertex value. The values buffer is the bake
//! texture's RGBA16F texels, two words each.
use super::occlusion;
use crate::lightmap_layout;
use std::{collections::HashMap, sync::Arc};

/// An instance without baked light.
pub(super) const NONE: u32 = u32::MAX;
const ROW_BYTES: u64 = size_of::<u32>() as u64;

/// One drawn instance's bake: its first texel and its lightmap, by index
/// into [`Plan`]'s lightmaps, or [`NONE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub start: u32,
    pub map: u32,
}

impl Row {
    pub(super) const NONE: Self = Self {
        start: NONE,
        map: NONE,
    };
}

/// A mesh a lightmap was laid out on.
#[derive(Clone, Debug)]
pub(super) enum MeshRef {
    Shared(Arc<rot_assets::Mesh>),
    Cube,
}

impl MeshRef {
    fn mesh(&self) -> &rot_assets::Mesh {
        match self {
            Self::Shared(mesh) => mesh,
            Self::Cube => rot_scene::builtin_cube(),
        }
    }

    fn key(&self) -> usize {
        self.mesh() as *const rot_assets::Mesh as usize
    }
}

/// One renderer's lightmap as the frame draws it.
#[derive(Clone, Debug)]
pub(super) struct Lightmap {
    pub mesh: MeshRef,
    pub entry: rot_scene::BakedLightmap,
}

/// Lightmaps of one frame's instances, each once.
#[derive(Default)]
pub(super) struct Lightmaps {
    maps: Vec<Lightmap>,
    index: HashMap<(usize, u32), u32>,
}

impl Lightmaps {
    /// The index of a renderer's lightmap.
    pub(super) fn add(&mut self, mesh: MeshRef, entry: rot_scene::BakedLightmap) -> u32 {
        let key = (mesh.key(), entry.offset);
        *self.index.entry(key).or_insert_with(|| {
            self.maps.push(Lightmap { mesh, entry });
            (self.maps.len() - 1) as u32
        })
    }
}

/// A frame's bake: its texture, each instance's rows and its lightmaps.
#[derive(Default)]
pub(super) struct Plan {
    texture: Option<Arc<rot_assets::Texture>>,
    rows: Vec<Row>,
    lightmaps: Vec<Lightmap>,
}

impl Plan {
    /// `rows` holds one entry per instance, in draw order.
    pub(super) fn new(
        texture: Option<Arc<rot_assets::Texture>>,
        rows: Vec<Row>,
        lightmaps: Lightmaps,
    ) -> Self {
        if texture.is_none() || rows.iter().all(|row| row.start == NONE) {
            return Self::default();
        }
        Self {
            texture,
            rows,
            lightmaps: lightmaps.maps,
        }
    }

    /// What a kept image compares (`still_image`).
    pub(super) fn sum(&self, sum: &mut crate::still_image::Sum) {
        if let Some(texture) = &self.texture {
            sum.shared(texture);
        }
        for row in &self.rows {
            sum.add((row.start, row.map));
        }
        for lightmap in &self.lightmaps {
            match &lightmap.mesh {
                MeshRef::Shared(mesh) => sum.shared(mesh),
                MeshRef::Cube => sum.add(0_u8),
            }
            sum.printed(&lightmap.entry);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.texture.is_none()
    }

    /// The header, two rows per instance, copies for occlusion's appended
    /// instances, then each lightmap's rows. `coords` holds each lightmap's
    /// coordinate rows, or None where it draws per-vertex.
    fn rows(
        &self,
        appended_sources: &[u32],
        total_instances: usize,
        coords: &[Option<Arc<Coords>>],
        rows: &mut Vec<u32>,
    ) {
        rows.clear();
        rows.reserve(1 + 2 * total_instances);
        rows.push(1);
        let mut at = (1 + 2 * total_instances) as u32;
        let starts: Vec<u32> = coords
            .iter()
            .map(|coords| {
                coords.as_ref().map_or(NONE, |coords| {
                    let start = at;
                    at += 2 + coords.words.len() as u32;
                    start
                })
            })
            .collect();
        for row in &self.rows {
            let map = starts.get(row.map as usize).copied().unwrap_or(NONE);
            rows.extend_from_slice(&[row.start, if row.start == NONE { NONE } else { map }]);
        }
        rows.resize(1 + 2 * (total_instances - appended_sources.len()), NONE);
        for &source in appended_sources {
            let at = 1 + 2 * source as usize;
            rows.extend_from_slice(&[rows[at], rows[at + 1]]);
        }
        debug_assert_eq!(rows.len(), 1 + 2 * total_instances);
        for (map, coords) in self.lightmaps.iter().zip(coords) {
            if let Some(coords) = coords {
                let entry = map.entry;
                rows.extend_from_slice(&[entry.offset, entry.width | entry.height << 16]);
                rows.extend_from_slice(&coords.words);
            }
        }
    }
}

/// A lightmap's coordinate rows, two words per vertex.
pub(super) struct Coords {
    words: Vec<u32>,
}

/// Lay out a renderer's lightmap again from its mesh and density. None when
/// the layout no longer has the stored size: that renderer draws per-vertex.
fn coords(map: &Lightmap) -> Option<Coords> {
    let entry = map.entry;
    let layout = lightmap_layout::layout(map.mesh.mesh(), entry.density).ok()?;
    if layout.width != entry.width || layout.height != entry.height {
        return None;
    }
    let mut words = Vec::with_capacity(2 * layout.coords.len());
    for coord in &layout.coords {
        match coord {
            Some([x, y]) => words.extend_from_slice(&[x.to_bits(), y.to_bits()]),
            None => words.extend_from_slice(&[NONE, NONE]),
        }
    }
    Some(Coords { words })
}

/// A mesh's address with the bits of a lightmap's density, width and height.
type CoordKey = (usize, [u32; 5]);

/// Lightmap layouts already made, kept while their meshes are alive.
#[derive(Default)]
struct CoordCache(HashMap<CoordKey, (MeshRef, Option<Arc<Coords>>)>);

impl CoordCache {
    fn get(&mut self, map: &Lightmap) -> Option<Arc<Coords>> {
        let entry = map.entry;
        let key = (
            map.mesh.key(),
            [
                entry.density[0].to_bits(),
                entry.density[1].to_bits(),
                entry.density[2].to_bits(),
                entry.width,
                entry.height,
            ],
        );
        self.0
            .entry(key)
            .or_insert_with(|| (map.mesh.clone(), coords(map).map(Arc::new)))
            .1
            .clone()
    }

    /// Forget meshes nothing else holds.
    fn trim(&mut self) {
        self.0.retain(|_, (mesh, _)| match mesh {
            MeshRef::Shared(mesh) => Arc::strong_count(mesh) > 1,
            MeshRef::Cube => true,
        });
    }
}

pub(super) struct View {
    dummy: wgpu::Buffer,
    rows: Option<(wgpu::Buffer, usize)>,
    values: Option<(wgpu::Buffer, Arc<rot_assets::Texture>)>,
    uploaded: Vec<u32>,
    scratch: Vec<u32>,
    cache: CoordCache,
    pub(super) enabled: bool,
}

impl View {
    /// `dummy` starts with a zero word: a header that says there is no bake.
    pub(super) fn new(dummy: wgpu::Buffer) -> Self {
        Self {
            dummy,
            rows: None,
            values: None,
            uploaded: Vec::new(),
            scratch: Vec::new(),
            cache: CoordCache::default(),
            enabled: false,
        }
    }

    pub(super) fn rows_buffer(&self) -> &wgpu::Buffer {
        self.rows.as_ref().map_or(&self.dummy, |(buffer, _)| buffer)
    }

    pub(super) fn values_buffer(&self) -> &wgpu::Buffer {
        self.values
            .as_ref()
            .map_or(&self.dummy, |(buffer, _)| buffer)
    }

    /// Returns whether the bound buffers changed.
    pub(super) fn disable(&mut self) -> bool {
        self.enabled = false;
        self.uploaded.clear();
        self.cache.trim();
        let rows = self.rows.take().is_some();
        let values = self.values.take().is_some();
        rows || values
    }

    /// Returns whether the bound buffers changed.
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: &Plan,
        color_ranges: &occlusion::ColorRanges,
        total_instances: usize,
    ) -> bool {
        let Some(texture) = plan.texture.as_ref() else {
            return self.disable();
        };
        let values = texture.mips.first().map_or(&[][..], |mip| &mip.bytes);
        let limits = device.limits();
        let max = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        if self.cache.0.len() > 2 * plan.lightmaps.len() + 16 {
            self.cache.trim();
        }
        let coords: Vec<_> = plan
            .lightmaps
            .iter()
            .map(|map| self.cache.get(map))
            .collect();
        let rows = 1
            + 2 * total_instances
            + coords
                .iter()
                .flatten()
                .map(|coords| 2 + coords.words.len())
                .sum::<usize>();
        if texture.format != rot_assets::TextureFormat::Rgba16Float
            || values.is_empty()
            || values.len() as u64 > max
            || rows as u64 * ROW_BYTES > max
        {
            if self.enabled {
                log::warn!("Baked lighting skipped: its texture does not fit this device.");
            }
            return self.disable();
        }
        self.enabled = true;
        let mut changed = false;
        if self
            .rows
            .as_ref()
            .is_none_or(|(_, previous)| *previous < rows)
        {
            let allocation = rows.next_power_of_two().min((max / ROW_BYTES) as usize);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("baked lighting rows per instance and lightmap"),
                size: allocation as u64 * ROW_BYTES,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.rows = Some((buffer, allocation));
            self.uploaded.clear();
            changed = true;
        }
        if self
            .values
            .as_ref()
            .is_none_or(|(_, uploaded)| !Arc::ptr_eq(uploaded, texture))
        {
            use wgpu::util::DeviceExt;
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("baked lighting values"),
                contents: values,
                usage: wgpu::BufferUsages::STORAGE,
            });
            self.values = Some((buffer, Arc::clone(texture)));
            changed = true;
        }
        plan.rows(
            &color_ranges.appended_sources,
            total_instances,
            &coords,
            &mut self.scratch,
        );
        if self.uploaded != self.scratch {
            queue.write_buffer(self.rows_buffer(), 0, bytemuck::cast_slice(&self.scratch));
            std::mem::swap(&mut self.uploaded, &mut self.scratch);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture() -> Arc<rot_assets::Texture> {
        Arc::new(rot_assets::Texture {
            role: rot_assets::TextureRole::BaseColor,
            format: rot_assets::TextureFormat::Rgba16Float,
            width: 1,
            height: 1,
            mips: vec![rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: vec![0; 8],
            }],
            sampling: Default::default(),
        })
    }

    #[test]
    fn baked_lighting_rows_hold_a_header_each_instance_and_appended_copies() {
        let row = |start, map| Row { start, map };
        let entry = rot_scene::BakedLightmap {
            offset: 48,
            width: 30,
            height: 22,
            density: [4.0; 3],
        };
        let mut lightmaps = Lightmaps::default();
        assert_eq!(lightmaps.add(MeshRef::Cube, entry), 0);
        assert_eq!(lightmaps.add(MeshRef::Cube, entry), 0, "one per renderer");
        let plan = Plan::new(
            Some(texture()),
            vec![Row::NONE, row(24, NONE), row(0, 0)],
            lightmaps,
        );
        let coords = Arc::new(Coords {
            words: vec![1.5f32.to_bits(), 2.5f32.to_bits(), NONE, NONE],
        });
        let mut rows = Vec::new();
        plan.rows(&[2], 4, &[Some(Arc::clone(&coords))], &mut rows);
        let map = 1 + 2 * 4;
        assert_eq!(
            rows[..map],
            [1, NONE, NONE, 24, NONE, 0, map as u32, 0, map as u32]
        );
        assert_eq!(rows[map..map + 2], [48, 30 | 22 << 16]);
        assert_eq!(rows[map + 2..], coords.words);
        // Shadow-only rows past the drawn ones have none; a lightmap that no
        // longer lays out draws per-vertex.
        plan.rows(&[], 4, &[None], &mut rows);
        assert_eq!(rows, [1, NONE, NONE, 24, NONE, 0, NONE, NONE, NONE]);
        assert!(Plan::new(Some(texture()), vec![Row::NONE; 2], Lightmaps::default()).is_empty());
        assert!(Plan::new(None, vec![row(0, NONE)], Lightmaps::default()).is_empty());
    }

    #[test]
    fn baked_lighting_lays_a_lightmap_out_again_only_at_its_stored_size() {
        let density =
            crate::lightmap_layout::density(glam::Mat4::from_scale(glam::Vec3::splat(2.0)), 4.0);
        let layout = crate::lightmap_layout::layout(rot_scene::builtin_cube(), density).unwrap();
        let mut entry = rot_scene::BakedLightmap {
            offset: 24,
            width: layout.width,
            height: layout.height,
            density,
        };
        let mut cache = CoordCache::default();
        let coords = cache
            .get(&Lightmap {
                mesh: MeshRef::Cube,
                entry,
            })
            .expect("the same layout");
        assert_eq!(coords.words.len(), 2 * 24);
        assert_eq!(
            f32::from_bits(coords.words[0]),
            layout.coords[0].unwrap()[0]
        );
        entry.width += 1;
        assert!(cache
            .get(&Lightmap {
                mesh: MeshRef::Cube,
                entry,
            })
            .is_none());
    }

    #[test]
    fn baked_lighting_ignores_an_entry_whose_vertex_count_no_longer_matches() {
        use crate::{build_draw_groups, DrawScene, Mat4, Vec3};
        use rot_scene::{
            BakedLighting, BakedRenderer, MaterialResponse, Object, OpaqueMaterial, Scene,
            StaticRowsBuilder,
        };
        use std::collections::BTreeMap;

        let mut scene = Scene::empty("baked");
        scene.materials.insert(
            "stone".into(),
            OpaqueMaterial {
                response: MaterialResponse::Dielectric { roughness: 0.8 },
                ..Default::default()
            },
        );
        for (index, id) in ["kept", "changed", "moving", "unlit"]
            .into_iter()
            .enumerate()
        {
            let mut object = Object::cube(id, None);
            object.transform.translation = [index as f32 * 2.0 - 3.0, 0.0, 0.0];
            object.material = (id != "unlit").then(|| "stone".into());
            scene.objects.push(object);
        }
        let entry = |component: &str, vertices, offset| BakedRenderer {
            component: component.into(),
            mesh: "0123456789abcdef".into(),
            vertices,
            offset,
            lightmap: None,
        };
        let baked = BakedLighting {
            texture: "light".into(),
            inputs: "0".repeat(64),
            renderers: vec![
                entry("kept-mesh", 24, 0),
                // The mesh was edited after the bake: 8 vertices, not 24.
                entry("changed-mesh", 8, 24),
                entry("unlit-mesh", 24, 32),
            ],
            layout: 0,
        };
        let mut rows = StaticRowsBuilder::new(Some(&baked));
        rows.set(0, "kept-mesh");
        rows.set(1, "changed-mesh");
        rows.set(3, "unlit-mesh");
        let rows = rows.finish();
        let mut light = (*texture()).clone();
        light.mips[0] = rot_assets::TextureMip {
            width: 56,
            height: 1,
            bytes: vec![0; 56 * 8],
        };
        let textures = BTreeMap::from([("light".to_string(), Arc::new(light))]);
        let draw = DrawScene {
            static_rows: Some(&rows),
            ..(&scene).into()
        };
        let view = Mat4::look_at_rh(Vec3::Z * 10., Vec3::ZERO, Vec3::Y);
        let projection = Mat4::orthographic_rh(-10., 10., -5., 5., 0.1, 30.);
        let prepared = build_draw_groups::<false>(
            &draw,
            &scene,
            &BTreeMap::new(),
            &textures,
            &[],
            false,
            projection * view,
            [0., 0., 1., 0.],
            false,
        );
        let instances: usize = prepared
            .groups
            .iter()
            .map(|group| group.instances.len())
            .sum();
        assert_eq!(prepared.baked_starts.0.len(), instances);
        let mut starts: Vec<u32> = prepared
            .baked_starts
            .0
            .iter()
            .map(|row| row.start)
            .collect();
        starts.sort_unstable();
        // Only the matching entry draws its bake; the changed one, the
        // moving object and the unlit one keep real-time light.
        assert_eq!(starts, [0, NONE, NONE, NONE]);

        // Without its texture, the bake is not drawn at all.
        let prepared = build_draw_groups::<false>(
            &draw,
            &scene,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &[],
            false,
            projection * view,
            [0., 0., 1., 0.],
            false,
        );
        assert!(prepared.baked_starts.0.is_empty());
    }
}
