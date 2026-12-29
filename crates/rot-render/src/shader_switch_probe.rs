//! Offscreen checks of shader switches: each setting draws what the shader
//! with that branch alone draws, only the settings in use compile, equal
//! settings share a bank, and a changed one keeps the old picture until its
//! pipelines are ready.
use super::particle_probe::Harness;
use super::shared_value_probe::{cube, differing, draw, draw_once, settle, MASK};
use super::*;
use crate::material_view_probe::{camera, dump, frame, material, SIZE};
use rot_scene::SceneDrawFrame;

const SURFACE: &str = "override moss: bool = true;
override worn: bool = false;
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    if moss { return base * vec3<f32>(0.2, 1.0, 0.1); }
    if worn { return base * 0.1; }
    return base;
}";
const HOLE: &str = "override hole: bool = true;
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 {
    return select(base, base * select(0.2, 0.9, world.x > 0.5), hole);
}";

/// How many sources the scene and shadow stores hold.
fn compiled(harness: &Harness) -> [usize; 2] {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    [
        resources.surface_banks.sources(),
        resources.shadow_masks.sources(),
    ]
}

/// Two boxes over a floor, both on `source`, with their own settings.
fn boxes(source: &str, switches: [&str; 2], extra: &str) -> SceneDrawFrame {
    // The scene is written as JSON, on one line.
    let source = &source.replace('\n', " ");
    let extra = switches.map(|on| format!(r#","shader_switches":{{{on}}}{extra}"#));
    frame(
        -0.7,
        &[
            cube("floor", [0.0, -0.05, 0.0], [12.0, 0.1, 12.0], "floor"),
            cube("left", [-1.5, 1.5, 0.0], [1.5, 0.05, 1.5], "left"),
            cube("right", [1.0, 1.5, 0.0], [2.0, 0.05, 2.0], "right"),
        ],
        &[
            ("left", material([0.7; 3], &extra[0], Some(source))),
            ("right", material([0.7; 3], &extra[1], Some(source))),
            ("floor", material([0.7; 3], "", None)),
        ],
    )
}

#[test]
#[ignore = "offscreen Vulkan shader switch readback and pipeline counts"]
fn shader_switches_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    println!("{}", harness.render.adapter.get_info().name);
    let above = camera([0.0, 9.0, -1.0], Vec3::NEG_Y, Vec3::NEG_Z, false);

    // Two materials, one shader, two settings: two of the four compile.
    let mixed = draw(
        &harness,
        &boxes(SURFACE, ["", r#""moss":false"#], ""),
        above,
    );
    assert_eq!(compiled(&harness)[0], 2, "only the settings in use");
    // A setting spelled out as the default is the default's own bank.
    let mossy = draw(&harness, &boxes(SURFACE, ["", r#""moss":true"#], ""), above);
    let clean = [r#""moss":false"#, r#""moss":false,"worn":false"#];
    let clean = draw(&harness, &boxes(SURFACE, clean, ""), above);
    assert_eq!(compiled(&harness)[0], 2, "equal settings share a bank");
    dump("switch-mixed", &mixed);
    assert!(differing(&mixed, &mossy) > 200 && differing(&mixed, &clean) > 200);

    // Each setting is what its branch alone draws.
    let only = |body: &str| {
        let source = format!(
            "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return {body}; }}"
        );
        draw(&harness, &boxes(&source, ["", ""], ""), above)
    };
    assert_eq!(
        differing(&mossy, &only("base * vec3<f32>(0.2, 1.0, 0.1)")),
        0
    );
    assert_eq!(differing(&clean, &only("base")), 0);

    // A setting nothing drew yet keeps a picture of the same shader until
    // it is ready, then shows itself.
    let worn = r#""moss":false,"worn":true"#;
    let shown = boxes(SURFACE, [worn, worn], "");
    let waiting = draw_once(&harness, &shown, above);
    assert_eq!(differing(&waiting, &clean), 0, "one switch away: clean");
    settle(&harness);
    let ready = draw_once(&harness, &shown, above);
    assert_eq!(differing(&ready, &only("base * 0.1")), 0);
    assert!(differing(&ready, &clean) > 200);

    // The same for a hole and its shadow.
    let harness = Harness::new(SIZE, 1);
    let holed = draw(&harness, &boxes(HOLE, ["", ""], MASK), above);
    assert_eq!(compiled(&harness), [1, 1]);
    let off = r#""hole":false"#;
    let shown = boxes(HOLE, [off, off], MASK);
    let waiting = draw_once(&harness, &shown, above);
    assert_eq!(
        differing(&waiting, &holed),
        0,
        "the hole and its shadow stay"
    );
    settle(&harness);
    let filled = draw_once(&harness, &shown, above);
    dump("switch-hole", &holed);
    dump("switch-filled", &filled);
    println!("hole off: {} pixels change", differing(&holed, &filled));
    assert!(differing(&holed, &filled) > 200);
    let plain = "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base; }";
    let plain = draw(&harness, &boxes(plain, ["", ""], MASK), above);
    assert_eq!(differing(&filled, &plain), 0);
}
