//! What a material shader's loops cost on the GPU: a floor filling a
//! 1080p Game view, shaded by sources of growing checker cost, timed with
//! the GPU's timestamps. The figures chose `shader_check::MAX_COST`.
use super::decal_sample_probe::{game_frame, load_average};
use super::{particle_probe::Harness, *};
use profiler::{Gpu, GpuPass, Receipt};
use rot_scene::component_scene::ComponentScene;

/// A floor seen from above, filling the view, with `shader` on it.
fn floor_scene(shader: Option<&str>) -> ComponentScene {
    let material = shader.map_or_else(String::new, |source| {
        format!(
            r#","materials":{{"floor":{{"name":"Floor","tint":[0.55,0.55,0.52],"filter":"linear","address":"repeat","response":{{"type":"dielectric","roughness":0.6}},"surface_shader":{}}}}}"#,
            serde_json::to_string(source).unwrap()
        )
    });
    let floor_material = if shader.is_some() {
        r#","material":"floor""#
    } else {
        ""
    };
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"material-cost","objects":[
        {{"id":"camera","name":"Camera","enabled":true,"parent":null,
        "transform":{{"translation":[0,10,0],"rotation":[-1.5707963,0,0],"scale":[1,1,1]}},
        "components":[{{"id":"camera-camera","enabled":true,"type":"camera",
        "view":{{"type":"transform_perspective","vertical_fov_degrees":45.0}}}}]}},
        {{"id":"sun","name":"Sun","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[-0.9,0.4,0],"scale":[1,1,1]}},
        "components":[{{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{{"type":"directional"}}}}]}},
        {{"id":"floor","name":"Floor","enabled":true,"parent":null,
        "transform":{{"translation":[0,-0.1,0],"rotation":[0,0,0],"scale":[40,0.2,40]}},
        "components":[{{"id":"floor-mesh","enabled":true,"type":"mesh_renderer",
        "geometry":{{"type":"cube"}},"tint":[1,1,1,1]{floor_material}}}]}}]{material},
        "background":[0,0,0],"gameplay_camera":"camera-camera",
        "display":{{"type":"surface_hdr","exposure_stops":0.0}}}}}}"#
    );
    ComponentScene::read_json(file.as_bytes()).unwrap()
}

/// A surface whose two nested loops run `outer` times 64 turns of trigonometry.
pub(super) fn looping_source(outer: usize) -> String {
    format!(
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{
    var sum = 0.0;
    for (var i = 0; i < {outer}; i++) {{
        for (var j = 0; j < 64; j++) {{
            sum += sin(world.x * f32(i) + f32(j)) * cos(world.z * f32(j)) * 0.001;
        }}
    }}
    return base * fract(sum);
}}"
    )
}

/// The Scene pass's GPU time at 1080p for a floor without a shader, with
/// a straight-line one and with loops of growing cost, each figure the
/// checker's. Prints each case's median and range; asserts nothing about
/// the times. On this workstation run it on the Intel adapter:
/// `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json cargo test -p rot-render --lib material_shader_cost_timing -- --ignored --nocapture`.
#[test]
#[ignore = "GPU timing of material shader loops at 1080p"]
fn material_shader_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    let timestamps = harness
        .render
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY);
    eprintln!(
        "material cost adapter: {} ({:?}), timestamps {timestamps}, {} build",
        info.name,
        info.driver,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    if !timestamps {
        return;
    }
    let straight = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base * (0.5 + 0.5 * sin(world.x * 3.0));
}"
    .to_owned();
    let mut cases: Vec<(String, Option<String>)> = vec![
        ("no shader".into(), None),
        ("straight".into(), Some(straight)),
    ];
    // Past the limit the checker refuses a source and the floor draws
    // plain, so only accepted costs are timed here.
    for outer in [1, 2] {
        cases.push((format!("loops {outer}x64"), Some(looping_source(outer))));
    }
    let costs: Vec<_> = cases
        .iter()
        .map(|(_, source)| source.as_deref().map_or(0, material_shader::cost_for_tests))
        .collect();
    let textures = BTreeMap::new();
    let runs = 5;
    let frames = 20;
    let mut results: Vec<Vec<f64>> = vec![Vec::new(); cases.len()];
    // Interleave the cases so a change in the machine's load reaches each.
    for _ in 0..runs {
        for (index, (_, source)) in cases.iter().enumerate() {
            let scene = floor_scene(source.as_deref());
            game_frame(&harness, &scene, &textures, false, None);
            let mut times: Vec<f64> = (0..frames)
                .filter_map(|_| {
                    let (_, sample) =
                        game_frame(&harness, &scene, &textures, false, Some(Receipt::default()));
                    let sample = sample.unwrap();
                    matches!(sample.gpu, Gpu::MeasuredUs(_))
                        .then(|| sample.passes.get(GpuPass::Scene))
                        .flatten()
                })
                .collect();
            times.sort_by(f64::total_cmp);
            if let Some(median) = times.get(times.len() / 2) {
                results[index].push(*median);
            }
        }
    }
    eprintln!(
        "material shader cost, Scene pass GPU time at 1920x1080, median of {frames} frames per run, {runs} runs (load average {}):",
        load_average()
    );
    for (((name, _), cost), medians) in cases.iter().zip(&costs).zip(&mut results) {
        medians.sort_by(f64::total_cmp);
        let middle = medians.get(medians.len() / 2).copied().unwrap_or(f64::NAN);
        eprintln!(
            "  {name:<14} cost {cost:>6}  median {middle:>9.1} us, runs {:.1}..{:.1} us",
            medians.first().copied().unwrap_or(f64::NAN),
            medians.last().copied().unwrap_or(f64::NAN)
        );
    }
}
