//! What eight Shader Values cost: one full-screen material that reads all
//! eight, changed every frame, beside the same numbers written in it.
use super::shared_value_probe::{cube, draw};
use super::{particle_probe::Harness, *};
use crate::material_view_probe::{camera, frame, material};
use rot_scene::shader_values::{ShaderValue, ShaderValueKind, ShaderValues};
use rot_scene::SceneDrawFrame;

const SIZE: [u32; 2] = [1920, 1080];
const SAMPLES: usize = 200;

fn values(at: f32) -> Arc<ShaderValues> {
    let list = std::array::from_fn::<_, 8, _>(|index| ShaderValue {
        name: format!("v{index}"),
        kind: ShaderValueKind::Vector4,
        default: [0.1 + at * 0.01, 0.2, 0.3, 0.4],
    });
    Arc::new(ShaderValues::new(&list))
}

#[test]
#[ignore = "measures eight Shader Values against none on a Vulkan GPU"]
fn bench_eight_shared_values() {
    let harness = Harness::new(SIZE, 1);
    let metrics = view_metrics(&harness.render, ViewKey::Scene).unwrap();
    assert!(metrics.lock().unwrap().timestamp_enabled);
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!(
        "{} at {}×{}, {SAMPLES} frames a run, load {}",
        harness.render.adapter.get_info().name,
        SIZE[0],
        SIZE[1],
        load().trim()
    );
    let source = |read: &dyn Fn(usize) -> String| {
        let sum: Vec<_> = (0..8).map(read).collect();
        format!(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ let sum = {}; return base * fract(sum.xyz + vec3<f32>(sum.w)); }}",
            sum.join(" + ")
        )
    };
    let wall = |source: &str| {
        frame(
            -0.6,
            &[cube("wall", [0.0; 3], [40.0, 40.0, 0.1], "wall")],
            &[("wall", material([0.7; 3], "", Some(source)))],
        )
    };
    let read = wall(&source(&|index| format!("shared.v{index}")));
    let none = wall(&source(&|_| "vec4<f32>(0.1, 0.2, 0.3, 0.4)".into()));
    let front = camera([0.0, 0.0, 6.0], Vec3::NEG_Z, Vec3::Y, false);
    let shown = |frame: &SceneDrawFrame, held: Option<Arc<ShaderValues>>| {
        let mut frame = frame.clone();
        frame.set_shader_values(held);
        harness.draw_from(&frame, &BTreeMap::new(), true, ShadingMode::Lit, front);
    };
    for frame in [&read, &none] {
        let mut frame = frame.clone();
        frame.set_shader_values(Some(values(0.0)));
        draw(&harness, &frame, front);
    }
    let names = ["no values", "eight, unread", "eight, read and changed"];
    let mut runs: [Vec<[f64; 2]>; 3] = Default::default();
    for round in 0..5 {
        for step in 0..3 {
            let case = (round + step) % 3;
            let start = {
                let m = metrics.lock().unwrap();
                [m.gpu_scene_us.len(), m.cpu_prepare_us.len()]
            };
            for tick in 0..SAMPLES {
                match case {
                    0 => shown(&none, None),
                    1 => shown(&none, Some(values(tick as f32))),
                    _ => shown(&read, Some(values(tick as f32))),
                }
            }
            let m = metrics.lock().unwrap();
            let median = |samples: &[f64]| {
                let mut sorted = samples.to_vec();
                sorted.sort_by(f64::total_cmp);
                sorted[sorted.len() / 2]
            };
            runs[case].push([
                median(&m.gpu_scene_us[start[0]..]),
                median(&m.cpu_prepare_us[start[1]..]),
            ]);
        }
    }
    for (name, runs) in names.iter().zip(&runs) {
        let show = |lane: usize| {
            let mut lane: Vec<_> = runs.iter().map(|run| run[lane]).collect();
            lane.sort_by(f64::total_cmp);
            format!("{:.1} µs ({:.1} to {:.1})", lane[2], lane[0], lane[4])
        };
        println!("{name}: GPU scene {}, CPU prepare {}", show(0), show(1));
    }
    println!("load {}", load().trim());
}
