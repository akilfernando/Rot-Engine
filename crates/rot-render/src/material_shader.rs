//! Per-material WGSL surface functions: a creator's function computes a
//! material's base colour, under the same contract rules as the screen
//! colour function, and is called from a hook in the surface shader.
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use wgpu::naga::VectorSize;

use crate::scene_pipeline::{scene_pipeline_lazy, ScenePipelines, WarmKey};
use crate::screen_color::{on_compiler_stack, validated_set, Argument, Contract};
use crate::{surface_shader, HDR_COLOR};

pub use rot_scene::MAX_SURFACE_SHADER_BYTES;

/// Where the surface shader calls the function. `albedo` is in scope.
const HOOK: &str = "// Material surface hook";
/// Where it calls the emission function. `emission` is in scope.
const EMISSION_HOOK: &str = "// Material emission hook";
/// How messages refer to a material's source.
const LABEL: &str = "surface shader";
/// Distinct sources kept per sample count before the oldest are dropped.
const MAX_BANKS: usize = 64;

/// The argument lists both functions accept: without and with the seconds of Play.
const ARGUMENTS: &[&[Argument]] = &[
    &[
        Argument::Vector(VectorSize::Tri),
        Argument::Vector(VectorSize::Bi),
        Argument::Vector(VectorSize::Tri),
    ],
    &[
        Argument::Vector(VectorSize::Tri),
        Argument::Vector(VectorSize::Bi),
        Argument::Vector(VectorSize::Tri),
        Argument::Scalar,
    ],
];

/// What a material's source may declare: either function or both.
const CONTRACTS: [Contract; 2] = [
    // The base colour, from the texture colour times the tint.
    Contract {
        name: "surface",
        emitted: "rot_material_surface",
        label: LABEL,
        signature:
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
    },
    // The light given off, from the material's own emission.
    Contract {
        name: "emission",
        emitted: "rot_material_emission",
        label: LABEL,
        signature:
            "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>",
        arguments: ARGUMENTS,
    },
];

/// Check a surface function without a renderer.
pub fn validate_surface_shader(source: &str) -> Result<(), String> {
    composed(source).map(drop)
}

/// The surface shader with the checked functions appended and called.
fn composed(source: &str) -> Result<String, String> {
    rot_scene::validate_surface_shader_size(source).map_err(|error| error.to_string())?;
    let (functions, forms) = on_compiler_stack(|| validated_set(source, LABEL, &CONTRACTS))?;
    // A call to a function the source declares, or nothing. The renderer
    // keeps the seconds of Play in the ambient colour's spare lane.
    let call = |index: usize, value: &str, limit: &str| {
        forms[index].map_or_else(String::new, |form| {
            let time = if form == 1 { ", lighting.ambient.w" } else { "" };
            format!(
                "{value} = clamp({}({value}, v.uv, v.world_position{time}), vec3<f32>(0.0), vec3<f32>({limit}));",
                CONTRACTS[index].emitted
            )
        })
    };
    let base = surface_shader();
    let (before, rest) = base
        .split_once(HOOK)
        .expect("the surface shader has a material hook");
    let (between, after) = rest
        .split_once(EMISSION_HOOK)
        .expect("the surface shader has an emission hook");
    Ok(format!(
        "{before}{}{between}{}{after}\n{functions}",
        call(0, "albedo", "1.0"),
        // The same safety limit as Emission Intensity.
        call(1, "emission", "1000.0"),
    ))
}

/// Whether a material surface function is still compiling, so a view drawn
/// now may show its material without it. A capture can wait on this.
pub fn surface_shaders_pending(render: &eframe::egui_wgpu::RenderState) -> bool {
    render
        .renderer
        .read()
        .callback_resources
        .get::<crate::Resources>()
        .is_some_and(|resources| resources.shared.surface_banks.pending())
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

/// A source's bank: still compiling on its worker, or settled. `None`
/// marks a source that failed, which draws as built in.
enum Slot {
    /// The worker fills the cell and drops its handle to it.
    Pending(Arc<OnceLock<Option<ScenePipelines>>>),
    Ready(Option<ScenePipelines>),
}

/// Pipelines for materials that carry a surface function, per sample count
/// and source. A new source compiles on a worker thread, so the frame that
/// first uses it is not held up; until it is ready the material draws as
/// built in.
#[derive(Default)]
pub(crate) struct SurfaceBanks(BTreeMap<u32, BTreeMap<String, Slot>>);

/// Validate, compose and compile a source, with the pipelines it needs first.
fn compile(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    samples: u32,
    source: &str,
    warm: &[WarmKey],
) -> Option<ScenePipelines> {
    match composed(source) {
        Ok(shader) => {
            let bank = scene_pipeline_lazy(device, layout, &shader, samples, HDR_COLOR);
            for &key in warm {
                bank.warm(key);
            }
            Some(bank)
        }
        Err(error) => {
            log::warn!("{error}");
            None
        }
    }
}

impl SurfaceBanks {
    /// Start compiling a source if it is new, and collect one that finished.
    /// `warm` lists the pipelines this frame draws with it. The worker asks
    /// `repaint` for a frame when it is done.
    pub(crate) fn ensure(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        samples: u32,
        source: &str,
        warm: Vec<WarmKey>,
        repaint: &eframe::egui::Context,
    ) {
        let banks = self.0.entry(samples).or_default();
        if let Some(slot) = banks.get_mut(source) {
            if let Slot::Pending(cell) = slot {
                if let Some(bank) = cell.get() {
                    *slot = Slot::Ready(bank.clone());
                } else if Arc::strong_count(cell) == 1 {
                    // The worker ended without a result: draw as built in.
                    *slot = Slot::Ready(None);
                }
            }
            return;
        }
        if banks.len() >= MAX_BANKS {
            banks.clear();
        }
        let cell = Arc::new(OnceLock::new());
        let worker = {
            let cell = Arc::clone(&cell);
            let (device, layout) = (device.clone(), layout.clone());
            let (source, warm, repaint) = (source.to_owned(), warm.clone(), repaint.clone());
            std::thread::Builder::new()
                .name("rot-surface-shader".into())
                .spawn(move || {
                    let bank = compile(&device, &layout, samples, &source, &warm);
                    // The store may have dropped this source meanwhile.
                    let _ = cell.set(bank);
                    drop(cell);
                    repaint.request_repaint();
                })
        };
        let slot = match worker {
            Ok(_) => Slot::Pending(cell),
            // No thread to spare: compile here, as before.
            Err(_) => Slot::Ready(compile(device, layout, samples, source, &warm)),
        };
        banks.insert(source.to_owned(), slot);
    }

    /// The bank for a source, once it has compiled.
    pub(crate) fn get(&self, samples: u32, source: &str) -> Option<&ScenePipelines> {
        match self.0.get(&samples)?.get(source)? {
            Slot::Ready(bank) => bank.as_ref(),
            Slot::Pending(_) => None,
        }
    }

    /// Whether any source is still compiling.
    pub(crate) fn pending(&self) -> bool {
        self.0.values().flat_map(BTreeMap::values).any(|slot| {
            matches!(slot, Slot::Pending(cell)
                if cell.get().is_none() && Arc::strong_count(cell) > 1)
        })
    }

    /// Wait for every worker. Returns whether any source was still compiling.
    #[cfg(test)]
    pub(crate) fn finish_pending(&mut self) -> bool {
        let mut waited = false;
        for slot in self.0.values_mut().flat_map(BTreeMap::values_mut) {
            if let Slot::Pending(cell) = slot {
                while cell.get().is_none() && Arc::strong_count(cell) > 1 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                *slot = Slot::Ready(cell.get().cloned().flatten());
                waited = true;
            }
        }
        waited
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
            assert!(
                !shader.contains(EMISSION_HOOK),
                "the emission hook is gone too"
            );
            assert_eq!(
                shader.contains("rot_material_emission"),
                source.contains("fn emission("),
                "emission is called only when the source declares it"
            );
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
    fn a_source_may_declare_emission_alone_or_with_surface() {
        let surface = format!("{SIGNATURE} {{ return base * 0.5; }}");
        let glow = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base + vec3(4.0, 0.0, 0.0); }";
        let timed_glow = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> { return vec3(fract(time)); }";
        let surface_call = "albedo = clamp(rot_material_surface(albedo, v.uv, v.world_position)";
        let glow_call = "emission = clamp(rot_material_emission(emission, v.uv, v.world_position)";
        let timed_call =
            "emission = clamp(rot_material_emission(emission, v.uv, v.world_position, lighting.ambient.w), vec3<f32>(0.0), vec3<f32>(1000.0))";
        for (source, calls, absent) in [
            (glow.to_owned(), vec![glow_call], vec![surface_call]),
            (
                format!("{surface}\n// then the glow\n{glow}"),
                vec![surface_call, glow_call],
                vec![],
            ),
            (
                format!("{glow}\n{surface}"),
                vec![surface_call, glow_call],
                vec![],
            ),
            (
                format!("{surface}\n{timed_glow}"),
                vec![surface_call, timed_call],
                vec![glow_call],
            ),
        ] {
            validate_surface_shader(&source).unwrap();
            let shader = composed(&source).unwrap();
            for call in calls {
                assert!(shader.contains(call), "{source}: missing {call}");
            }
            for call in absent {
                assert!(!shader.contains(call), "{source}: unexpected {call}");
            }
            assert!(!shader.contains("fn emission(") && !shader.contains("then the glow"));
            wgpu::naga::front::wgsl::parse_str(&shader).unwrap();
        }
        for (source, expected) in [
            (format!("{surface}\n{surface}"), "error"),
            (
                format!("{surface}\n{glow}\nfn extra() {{}}"),
                "must declare only the surface and emission functions",
            ),
            (
                format!("{surface}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return surface(base, uv, world); }}"),
                "surface shader at 2:",
            ),
            (
                format!("{surface}\nfn emission(base: vec3<f32>) -> vec3<f32> {{ return base; }}"),
                "surface shader at 2:1: expected fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32])",
            ),
            (
                format!("{surface}\nconst K = 1.0;\n{glow}"),
                "no other declarations",
            ),
        ] {
            let error = validate_surface_shader(&source).expect_err(&source);
            assert!(error.contains(expected), "expected {expected:?}: {error}");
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
                "expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32> or fn emission(",
            ),
            (
                format!("fn other() {{}}\n{SIGNATURE} {{ return base; }}"),
                "surface shader at 1:1: expected fn surface(",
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
