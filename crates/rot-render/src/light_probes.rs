//! Baked diffuse Light Probes: per-view, per-instance probe weights and a
//! table of nine irradiance coefficients per probe.
//!
//! Buffer rows are `vec4<f32>`: row 0 is the header (enabled, first table
//! row), then one row per instance (two probe indices and two weights), then
//! nine coefficient rows per probe, already multiplied by its intensity.
//!
//! An instance inside a Light Probe Volume gets one more table entry: its
//! own blend of the volume's probes and its single probes, worked out here,
//! so the shader reads the same one row an instance.
use super::{
    frustum, light_probe_volume::Volume, local_reflections::world_center, occlusion, DrawGroup,
    SharedResources,
};
use glam::{DVec3, Mat4, Vec3};
use rot_scene::{ResolvedLightProbe, ResolvedLightProbeVolume};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const ROW_BYTES: u64 = size_of::<[f32; 4]>() as u64;
const COEFFICIENTS: usize = 9;

/// One instance's own table entry.
pub(super) type Blend = [[f32; 4]; COEFFICIENTS];

#[derive(Default)]
pub(super) struct Plan {
    probes: Vec<Probe>,
    volumes: Vec<Volume>,
}

struct Probe {
    center: DVec3,
    radius: f64,
    blend: f64,
    sh: [[f32; 4]; COEFFICIENTS],
}

impl Plan {
    pub(super) fn new(probes: &[ResolvedLightProbe]) -> Self {
        let mut sorted: Vec<_> = probes.iter().collect();
        sorted.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        Self {
            probes: sorted
                .into_iter()
                .map(|probe| Probe {
                    center: DVec3::from_array(probe.center.map(f64::from)),
                    radius: f64::from(probe.radius),
                    blend: f64::from(probe.blend_distance),
                    sh: probe
                        .sh
                        .map(|[r, g, b]| [r, g, b, 0.0].map(|value| value * probe.intensity)),
                })
                .collect(),
            volumes: Vec::new(),
        }
    }

    /// With the baked Light Probe Volumes whose files `textures` holds, in
    /// ID order. A missing or damaged file lights nothing.
    pub(super) fn with_volumes(
        probes: &[ResolvedLightProbe],
        volumes: &[ResolvedLightProbeVolume],
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    ) -> Self {
        let mut plan = Self::new(probes);
        let mut sorted: Vec<_> = volumes.iter().collect();
        sorted.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        plan.volumes = sorted
            .into_iter()
            .filter_map(|volume| {
                Volume::new(volume, textures.get(&volume.texture).map(Arc::as_ref)).ok()
            })
            .collect();
        plan
    }

    /// What a kept image compares (`still_image`).
    pub(super) fn sum(&self, sum: &mut crate::still_image::Sum) {
        for probe in &self.probes {
            sum.bytes(&probe.center.to_array());
            sum.bytes(&[probe.radius, probe.blend]);
            sum.bytes(&probe.sh);
        }
        for volume in &self.volumes {
            volume.sum(sum);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.probes.is_empty() && self.volumes.is_empty()
    }

    /// The instance row at `point`. Outside every volume it is
    /// [`Self::influences`]. Inside one, single probes keep their weights,
    /// volumes in ID order share what they leave, and the sky takes the
    /// rest: one entry pushed to `blends` holds the mix.
    pub(super) fn row(&self, point: Vec3, blends: &mut Vec<Blend>) -> [f32; 4] {
        let singles = self.influences(point);
        if self.volumes.is_empty() {
            return singles;
        }
        let mut blend = [[0.0; 4]; COEFFICIENTS];
        let mut remaining = (1.0 - singles[2] - singles[3]).max(0.0);
        let mut taken = 0.0;
        for volume in &self.volumes {
            if remaining <= 0.0 {
                break;
            }
            let weight = volume.add(point, remaining, &mut blend);
            taken += weight;
            remaining -= weight;
        }
        if taken <= 0.0 {
            return singles;
        }
        for (slot, weight) in [(0, singles[2]), (1, singles[3])] {
            if weight <= 0.0 {
                continue;
            }
            let sh = &self.probes[singles[slot] as usize].sh;
            for (row, value) in blend.iter_mut().zip(sh) {
                for channel in 0..3 {
                    row[channel] += value[channel] * weight;
                }
            }
        }
        let total = taken + singles[2] + singles[3];
        for row in &mut blend {
            for value in row.iter_mut() {
                *value /= total;
            }
        }
        blends.push(blend);
        let entry = self.probes.len() + blends.len() - 1;
        [entry as f32, 0.0, total, 0.0]
    }

    /// The two strongest probes at `point`, in stable ID order on ties, and
    /// their weights. Weights sum to at most one; the sky takes the rest.
    pub(super) fn influences(&self, point: Vec3) -> [f32; 4] {
        let point = point.as_dvec3();
        let mut best = [(0usize, 0.0), (0, 0.0)];
        for (index, probe) in self.probes.iter().enumerate() {
            let weight = rot_scene::light_probe::influence(
                point.distance_squared(probe.center),
                probe.radius,
                probe.blend,
            );
            if weight <= 0.0 {
                continue;
            }
            if weight > best[0].1 {
                best[1] = best[0];
                best[0] = (index, weight);
            } else if weight > best[1].1 {
                best[1] = (index, weight);
            }
        }
        let scale = (best[0].1 + best[1].1).max(1.0);
        [
            best[0].0 as f32,
            best[1].0 as f32,
            best[0].1 / scale,
            best[1].1 / scale,
        ]
    }

    #[allow(clippy::too_many_arguments)]
    fn packets(
        &self,
        resources: &SharedResources,
        groups: &[DrawGroup],
        skin_matrices: &[Mat4],
        color_ranges: &occlusion::ColorRanges,
        total_instances: usize,
        packets: &mut Vec<[f32; 4]>,
        blends: &mut Vec<Blend>,
    ) {
        let centers = groups.iter().flat_map(|group| {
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
            group.instances.iter().map(move |instance| {
                (instance.response[0] == 1.0)
                    .then(|| world_center(instance, center, joint_bounds.as_deref(), skin_matrices))
            })
        });
        self.rows_with(
            centers,
            &color_ranges.appended_sources,
            total_instances,
            packets,
            blends,
        );
    }

    /// Write the header, one row per instance (`None` for a draw that is
    /// not PBR), copies for occlusion's appended instances, then the table.
    #[cfg(test)]
    fn rows(
        &self,
        centers: impl Iterator<Item = Option<Vec3>>,
        appended_sources: &[u32],
        total_instances: usize,
        packets: &mut Vec<[f32; 4]>,
    ) {
        self.rows_with(
            centers,
            appended_sources,
            total_instances,
            packets,
            &mut Vec::new(),
        );
    }

    /// [`Self::rows`], then each volume instance's own entry after the
    /// table. `blends` is scratch kept between frames.
    pub(super) fn rows_with(
        &self,
        centers: impl Iterator<Item = Option<Vec3>>,
        appended_sources: &[u32],
        total_instances: usize,
        packets: &mut Vec<[f32; 4]>,
        blends: &mut Vec<Blend>,
    ) {
        packets.clear();
        blends.clear();
        packets.reserve(1 + total_instances + self.probes.len() * COEFFICIENTS);
        packets.push([1.0, (1 + total_instances) as f32, 0.0, 0.0]);
        for center in centers {
            let row = center.map_or([0.0; 4], |c| self.row(c, blends));
            packets.push(row);
        }
        for &source in appended_sources {
            packets.push(packets[1 + source as usize]);
        }
        debug_assert_eq!(packets.len(), 1 + total_instances);
        packets.extend(self.probes.iter().flat_map(|probe| probe.sh));
        packets.extend(blends.iter().flatten());
    }
}

pub(super) struct View {
    dummy: wgpu::Buffer,
    packets: Option<(wgpu::Buffer, usize)>,
    uploaded: Vec<[f32; 4]>,
    scratch: Vec<[f32; 4]>,
    blends: Vec<Blend>,
    pub(super) enabled: bool,
}

impl View {
    /// `dummy` is one zero row: a header that says the view has no probes.
    pub(super) fn new(dummy: wgpu::Buffer) -> Self {
        Self {
            dummy,
            packets: None,
            uploaded: Vec::new(),
            scratch: Vec::new(),
            blends: Vec::new(),
            enabled: false,
        }
    }

    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        self.packets
            .as_ref()
            .map_or(&self.dummy, |(buffer, _)| buffer)
    }

    /// Returns whether the bound buffer changed.
    pub(super) fn disable(&mut self) -> bool {
        self.enabled = false;
        self.uploaded.clear();
        self.packets.take().is_some()
    }

    /// Returns whether the bound buffer changed.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: &Plan,
        resources: &SharedResources,
        groups: &[DrawGroup],
        skin_matrices: &[Mat4],
        color_ranges: &occlusion::ColorRanges,
        total_instances: usize,
    ) -> bool {
        plan.packets(
            resources,
            groups,
            skin_matrices,
            color_ranges,
            total_instances,
            &mut self.scratch,
            &mut self.blends,
        );
        let rows = self.scratch.len();
        let limits = device.limits();
        let max = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let bytes = rows as u64 * ROW_BYTES;
        if bytes > max || rows > (1 << 24) {
            if self.enabled || self.packets.is_some() {
                log::warn!("Light Probes skipped: the instance buffer exceeds the device storage binding size.");
            }
            return self.disable();
        }
        self.enabled = true;
        let mut changed = false;
        if self
            .packets
            .as_ref()
            .is_none_or(|(_, previous)| *previous < rows)
        {
            let allocation = rows.next_power_of_two().min((max / ROW_BYTES) as usize);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("light probe per-instance weights and coefficients"),
                size: allocation as u64 * ROW_BYTES,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.packets = Some((buffer, allocation));
            self.uploaded.clear();
            changed = true;
        }
        if self.uploaded != self.scratch {
            queue.write_buffer(self.buffer(), 0, bytemuck::cast_slice(&self.scratch));
            std::mem::swap(&mut self.uploaded, &mut self.scratch);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(id: &str, x: f32, radius: f32, blend: f32, level: f32) -> ResolvedLightProbe {
        let mut sh = [[0.0; 3]; COEFFICIENTS];
        sh[0] = [level, level * 0.5, 0.0];
        sh[8] = [0.0, 0.0, -level];
        ResolvedLightProbe {
            id: id.into(),
            center: [x, 0.0, 0.0],
            radius,
            blend_distance: blend,
            intensity: 2.0,
            sh,
        }
    }

    #[test]
    fn influences_fade_across_the_blend_and_keep_the_two_strongest() {
        let plan = Plan::new(&[
            probe("b-kiln", 0.0, 4.0, 2.0, 1.0),
            probe("a-yard", 10.0, 3.0, 1.0, 1.0),
            probe("c-far", 100.0, 1.0, 0.5, 1.0),
        ]);
        // Sorted by ID: a-yard is 0, b-kiln is 1, c-far is 2.
        assert_eq!(plan.influences(Vec3::ZERO), [1.0, 0.0, 1.0, 0.0]);
        assert_eq!(plan.influences(Vec3::new(50.0, 0.0, 0.0))[2..], [0.0, 0.0]);
        let halfway = plan.influences(Vec3::new(3.0, 0.0, 0.0));
        assert_eq!(halfway[0], 1.0);
        assert!((halfway[2] - 0.5).abs() < 1e-6, "{halfway:?}");
        assert_eq!(halfway[3], 0.0);
        let outside = plan.influences(Vec3::new(4.0, 0.0, 0.0));
        assert_eq!(outside[2..], [0.0, 0.0]);
        // Overlapping probes share at most a full weight.
        let both = Plan::new(&[
            probe("a", 0.0, 4.0, 0.0, 1.0),
            probe("b", 1.0, 4.0, 0.0, 1.0),
        ])
        .influences(Vec3::new(0.5, 0.0, 0.0));
        assert_eq!(both, [0.0, 1.0, 0.5, 0.5]);
    }

    #[test]
    fn packets_hold_a_header_instance_rows_and_the_table() {
        let plan = Plan::new(&[probe("kiln", 0.0, 4.0, 2.0, 1.0)]);
        let mut rows = Vec::new();
        let centers = [Some(Vec3::ZERO), None, Some(Vec3::new(9.0, 0.0, 0.0))];
        plan.rows(centers.into_iter(), &[0], 4, &mut rows);
        assert_eq!(rows.len(), 1 + 4 + 9);
        assert_eq!(rows[0], [1.0, 5.0, 0.0, 0.0]);
        assert_eq!(rows[1], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(rows[2], [0.0; 4], "a non-PBR draw keeps the sky");
        assert_eq!(rows[3], [0.0; 4], "outside the radius keeps the sky");
        assert_eq!(rows[4], rows[1], "an appended copy matches its source");
        assert_eq!(rows[5], [2.0, 1.0, 0.0, 0.0]);
        assert_eq!(rows[13], [0.0, 0.0, -2.0, 0.0]);
    }

    #[test]
    fn coefficients_carry_intensity_in_stable_order() {
        let plan = Plan::new(&[
            probe("z", 0.0, 1.0, 0.0, 3.0),
            probe("a", 0.0, 1.0, 0.0, 1.0),
        ]);
        assert_eq!(plan.probes[0].sh[0], [2.0, 1.0, 0.0, 0.0]);
        assert_eq!(plan.probes[1].sh[0], [6.0, 3.0, 0.0, 0.0]);
        assert_eq!(plan.probes[1].sh[8], [0.0, 0.0, -6.0, 0.0]);
        assert!(Plan::new(&[]).is_empty());
    }

    /// A 2 by 2 by 2 volume over the box from (-1,0,-1) to (1,2,1): probe
    /// `i` holds level `i + 1` in its first coefficient, and probe 7 is
    /// unusable when `hole`.
    fn volume_plan(singles: &[ResolvedLightProbe], hole: bool) -> Plan {
        let baked: Vec<_> = (0..8)
            .map(|index| {
                let mut sh = [[0.0; 3]; COEFFICIENTS];
                sh[0] = [index as f32 + 1.0, 0.5, 0.25];
                (!(hole && index == 7)).then_some(sh)
            })
            .collect();
        let texture = rot_assets::decode_texture_source(
            rot_assets::TextureSourceFormat::Hdr,
            &super::super::light_probe_volume::encode(&baked),
            rot_assets::TextureRole::BaseColor,
        )
        .unwrap();
        let textures = BTreeMap::from([("grid".to_owned(), Arc::new(texture))]);
        let volume = ResolvedLightProbeVolume {
            id: "grid".into(),
            world: glam::DMat4::from_translation(glam::DVec3::new(0.0, 1.0, 0.0)),
            size: [2.0; 3],
            probes: [2; 3],
            intensity: 1.0,
            blend_distance: 1.0,
            texture: "grid".into(),
        };
        Plan::with_volumes(singles, &[volume], &textures)
    }

    /// The first coefficient's red of an instance row's light, and its weight.
    fn level(plan: &Plan, point: Vec3) -> (f32, f32) {
        let mut blends = Vec::new();
        let row = plan.row(point, &mut blends);
        let index = row[0] as usize;
        let sh = if index < plan.probes.len() {
            plan.probes[index].sh
        } else {
            blends[index - plan.probes.len()]
        };
        (sh[0][0], row[2])
    }

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.03 && (a.1 - b.1).abs() < 1e-4
    }

    #[test]
    fn a_volume_blends_the_eight_probes_around_an_object() {
        let plan = volume_plan(&[], false);
        // At probe 5 (x 1, y 0, z 1) its light alone, at full weight.
        assert!(close(level(&plan, Vec3::new(1.0, 0.0, 1.0)), (6.0, 1.0)));
        // At the cell's centre the mean of the eight.
        assert!(close(level(&plan, Vec3::new(0.0, 1.0, 0.0)), (4.5, 1.0)));
        // Halfway through the blend outside a face: half the weight, the
        // face's own probes.
        assert!(close(level(&plan, Vec3::new(1.5, 1.0, 0.0)), (5.0, 0.5)));
        // Past the blend distance the sky's light.
        let mut blends = Vec::new();
        assert_eq!(plan.row(Vec3::new(2.5, 1.0, 0.0), &mut blends), [0.0; 4]);
        assert!(blends.is_empty());
        // A missing file lights nothing.
        let missing = Plan::with_volumes(
            &[],
            &[ResolvedLightProbeVolume {
                texture: "gone".into(),
                ..plan_volume()
            }],
            &BTreeMap::new(),
        );
        assert!(missing.is_empty());
    }

    fn plan_volume() -> ResolvedLightProbeVolume {
        ResolvedLightProbeVolume {
            id: "grid".into(),
            world: glam::DMat4::IDENTITY,
            size: [2.0; 3],
            probes: [2; 3],
            intensity: 1.0,
            blend_distance: 1.0,
            texture: "grid".into(),
        }
    }

    #[test]
    fn an_unusable_probes_share_goes_to_the_other_seven() {
        let plan = volume_plan(&[], true);
        // The mean of levels 1 to 7.
        assert!(close(level(&plan, Vec3::new(0.0, 1.0, 0.0)), (4.0, 1.0)));
    }

    #[test]
    fn a_single_probe_wins_inside_its_radius_and_fades_into_the_volume() {
        let mut single = probe("kiln", 0.0, 1.5, 1.0, 10.0);
        single.center = [0.0, 1.0, 0.0];
        single.intensity = 1.0;
        let plan = volume_plan(&[single], false);
        assert!(close(level(&plan, Vec3::new(0.0, 1.0, 0.0)), (10.0, 1.0)));
        // Halfway through its blend, half the probe and half the volume.
        let (light, weight) = level(&plan, Vec3::new(0.0, 1.0, -1.0));
        assert!((weight - 1.0).abs() < 1e-4);
        let volume = level(&volume_plan(&[], false), Vec3::new(0.0, 1.0, -1.0)).0;
        assert!(
            (light - (10.0 + volume) * 0.5).abs() < 0.05,
            "{light} {volume}"
        );
    }

    #[test]
    fn volume_instances_add_their_own_entries_after_the_table() {
        let plan = volume_plan(&[probe("far", 50.0, 1.0, 0.5, 1.0)], false);
        let mut rows = Vec::new();
        let mut blends = Vec::new();
        let centers = [
            Some(Vec3::new(0.0, 1.0, 0.0)),
            Some(Vec3::new(9.0, 0.0, 0.0)),
        ];
        plan.rows_with(centers.into_iter(), &[0], 3, &mut rows, &mut blends);
        assert_eq!(rows.len(), 1 + 3 + 9 + 9);
        assert_eq!(rows[1], [1.0, 0.0, 1.0, 0.0], "entry 1 follows probe 0");
        assert_eq!(rows[2], [0.0; 4]);
        assert_eq!(rows[3], rows[1]);
        assert!((rows[4 + 9][0] - 4.5).abs() < 0.03);
        // The scratch keeps its room for the next frame.
        let capacity = blends.capacity();
        plan.rows_with(centers.into_iter(), &[0], 3, &mut rows, &mut blends);
        assert_eq!(blends.capacity(), capacity);
    }
}
