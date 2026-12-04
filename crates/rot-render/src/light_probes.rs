//! Baked diffuse Light Probes: per-view, per-instance probe weights and a
//! table of nine irradiance coefficients per probe.
//!
//! Buffer rows are `vec4<f32>`: row 0 is the header (enabled, first table
//! row), then one row per instance (two probe indices and two weights), then
//! nine coefficient rows per probe, already multiplied by its intensity.
use super::{frustum, local_reflections::world_center, occlusion, DrawGroup, SharedResources};
use glam::{DVec3, Mat4, Vec3};
use rot_scene::ResolvedLightProbe;

pub(super) const ROW_BYTES: u64 = size_of::<[f32; 4]>() as u64;
const COEFFICIENTS: usize = 9;

#[derive(Default)]
pub(super) struct Plan {
    probes: Vec<Probe>,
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
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.probes.is_empty()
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

    fn packets(
        &self,
        resources: &SharedResources,
        groups: &[DrawGroup],
        skin_matrices: &[Mat4],
        color_ranges: &occlusion::ColorRanges,
        total_instances: usize,
        packets: &mut Vec<[f32; 4]>,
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
        self.rows(
            centers,
            &color_ranges.appended_sources,
            total_instances,
            packets,
        );
    }

    /// Write the header, one row per instance (`None` for a draw that is
    /// not PBR), copies for occlusion's appended instances, then the table.
    fn rows(
        &self,
        centers: impl Iterator<Item = Option<Vec3>>,
        appended_sources: &[u32],
        total_instances: usize,
        packets: &mut Vec<[f32; 4]>,
    ) {
        packets.clear();
        packets.reserve(1 + total_instances + self.probes.len() * COEFFICIENTS);
        packets.push([1.0, (1 + total_instances) as f32, 0.0, 0.0]);
        packets.extend(centers.map(|center| center.map_or([0.0; 4], |c| self.influences(c))));
        for &source in appended_sources {
            packets.push(packets[1 + source as usize]);
        }
        debug_assert_eq!(packets.len(), 1 + total_instances);
        packets.extend(self.probes.iter().flat_map(|probe| probe.sh));
    }
}

pub(super) struct View {
    dummy: wgpu::Buffer,
    packets: Option<(wgpu::Buffer, usize)>,
    uploaded: Vec<[f32; 4]>,
    scratch: Vec<[f32; 4]>,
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
        let rows = 1 + total_instances + plan.probes.len() * COEFFICIENTS;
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
        plan.packets(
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
}
