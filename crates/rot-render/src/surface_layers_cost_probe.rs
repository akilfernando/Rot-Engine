//! What a height map and a coat cost the Scene pass, timed with the GPU's
//! timestamps. It asserts nothing about the times.
use super::probe::{bumps, picture};
use crate::decal_sample_probe::{game_frame, load_average};
use crate::particle_probe::Harness;
use crate::*;
use profiler::{Gpu, GpuPass, Receipt};
use rot_assets::TextureRole;
use rot_scene::component_scene::ComponentScene;

/// A floor filling the image, seen `angle` degrees off straight down, with
/// a colour and a normal map and `extra` material fields.
fn scene(angle: f32, points: usize, extra: &str) -> ComponentScene {
    let (sin, cos) = angle.to_radians().sin_cos();
    let object = |id: &str, transform: String, component: String| {
        format!(
            r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
            "transform":{transform},"components":[{component}]}}"#
        )
    };
    let place = |at: [f32; 3], turn: f32, scale: [f32; 3]| {
        format!(r#"{{"translation":{at:?},"rotation":[{turn:?},0,0],"scale":{scale:?}}}"#)
    };
    let mut objects = vec![
        object(
            "camera",
            place(
                [0.0, 10.0 * cos, 10.0 * sin],
                angle.to_radians() - std::f32::consts::FRAC_PI_2,
                [1.0; 3],
            ),
            r#"{"id":"camera-camera","enabled":true,"type":"camera",
            "view":{"type":"transform_perspective","vertical_fov_degrees":20.0}}"#
                .into(),
        ),
        object(
            "floor",
            place([0.0, -0.1, 0.0], 0.0, [80.0, 0.2, 80.0]),
            r#"{"id":"floor-mesh","enabled":true,"type":"mesh_renderer","material":"floor",
            "geometry":{"type":"cube"},"tint":[1.0,1.0,1.0,1.0]}"#
                .into(),
        ),
        object(
            "sun",
            place([0.0, 5.0, 0.0], -1.0, [1.0; 3]),
            r#"{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
            "intensity":1.0,"kind":{"type":"directional"}}"#
                .into(),
        ),
    ];
    for index in 0..points {
        objects.push(object(
            &format!("point-{index}"),
            place([index as f32 - 3.5, 2.0, 0.0], 0.0, [1.0; 3]),
            format!(
                r#"{{"id":"point-{index}-light","enabled":true,"type":"light",
                "color":[1,1,1],"intensity":0.2,"kind":{{"type":"point","range":40.0}}}}"#
            ),
        ));
    }
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{"id":"layer-cost",
        "objects":[{}],"background":[0,0,0],"gameplay_camera":"camera-camera",
        "sky":{{"zenith":[0.1,0.3,0.7],"horizon":[0.6,0.7,0.9],"ground":[0.1,0.1,0.1],"intensity":1.0}},
        "materials":{{"floor":{{"name":"Floor","tint":[0.8,0.8,0.8],
        "base_color_texture":"color","normal_texture":"normal","uv_tiling":[40.0,40.0],
        "filter":"linear","address":"repeat",
        "response":{{"type":"dielectric","roughness":0.6}}{extra}}}}},
        "display":{{"type":"surface_hdr","exposure_stops":0.0}}}}}}"#,
        objects.join(",")
    );
    ComponentScene::read_json(file.as_bytes()).unwrap()
}

/// `cargo test -p rot-render --lib surface_layers_cost_timing -- --ignored --nocapture`
#[test]
#[ignore = "GPU timing of height maps and coats at 1080p"]
fn surface_layers_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    if !harness
        .render
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY)
    {
        eprintln!("no timestamps on {}", info.name);
        return;
    }
    let textures = BTreeMap::from([
        (
            "color".to_owned(),
            picture(TextureRole::BaseColor, 256, |x, y| [x as u8, y as u8, 128]),
        ),
        (
            "normal".to_owned(),
            picture(TextureRole::Normal, 256, |x, _| {
                [96 + x as u8 / 4, 128, 250]
            }),
        ),
        (
            "bumps".to_owned(),
            picture(TextureRole::Data, 256, |x, y| bumps(x % 64, y % 64)),
        ),
    ]);
    const HEIGHT: &str = r#","height_texture":"bumps","height":0.05"#;
    const COAT: &str = r#","coat":1.0"#;
    let both = format!("{HEIGHT}{COAT}");
    let maps = format!(r#"{COAT},"coat_texture":"bumps","coat_roughness_texture":"bumps""#);
    let cases = [
        ("neither, seen from above", scene(0.0, 0, "")),
        ("height, seen from above", scene(0.0, 0, HEIGHT)),
        ("coat, seen from above", scene(0.0, 0, COAT)),
        ("both, seen from above", scene(0.0, 0, &both)),
        ("neither, 70 degrees off", scene(70.0, 0, "")),
        ("height, 70 degrees off", scene(70.0, 0, HEIGHT)),
        ("coat, 70 degrees off", scene(70.0, 0, COAT)),
        ("coat and maps, 70 off", scene(70.0, 0, &maps)),
        ("both, 70 degrees off", scene(70.0, 0, &both)),
        ("neither, 8 points", scene(0.0, 8, "")),
        ("coat, 8 points", scene(0.0, 8, COAT)),
    ];
    let (runs, frames) = (6, 12);
    let mut results = vec![Vec::new(); cases.len()];
    // Interleaved, so a change in the machine's load reaches each case, and
    // turned around each time, so no case always follows the same one.
    for run in 0..runs {
        let mut order: Vec<usize> = (0..cases.len()).collect();
        if run % 2 == 1 {
            order.reverse();
        }
        for index in order {
            let (medians, scene) = (&mut results[index], &cases[index].1);
            game_frame(&harness, scene, &textures, false, None);
            let mut times: Vec<f64> = (0..frames)
                .filter_map(|_| {
                    let receipt = Some(Receipt::default());
                    let sample = game_frame(&harness, scene, &textures, false, receipt)
                        .1
                        .unwrap();
                    matches!(sample.gpu, Gpu::MeasuredUs(_))
                        .then(|| sample.passes.get(GpuPass::Scene))
                        .flatten()
                })
                .collect();
            times.sort_by(f64::total_cmp);
            medians.extend(times.get(times.len() / 2));
        }
    }
    eprintln!(
        "Scene pass GPU time at 1920x1080 on {}, median of {frames} frames a run, {runs} runs (load average {}):",
        info.name,
        load_average()
    );
    for (medians, (name, _)) in results.iter_mut().zip(&cases) {
        medians.sort_by(f64::total_cmp);
        let at = |index: usize| medians.get(index).copied().unwrap_or(f64::NAN);
        eprintln!(
            "  {name:<26} median {:>8.1} us, runs {:.1}..{:.1} us",
            at(medians.len() / 2),
            at(0),
            at(medians.len().saturating_sub(1))
        );
    }
}
