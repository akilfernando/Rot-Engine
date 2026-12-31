//! What Area Lights and cookies cost the Scene pass, timed with the GPU's
//! timestamps. It asserts nothing about the times.
use crate::decal_sample_probe::{game_frame, load_average};
use crate::particle_probe::Harness;
use crate::*;
use profiler::{Gpu, GpuPass, Receipt};
use rot_scene::component_scene::ComponentScene;

/// A camera straight down at a floor filling the image, under `count` lights
/// of `kind` in a grid. Each reaches the whole floor when `near` is false,
/// or about a sixteenth of the image when it is true.
fn scene(kind: &str, count: usize, near: bool, cookies: usize) -> ComponentScene {
    let object = |id: &str, transform: String, component: String| {
        format!(
            r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
            "transform":{transform},"components":[{component}]}}"#
        )
    };
    let place = |at: [f32; 3], turn: f32, scale: [f32; 3]| {
        format!(r#"{{"translation":{at:?},"rotation":[{turn:?},0,0],"scale":{scale:?}}}"#)
    };
    let down = -std::f32::consts::FRAC_PI_2;
    let mut objects = vec![
        object(
            "camera",
            place([0.0, 10.0, 0.0], down, [1.0; 3]),
            r#"{"id":"camera-camera","enabled":true,"type":"camera",
            "view":{"type":"transform_perspective","vertical_fov_degrees":45.0}}"#
                .into(),
        ),
        object(
            "floor",
            place([0.0, -0.1, 0.0], 0.0, [40.0, 0.2, 40.0]),
            r#"{"id":"floor-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{"type":"cube"},"tint":[0.55,0.55,0.52,1.0]}"#
                .into(),
        ),
        object(
            "sun",
            place([0.0, 5.0, 0.0], -1.0, [1.0; 3]),
            r#"{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
            "intensity":0.5,"kind":{"type":"directional"}}"#
                .into(),
        ),
    ];
    let columns = (count as f32).sqrt().ceil().max(1.0) as usize;
    let range = if near { 3.0 } else { 40.0 };
    let kind = match kind {
        "point" => format!(r#"{{"type":"point","range":{range:?}}}"#),
        "shadowed point" => {
            format!(r#"{{"type":"point","range":{range:?},"shadow":{{"enabled":true}}}}"#)
        }
        "soft point" => format!(
            r#"{{"type":"point","range":{range:?},"shadow":{{"enabled":true,"softness":1.0}}}}"#
        ),
        "spot" => format!(
            r#"{{"type":"spot","range":{range:?},"inner_degrees":60.0,"outer_degrees":75.0}}"#
        ),
        "disc" => {
            format!(r#"{{"type":"area","range":{range:?},"shape":{{"type":"disc","radius":0.4}}}}"#)
        }
        _ => format!(
            r#"{{"type":"area","range":{range:?},"shape":{{"type":"rectangle","width":1.0,"height":0.6}}}}"#
        ),
    };
    for index in 0..count {
        let cell = |at: usize, size: f32| ((at as f32 + 0.5) / columns as f32 - 0.5) * size;
        let at = [cell(index % columns, 13.0), 2.0, cell(index / columns, 7.0)];
        let cookie = match cookies {
            0 => String::new(),
            cookies => format!(r#","cookie":{{"texture":"p{:02}"}}"#, index % cookies),
        };
        objects.push(object(
            &format!("light-{index:03}"),
            place(at, down, [1.0; 3]),
            format!(
                r#"{{"id":"light-{index:03}-light","enabled":true,"type":"light",
                "color":[1,1,1],"intensity":0.2,"kind":{kind}{cookie}}}"#
            ),
        ));
    }
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{"id":"light-cost",
        "objects":[{}],"background":[0,0,0],"gameplay_camera":"camera-camera",
        "display":{{"type":"surface_hdr","exposure_stops":0.0}}}}}}"#,
        objects.join(",")
    );
    ComponentScene::read_json(file.as_bytes()).unwrap()
}

/// `cargo test -p rot-render --lib light_shape_cost_timing -- --ignored --nocapture`
#[test]
#[ignore = "GPU timing of Area Lights and cookies at 1080p"]
fn light_shape_cost_timing() {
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
    let textures: BTreeMap<_, _> = (0..16)
        .map(|index| {
            (
                format!("p{index:02}"),
                crate::light_cookies::tests::quarters(512),
            )
        })
        .collect();
    let cases = [
        ("sun only", scene("point", 0, false, 0)),
        ("8 points, all reach", scene("point", 8, false, 0)),
        // The atlas has room for the maps of two.
        (
            "2 points with shadows",
            scene("shadowed point", 2, false, 0),
        ),
        ("2 points, soft shadows", scene("soft point", 2, false, 0)),
        ("8 rectangles, all reach", scene("rectangle", 8, false, 0)),
        ("8 discs, all reach", scene("disc", 8, false, 0)),
        ("64 points, Range 3 m", scene("point", 64, true, 0)),
        ("64 rectangles, Range 3 m", scene("rectangle", 64, true, 0)),
        ("64 points, all reach", scene("point", 64, false, 0)),
        ("64 rectangles, all reach", scene("rectangle", 64, false, 0)),
        ("16 spots, all reach", scene("spot", 16, false, 0)),
        ("16 spots, one cookie", scene("spot", 16, false, 1)),
        ("16 spots, 16 cookies", scene("spot", 16, false, 16)),
    ];
    let (runs, frames) = (5, 12);
    let mut results = vec![Vec::new(); cases.len()];
    // Interleaved, so a change in the machine's load reaches each case.
    for _ in 0..runs {
        for (medians, (_, scene)) in results.iter_mut().zip(&cases) {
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
