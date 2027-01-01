//! What the surface at each pixel mirrors, for the trace and the join: its
//! normal, its roughness, how much of a reflection it shows and the baked
//! one the scene pass gave it, packed in one `Rgba32Uint` picture.
//!
//! A pass of its own draws the opaque meshes that can mirror a second time,
//! with the scene's vertex stage and the part of the scene's fragment stage
//! that works out the reflection. It keeps the pixels whose depth the scene
//! pass left. The scene pass, its pipelines and its shaders do not know of
//! it. Another way to fill the picture, such as more colour targets in the
//! scene pass, would replace this file and `surface_at` in the shader.
use crate::material_shader::SurfaceBanks;
use crate::scene_pipeline::{mirror_bank, ScenePipelines, WarmKey};
use crate::{profiler, DrawGroup, LocalVariant, SharedResources, ViewResources};

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;

const STAGES: [(&str, &str); 2] = [
    ("fs(v: Output)", "v.normal"),
    (
        "fs_double_sided(v: Output, @builtin(front_facing) front: bool)",
        "select(-v.normal, v.normal, front)",
    ),
];
/// Where a surface has read its first texture and its gradients.
const READ: &str = "    let edge_delta = length(dpdx(v.normal)) + length(dpdy(v.normal));\n";
const LIT_BY_BAKES: &str = "    if (global_ibl || local.z > 0.0";
const BAKED: &str = "        ibl_total = k_d * irr * ao";
const COAT: &str = "    return seen * ((0.04 * brdf.x + brdf.y) * coat_strength * occlusion);\n";
const AFTER: &str = "    if shading_mode == 1u {\n";

fn replace(shader: &mut String, anchor: &str, with: &str) {
    assert_eq!(
        shader.matches(anchor).count(),
        1,
        "the surface shader has {anchor:?} once"
    );
    *shader = shader.replacen(anchor, with, 1);
}

/// The surface shader of a material, any of its variants, that writes what
/// it mirrors instead of its colour.
pub(super) fn mirror_shader(surface: &str, samples: u32) -> String {
    let mut shader = surface.replace("\r\n", "\n");
    for (stage, normal) in STAGES {
        replace(
            &mut shader,
            &format!(
                "@fragment fn {stage} -> @location(0) vec4<f32> {{\n    return shade(v, {normal});\n"
            ),
            &format!(
                "@fragment fn {stage} -> @location(0) vec4<u32> {{\n    return mirror(v, {normal});\n"
            ),
        );
    }
    replace(
        &mut shader,
        READ,
        "    if mirror_samples == 0u {\n        discard;\n    }\n",
    );
    // A polished floor mirrors the room under a black sky too.
    let start = shader.find(LIT_BY_BAKES).expect("the baked light's test");
    let end = start + shader[start..].find('\n').expect("a line") + 1;
    shader.replace_range(start..end, "    if response.x > 0.5 {\n");
    // Under a coat the material shows less of its own reflection.
    let share = if shader.contains(COAT) {
        replace(
            &mut shader,
            COAT,
            "    let mirror_share = (0.04 * brdf.x + brdf.y) * coat_strength * occlusion;\n\
             \x20   mirror_over(coat_normal, coat_roughness, seen, mirror_share);\n\
             \x20   return seen * mirror_share;\n",
        );
        " * (coat_out * coat_out)"
    } else {
        ""
    };
    replace(
        &mut shader,
        BAKED,
        &format!("        mirror_note(n, roughness, prefiltered, k_s * spec_occ{share});\n{BAKED}"),
    );
    // The lights and the views of single values are for the colour.
    let start = shader.find(AFTER).expect("the end of the baked light");
    let end = start + shader[start..].find("\n}\n").expect("the end of shade") + 1;
    shader.replace_range(start..end, "    return vec4<f32>(ibl_total, 1.0);\n");
    shader.push_str(&format!("\nconst MIRROR_SAMPLES: i32 = {samples};\n"));
    shader.push_str(include_str!("surfaces.wgsl"));
    shader
}

/// Compile one material's function, "" for a material without one, as
/// `material_shader` does for the scene pass.
fn compile(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    (samples, variant): (u32, LocalVariant),
    source: &str,
    warm: &[WarmKey],
) -> Option<ScenePipelines> {
    let surface = crate::surface_shader_variant(variant);
    // A function that failed draws as built in; its own bank has said why.
    let composed = (!source.is_empty())
        .then(|| crate::material_shader::composed_with_surface(source, surface).ok())
        .flatten();
    let shader = mirror_shader(composed.as_deref().unwrap_or(surface), samples);
    let bank = mirror_bank(device, layout, &shader, samples, FORMAT);
    for &key in warm {
        bank.warm(key);
    }
    Some(bank)
}

/// The pipelines of every view, compiled on worker threads: until one is
/// ready, what it draws keeps its baked reflection.
pub(crate) struct Shared(SurfaceBanks);

impl Default for Shared {
    fn default() -> Self {
        Self(SurfaceBanks::with(compile))
    }
}

/// Whether a group may show the mirrored picture: opaque, lit by the
/// physical model, and smooth enough somewhere.
fn mirrors(group: &DrawGroup, limit: f32) -> bool {
    group.alpha_mode != rot_scene::AlphaMode::Blend
        && !group.visible_range.is_empty()
        && !group.fade.is_leaving()
        && (group.binding.surface.is_some()
            || group.instances[..group.visible_range.len()]
                .iter()
                .any(|instance| {
                    let [kind, roughness, map, _] = instance.response;
                    kind > 0.5 && kind < 1.5 && (roughness < limit || map > 0.5)
                }))
}

fn source(group: &DrawGroup) -> &str {
    group.binding.surface.as_deref().unwrap_or_default()
}

/// The groups to draw this frame, by index, and whether some wait for their
/// pipelines.
#[derive(Debug, Default)]
pub(crate) struct Drawn {
    pub groups: Vec<usize>,
    pub pending: bool,
}

impl Shared {
    pub fn prepare(
        &mut self,
        (device, layout): (&wgpu::Device, &wgpu::PipelineLayout),
        target: (u32, LocalVariant),
        limit: f32,
        groups: &[DrawGroup],
        warm_key: impl Fn(&DrawGroup) -> WarmKey,
        repaint: &eframe::egui::Context,
    ) -> Drawn {
        let mut wanted: std::collections::BTreeMap<&str, (Vec<WarmKey>, Vec<usize>)> =
            Default::default();
        for (index, group) in groups.iter().enumerate() {
            if mirrors(group, limit) {
                let (keys, indices) = wanted.entry(source(group)).or_default();
                let key = warm_key(group);
                if !keys.contains(&key) {
                    keys.push(key);
                }
                indices.push(index);
            }
        }
        let mut drawn = Drawn::default();
        for (source, (keys, indices)) in wanted {
            drawn.pending |= self.0.ensure(device, layout, target, source, keys, repaint);
            if self.0.get_for(target, source).is_some() {
                drawn.groups.extend(indices);
            }
        }
        drawn.groups.sort_unstable();
        drawn
    }

    /// Leave the compilers running for `old` with this renderer.
    pub fn keep_workers(&mut self, old: &Self) {
        self.0.workers = old.0.workers.clone();
    }

    /// Wait for every pipeline asked for.
    #[cfg(test)]
    pub fn finish_pending(&mut self) -> bool {
        self.0.finish_pending()
    }

    /// How many materials have their pipelines.
    #[cfg(test)]
    pub fn ready(&self) -> usize {
        self.0.ready()
    }

    /// Draw the groups `view` was prepared with.
    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (r, view): (&SharedResources, &ViewResources),
        key: (u32, LocalVariant),
        groups: &[DrawGroup],
        range: impl Fn(usize, &DrawGroup) -> std::ops::Range<u32>,
        timer: &mut profiler::PassTimer<'_>,
    ) {
        use crate::frame_debugger::replay;
        let Some((drawn, target)) = view.reflections.surfaces() else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Screen Reflections surfaces"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes: timer.render(profiler::GpuPass::Reflections),
            ..Default::default()
        });
        let lighting = (view.lighting.scene_depth_group()).expect("made for this frame");
        replay::bind_scene_lit(&mut pass, view, lighting);
        for &index in drawn {
            let group = &groups[index];
            let range = range(index, group);
            if let Some(bank) = self
                .0
                .get_for(key, source(group))
                .filter(|_| !range.is_empty())
            {
                replay::draw_mesh_with(&mut pass, r, bank, group, range);
            }
        }
    }
}
