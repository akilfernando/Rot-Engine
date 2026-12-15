//! Baked indirect light on static scenery: per-view, per-instance first
//! texels and the bake's values, read by the vertex stage.
//!
//! The rows buffer is `array<u32>`: row 0 is 1 when the view draws a bake,
//! then one row per instance, the texel of its first vertex or [`NONE`].
//! The values buffer is the bake texture's RGBA16F texels, two words each.
use super::occlusion;
use std::sync::Arc;

/// An instance without baked light.
pub(super) const NONE: u32 = u32::MAX;
const ROW_BYTES: u64 = size_of::<u32>() as u64;

/// A frame's bake: its texture and each instance's first texel.
#[derive(Default)]
pub(super) struct Plan {
    texture: Option<Arc<rot_assets::Texture>>,
    starts: Vec<u32>,
}

impl Plan {
    /// `starts` holds one entry per instance, in draw order.
    pub(super) fn new(texture: Option<Arc<rot_assets::Texture>>, starts: Vec<u32>) -> Self {
        if texture.is_none() || starts.iter().all(|&start| start == NONE) {
            return Self::default();
        }
        Self { texture, starts }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.texture.is_none()
    }

    /// The header, one row per instance, then copies for occlusion's
    /// appended instances.
    fn rows(&self, appended_sources: &[u32], total_instances: usize, rows: &mut Vec<u32>) {
        rows.clear();
        rows.reserve(1 + total_instances);
        rows.push(1);
        rows.extend_from_slice(&self.starts);
        rows.resize(1 + total_instances - appended_sources.len(), NONE);
        for &source in appended_sources {
            rows.push(rows[1 + source as usize]);
        }
        debug_assert_eq!(rows.len(), 1 + total_instances);
    }
}

pub(super) struct View {
    dummy: wgpu::Buffer,
    rows: Option<(wgpu::Buffer, usize)>,
    values: Option<(wgpu::Buffer, Arc<rot_assets::Texture>)>,
    uploaded: Vec<u32>,
    scratch: Vec<u32>,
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
        let rows = 1 + total_instances;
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
                label: Some("baked lighting first texel per instance"),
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
        let plan = Plan::new(Some(texture()), vec![NONE, 24, 0]);
        let mut rows = Vec::new();
        plan.rows(&[1], 4, &mut rows);
        assert_eq!(rows, [1, NONE, 24, 0, 24]);
        // Shadow-only rows past the drawn ones have none.
        plan.rows(&[], 5, &mut rows);
        assert_eq!(rows, [1, NONE, 24, 0, NONE, NONE]);
        assert!(Plan::new(Some(texture()), vec![NONE, NONE]).is_empty());
        assert!(Plan::new(None, vec![0]).is_empty());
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
        assert_eq!(prepared.baked_starts.len(), instances);
        let mut starts = prepared.baked_starts.clone();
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
        assert!(prepared.baked_starts.is_empty());
    }
}
