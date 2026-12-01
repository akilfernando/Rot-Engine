//! Per-material WGSL surface functions: a creator's function computes a
//! material's base colour, under the same contract rules as the screen
//! colour function, and is called from a hook in the surface shader.
use std::collections::BTreeMap;

use wgpu::naga::VectorSize;

use crate::scene_pipeline::{scene_pipeline_lazy, ScenePipelines};
use crate::screen_color::{on_compiler_stack, validated_with, Argument, Contract};
use crate::{surface_shader, HDR_COLOR};

pub use rot_scene::MAX_SURFACE_SHADER_BYTES;

/// Where the surface shader calls the function. `albedo` is in scope.
const HOOK: &str = "// Material surface hook";
/// Distinct sources kept per sample count before the oldest are dropped.
const MAX_BANKS: usize = 64;

const SURFACE: Contract = Contract {
    name: "surface",
    emitted: "rot_material_surface",
    label: "surface shader",
    signature:
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
    arguments: &[
        &[
            Argument::Vector(VectorSize::Tri),
            Argument::Vector(VectorSize::Bi),
            Argument::Vector(VectorSize::Tri),
        ],
        // With the seconds of Play.
        &[
            Argument::Vector(VectorSize::Tri),
            Argument::Vector(VectorSize::Bi),
            Argument::Vector(VectorSize::Tri),
            Argument::Scalar,
        ],
    ],
};

/// Check a surface function without a renderer.
pub fn validate_surface_shader(source: &str) -> Result<(), String> {
    composed(source).map(drop)
}

/// The surface shader with the checked function appended and called.
fn composed(source: &str) -> Result<String, String> {
    rot_scene::validate_surface_shader_size(source).map_err(|error| error.to_string())?;
    let (function, form) = on_compiler_stack(|| validated_with(source, &SURFACE))?;
    // The renderer keeps the seconds of Play in the ambient colour's spare lane.
    let time = if form == 1 {
        ", lighting.ambient.w"
    } else {
        ""
    };
    let base = surface_shader();
    let (before, after) = base
        .split_once(HOOK)
        .expect("the surface shader has a material hook");
    Ok(format!(
        "{before}albedo = clamp({}(albedo, v.uv, v.world_position{time}), vec3<f32>(0.0), vec3<f32>(1.0));{after}\n{function}",
        SURFACE.emitted
    ))
}

/// Give the frame's surface functions the seconds of Play, in the ambient
/// colour's spare lane. A frame without one is left alone, so its lighting
/// is not uploaded again as time passes.
pub(crate) fn set_time(
    lighting: &mut crate::lighting_gpu::PackedLighting,
    groups: &[crate::DrawGroup],
    seconds: f32,
) {
    if groups.iter().any(|group| group.binding.surface.is_some()) {
        lighting.uniform.ambient[3] = seconds;
    }
}

/// Pipelines for materials that carry a surface function, per sample count
/// and source. `None` marks a source that failed, which draws as built in.
#[derive(Default)]
pub(crate) struct SurfaceBanks(BTreeMap<u32, BTreeMap<String, Option<ScenePipelines>>>);

impl SurfaceBanks {
    /// Make the bank for a source if it is new. Variants compile on first use.
    pub(crate) fn ensure(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        samples: u32,
        source: &str,
    ) {
        let banks = self.0.entry(samples).or_default();
        if banks.contains_key(source) {
            return;
        }
        if banks.len() >= MAX_BANKS {
            banks.clear();
        }
        let bank = match composed(source) {
            Ok(shader) => Some(scene_pipeline_lazy(
                device, layout, &shader, samples, HDR_COLOR,
            )),
            Err(error) => {
                log::warn!("{error}");
                None
            }
        };
        banks.insert(source.to_owned(), bank);
    }

    pub(crate) fn get(&self, samples: u32, source: &str) -> Option<&ScenePipelines> {
        self.0.get(&samples)?.get(source)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNATURE: &str =
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32>";
    const SAMPLE: &str = include_str!("../../../examples/content/material-shader/stripes.wgsl");

    #[test]
    fn surface_accepts_the_sample_and_composes_under_an_engine_name() {
        for source in [
            SAMPLE.to_owned(),
            format!("// tint by height\n{SIGNATURE} {{ return base * fract(world.y); }}"),
            format!(
                "{SIGNATURE} {{ let band = step(0.5, fract(uv.x * 8.0)); return vec3(band); }}"
            ),
        ] {
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            assert!(shader.contains("fn rot_material_surface("), "renamed");
            assert!(!shader.contains("fn surface("), "the authored name is gone");
            assert!(!shader.contains(HOOK), "the hook is replaced by the call");
            assert!(!shader.contains("tint by height"), "authored text is gone");
            // The whole module still parses.
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
    }

    #[test]
    fn the_sample_scene_carries_a_function_that_passes_the_contract() {
        let scene = rot_scene::component_scene::ComponentScene::read_json(
            &include_bytes!("../../../examples/content/material-shader/crates.scene.json")[..],
        )
        .unwrap();
        let sources: Vec<_> = scene
            .materials
            .values()
            .filter_map(|material| material.surface_shader.as_deref())
            .collect();
        assert_eq!(sources.len(), 1, "one crate is striped, one is plain");
        validate_surface_shader(sources[0]).unwrap();
        assert!(matches!(
            scene.display,
            rot_scene::DisplayProfile::SurfaceHdr { .. }
        ));
    }

    #[test]
    fn surface_may_take_time_and_only_then_is_it_passed() {
        let timed = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base * fract(time); }";
        validate_surface_shader(timed).unwrap();
        let shader = composed(timed).unwrap();
        assert!(shader.contains("v.world_position, lighting.ambient.w)"));
        wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        let plain = composed(&format!("{SIGNATURE} {{ return base; }}")).unwrap();
        assert!(plain.contains("v.world_position)"));
        assert!(!plain.contains("lighting.ambient.w)"));
        for refused in [
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: vec3<f32>) -> vec3<f32> { return base; }",
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, more: f32) -> vec3<f32> { return base; }",
            "fn shade(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return base; }",
        ] {
            let error = validate_surface_shader(refused).unwrap_err();
            assert!(error.contains("[, time: f32]"), "{error}");
        }
    }

    #[test]
    fn surface_rejects_out_of_contract_source_with_a_located_message() {
        for (source, expected) in [
            ("fn surface(".to_owned(), "error"),
            (
                "fn surface(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return base; }".into(),
                "surface shader at 1:1: expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32])",
            ),
            (
                "fn screen_color(a: vec3<f32>, b: vec2<f32>, c: vec3<f32>) -> vec3<f32> { return a; }"
                    .into(),
                "expected fn surface",
            ),
            (
                format!("fn other() {{}}\n{SIGNATURE} {{ return base; }}"),
                "must declare only the surface function",
            ),
            (
                format!("{SIGNATURE} {{ loop {{ break; }} return base; }}"),
                "straight-line",
            ),
            (
                format!("{SIGNATURE} {{ var c = base; c = c.bgr; return c; }}"),
                "immutable",
            ),
            (
                format!(
                    "@group(0) @binding(0) var image: texture_2d<f32>;\n{SIGNATURE} {{ return base; }}"
                ),
                "only",
            ),
            (
                format!("{SIGNATURE} {{ return vec3(dpdx(uv.x)); }}"),
                "floating-point",
            ),
            (
                format!(
                    "{SIGNATURE} {{ return base; }}//{}",
                    " ".repeat(MAX_SURFACE_SHADER_BYTES)
                ),
                "8 KiB",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
        }
    }
}
