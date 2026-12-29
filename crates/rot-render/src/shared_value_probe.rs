//! Offscreen checks of Shader Values: a material reading one draws, in
//! every pass, exactly what the same material with the number written in it
//! draws. A pass that bound nothing would fail validation; one that bound
//! zeros would not match.
use super::particle_probe::Harness;
use super::*;
use crate::material_view_probe::{camera, dump, frame, material, mesh, SIZE};
use rot_scene::component_scene::TransformCameraPose;
use rot_scene::shader_values::{ShaderValue, ShaderValueKind, ShaderValues};
use rot_scene::SceneDrawFrame;
use std::time::Duration;

/// Eight values, so each read is of a row of its own.
fn values(glow: f32, cut: f32, lift: f32, tint: [f32; 3]) -> Arc<ShaderValues> {
    use ShaderValueKind::{Color, Number, Vector2, Vector4};
    let row = |name: &str, kind, default| ShaderValue {
        name: name.into(),
        kind,
        default,
    };
    Arc::new(ShaderValues::new(&[
        row("unused", Vector4, [9.0; 4]),
        row("glow", Number, [glow, 0.0, 0.0, 0.0]),
        row("spare", Vector2, [7.0, 7.0, 0.0, 0.0]),
        row("cut", Number, [cut, 0.0, 0.0, 0.0]),
        row("tint", Color, [tint[0], tint[1], tint[2], 0.0]),
        row("a", Number, [5.0, 0.0, 0.0, 0.0]),
        row("b", Number, [6.0, 0.0, 0.0, 0.0]),
        row("lift", Number, [lift, 0.0, 0.0, 0.0]),
    ]))
}

pub(super) fn settle(harness: &Harness) {
    {
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        resources.surface_banks.finish_pending();
        resources.shadow_masks.finish_pending();
    }
    std::thread::sleep(Duration::from_millis(10));
}

pub(super) fn draw_once(
    harness: &Harness,
    frame: &SceneDrawFrame,
    pose: TransformCameraPose,
) -> Vec<u8> {
    harness.draw_from(frame, &BTreeMap::new(), true, ShadingMode::Lit, pose)
}

/// One draw of the Game view, which keeps a temporal history.
fn draw_game(harness: &Harness, frame: &SceneDrawFrame, pose: TransformCameraPose) -> Vec<u8> {
    maintain_assets(&harness.render, &harness.context).unwrap();
    harness.composite(true, |ui| {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let mut navigation = NavigationOptions {
                view_key: ViewKey::Game,
                show_controls: false,
                player_view: true,
                temporal_aa: true,
                ..Default::default()
            };
            let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
            surface.set_transform_camera(Some(pose));
            render_viewport_draw_frame(
                ui,
                frame,
                &[],
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut navigation,
                surface,
            );
        });
    })
}

/// Draw with every shader compiled.
pub(super) fn draw(
    harness: &Harness,
    frame: &SceneDrawFrame,
    pose: TransformCameraPose,
) -> Vec<u8> {
    draw_once(harness, frame, pose);
    settle(harness);
    draw_once(harness, frame, pose)
}

const GLOW: &str = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3<f32>(GLOW, 0.0, 0.0); }";
const TINT: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return wet(base); } fn wet(base: vec3<f32>) -> vec3<f32> { return mix(base, TINT, GLOW); }";
const CUT: &str = "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * select(0.2, 0.9, world.x > CUT); }";
const LIFT: &str = "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return vec3<f32>(0.0, LIFT, 0.0); }";
const PLACE: &str = "fn position(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base + vec3<f32>(0.0, LIFT, 0.0); }";
pub(super) const MASK: &str = r#","alpha_mode":"mask","alpha_cutoff":0.5,"double_sided":true"#;

/// `source` reading the project's values, and with the numbers in it.
fn pair(source: &str, held: &ShaderValues) -> [String; 2] {
    let number = |name: &str| format!("{:?}", held.get(held.index(name).unwrap())[0]);
    let tint = held.get(held.index("tint").unwrap());
    let written = source
        .replace("GLOW", &number("glow"))
        .replace("CUT", &number("cut"))
        .replace("LIFT", &number("lift"))
        .replace(
            "TINT",
            &format!("vec3<f32>({:?}, {:?}, {:?})", tint[0], tint[1], tint[2]),
        );
    let shared = source
        .replace("GLOW", "shared.glow")
        .replace("CUT", "shared.cut")
        .replace("LIFT", "shared.lift")
        .replace("TINT", "shared.tint");
    [shared, written]
}

pub(super) fn cube(id: &str, at: [f32; 3], scale: [f32; 3], material: &str) -> String {
    mesh(id, at, scale, r#"{"type":"cube"}"#, material)
}

pub(super) fn differing(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count()
}

#[test]
#[ignore = "offscreen Vulkan Shader Value readback in every pass that runs a material's functions"]
fn shared_values_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    println!("{}", harness.render.adapter.get_info().name);

    // Two shaders read the values, a third material reads none.
    let two = |sources: [&str; 2]| {
        frame(
            -0.6,
            &[
                cube("left", [-1.2, 0.0, 0.0], [1.0; 3], "left"),
                cube("right", [0.0; 3], [1.0; 3], "right"),
                cube("other", [1.2, 0.0, 0.0], [1.0; 3], "other"),
            ],
            &[
                ("left", material([0.3; 3], "", Some(sources[0]))),
                ("right", material([0.3; 3], "", Some(sources[1]))),
                ("other", material([0.3; 3], "", None)),
            ],
        )
    };
    let front = camera([0.0, 0.0, 6.0], Vec3::NEG_Z, Vec3::Y, false);
    let dry = values(0.0, 0.0, 0.0, [0.1, 0.2, 0.9]);
    let wet = values(0.75, 0.0, 0.0, [0.1, 0.2, 0.9]);
    let [[glow, glow_written], [tint, tint_written]] = [GLOW, TINT].map(|s| pair(s, &wet));
    let mut shown = two([&glow, &tint]);
    shown.set_shader_values(Some(Arc::clone(&dry)));
    let before = draw(&harness, &shown, front);
    shown.set_shader_values(Some(Arc::clone(&wet)));
    // The very next frame, with nothing compiled again.
    let after = draw_once(&harness, &shown, front);
    let written = draw(&harness, &two([&glow_written, &tint_written]), front);
    dump("shared-dry", &before);
    dump("shared-wet", &after);
    println!(
        "two materials: {} pixels change, {} differ from the numbers written in",
        differing(&before, &after),
        differing(&after, &written)
    );
    assert_eq!(differing(&after, &written), 0);
    let column = SIZE[0] as usize;
    let changed = |from: f32, to: f32| {
        let row = SIZE[1] as usize / 2 * column;
        let range = row + (from * column as f32) as usize..row + (to * column as f32) as usize;
        differing(
            &before[range.start * 4..range.end * 4],
            &after[range.start * 4..range.end * 4],
        )
    };
    assert!(changed(0.1, 0.4) > 20 && changed(0.4, 0.6) > 20);
    assert_eq!(
        changed(0.7, 1.0),
        0,
        "the material without one is unchanged"
    );

    // The alpha function in the surface and its shadow, a moved vertex in
    // the surface and its shadow, a moved shading position, and the motion
    // vectors of all of them.
    let slab = |shader: &str, extra: &str, temporal: bool| {
        let mut frame = frame(
            -0.7,
            &[
                cube("floor", [0.0, -0.05, 0.0], [12.0, 0.1, 12.0], "floor"),
                cube("slab", [0.5, 2.0, 0.0], [2.0, 0.05, 2.0], "slab"),
            ],
            &[
                ("slab", material([0.7; 3], extra, Some(shader))),
                ("floor", material([0.7; 3], "", None)),
            ],
        );
        if temporal {
            frame.set_post_override(Some(Arc::new(rot_scene::PostProcess {
                anti_aliasing: rot_scene::AntiAliasing::Taa,
                ..Default::default()
            })));
        }
        frame
    };
    let above = camera([0.0, 9.0, -2.4], Vec3::NEG_Y, Vec3::NEG_Z, false);
    let side = camera([0.0, 3.0, 9.0], Vec3::NEG_Z, Vec3::Y, false);
    for (name, source, extra) in [
        ("alpha", CUT, MASK),
        ("vertex_offset", LIFT, ""),
        ("masked vertex_offset", &format!("{CUT} {LIFT}"), MASK),
        ("position", PLACE, ""),
    ] {
        for (view, pose) in [("above", above), ("side", side)] {
            let [rest, held] = [
                values(0.0, -5.0, 0.0, [0.0; 3]),
                values(0.0, 0.5, 0.6, [0.0; 3]),
            ];
            let [shared, written] = pair(source, &held);
            let mut shown = slab(&shared, extra, false);
            shown.set_shader_values(Some(rest));
            let rest = draw(&harness, &shown, pose);
            shown.set_shader_values(Some(held));
            // One draw: the shadow map follows in the same frame.
            let moved = draw_once(&harness, &shown, pose);
            let written = draw(&harness, &slab(&written, extra, false), pose);
            assert_eq!(differing(&moved, &written), 0, "{name} from {view}");
            let changed = differing(&rest, &moved);
            println!("{name} from {view}: {changed} pixels change, none differ from the numbers written in");
            if name != "position" {
                assert!(changed > 200, "{name} from {view}: {changed}");
            }
        }
    }

    // Temporal anti-aliasing holds a still picture; a changed value alone
    // moves it on, to what a new view of the new value holds.
    let [shared, written] = pair(CUT, &values(0.0, 0.5, 0.0, [0.0; 3]));
    let held = |harness: &Harness, frame: &SceneDrawFrame| {
        draw_game(harness, frame, above);
        settle(harness);
        for _ in 0..80 {
            draw_game(harness, frame, above);
        }
        draw_game(harness, frame, above)
    };
    let mut still = slab(&shared, MASK, true);
    still.set_shader_values(Some(values(0.0, -5.0, 0.0, [0.0; 3])));
    let old = held(&harness, &still);
    assert_eq!(differing(&old, &draw_game(&harness, &still, above)), 0);
    still.set_shader_values(Some(values(0.0, 0.5, 0.0, [0.0; 3])));
    let new = held(&harness, &still);
    let expected = held(&Harness::new(SIZE, 1), &slab(&written, MASK, true));
    let far = |a: &[u8], b: &[u8]| {
        let pairs = a.iter().zip(b);
        pairs.filter(|(a, b)| a.abs_diff(**b) > 12).count()
    };
    println!(
        "temporal: {} channels change, {} stay far from a new view",
        far(&old, &new),
        far(&new, &expected)
    );
    assert!(far(&old, &new) > 600);
    assert!(far(&new, &expected) < 40);

    // The material preview.
    for shape in material_preview::PreviewShape::ALL {
        let paint = |source: &str| rot_scene::OpaqueMaterial {
            surface_shader: Some(source.into()),
            ..Default::default()
        };
        let [shared, written] = [&tint, &tint_written].map(|source| {
            let (mut frame, pose) =
                material_preview::material_preview(&paint(source), shape).unwrap();
            frame.set_shader_values(Some(Arc::clone(&wet)));
            draw(&harness, &frame, pose)
        });
        assert_eq!(differing(&shared, &written), 0, "preview {shape:?}");
    }

    // A frame without the project's list draws the material as built in,
    // never with zeros.
    let mut bare = two([&glow, &tint]);
    bare.set_shader_values(None);
    let plain = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }";
    let bare = draw(&harness, &bare, front);
    let built_in = draw(&harness, &two([plain, plain]), front);
    assert_eq!(differing(&bare, &built_in), 0);
}

#[test]
#[ignore = "offscreen Vulkan reflection capture of a material reading a Shader Value"]
fn shared_values_reflection_gpu_probe() {
    let mut baker = probe_capture::tests::vulkan_baker();
    let held = values(3.0, 0.0, 0.0, [0.0; 3]);
    let mut capture = |source: &str| {
        let mut frame = frame(
            -0.6,
            &[cube("lamp", [0.0, 0.0, -3.0], [2.0; 3], "lamp")],
            &[("lamp", material([0.3; 3], "", Some(source)))],
        );
        frame.set_shader_values(Some(Arc::clone(&held)));
        baker
            .bake(
                probe_capture::ProbeCaptureInputs {
                    frame: &frame,
                    meshes: &BTreeMap::new(),
                    textures: &BTreeMap::new(),
                    position: [0.0; 3],
                },
                &std::sync::atomic::AtomicBool::new(false),
                |_| {},
            )
            .unwrap()
    };
    let [shared, written] = pair(GLOW, &held);
    let [shared, written] = [capture(&shared), capture(&written)];
    let dark = capture(&GLOW.replace("GLOW", "0.0"));
    assert!(shared == written, "the capture reads the value");
    assert!(shared != dark, "and the value lights it");
}
