//! Offscreen check of `vertex_offset`: a panel lifted by its material
//! covers pixels its rest shape does not, an offset past the limit draws
//! at the limit, and a lifted slab's shadow on the floor moves with it.
use super::particle_probe::Harness;
use super::*;
use crate::material_view_probe::{camera, dump, frame, material, mesh, pixel, project, sum};
use rot_scene::component_scene::TransformCameraPose;
use rot_scene::SceneDrawFrame;
use std::time::Duration;

/// Lifts every vertex by the material's `lift` parameter; reading the
/// seconds of Play keeps the lighting block in the vertex stage too.
const LIFT: &str = "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, lift: f32) -> vec3<f32> { return vec3<f32>(0.0, lift + time * 0.0, 0.0); }";

/// Lifts every vertex by `lift` through the noise: gradient noise is 0.5 at
/// every whole-number point, and cell noise up to 1 is held off by `min`.
const NOISE_LIFT: &str = "fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, lift: f32) -> vec3<f32> { let flat = gradient_noise(vec2<f32>(3.0, -4.0)) * 2.0; let cells = min(cell_noise(world.xz), 0.0); return vec3<f32>(0.0, lift * flat + cells, 0.0); }";

/// A material with `lift`, or none for the rest shape.
fn paint(lift: Option<f32>) -> String {
    paint_with(LIFT, lift)
}

/// A material whose `source` reads `lift`, or none for the rest shape.
fn paint_with(source: &str, lift: Option<f32>) -> String {
    match lift {
        Some(lift) => material(
            [0.7, 0.7, 0.7],
            &format!(r#","shader_parameters":{{"lift":[{lift:?},0,0,0]}}"#),
            Some(source),
        ),
        None => material([0.7, 0.7, 0.7], "", None),
    }
}

#[test]
#[ignore = "offscreen Vulkan vertex offset and shadow readback"]
fn material_vertex_gpu_probe() {
    let textures = BTreeMap::new();
    let harness = Harness::new(crate::material_view_probe::SIZE, 1);
    let draw = |frame: &SceneDrawFrame, pose: TransformCameraPose| {
        harness.draw_from(frame, &textures, false, ShadingMode::Lit, pose);
        {
            let mut renderer = harness.render.renderer.write();
            let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
            resources.surface_banks.finish_pending();
            resources.shadow_masks.finish_pending();
        }
        std::thread::sleep(Duration::from_millis(10));
        harness.draw_from(frame, &textures, true, ShadingMode::Lit, pose)
    };

    // A grey 1 m panel facing the camera in front of a red wall.
    let panel_scene_with = |source: &str, lift: Option<f32>| {
        frame(
            -0.9,
            &[
                mesh(
                    "panel",
                    [0.0, 1.0, 0.0],
                    [1.0, 1.0, 0.05],
                    r#"{"type":"cube"}"#,
                    "panel",
                ),
                mesh(
                    "wall",
                    [0.0, 1.5, -1.5],
                    [6.0, 4.0, 0.1],
                    r#"{"type":"cube"}"#,
                    "red",
                ),
            ],
            &[
                ("panel", paint_with(source, lift)),
                ("red", material([0.9, 0.05, 0.05], "", None)),
            ],
        )
    };
    let panel_scene = |lift: Option<f32>| panel_scene_with(LIFT, lift);
    let pose = camera([0.0, 1.5, 5.0], Vec3::NEG_Z, Vec3::Y, false);
    let [rest, half, one, five] =
        [None, Some(0.5), Some(1.0), Some(5.0)].map(|lift| draw(&panel_scene(lift), pose));
    dump("vertex-panel-rest", &rest);
    dump("vertex-panel-half", &half);
    dump("vertex-panel-one", &one);
    dump("vertex-panel-five", &five);
    // The panel spans y 0.5 to 1.5 at rest and 1.0 to 2.0 lifted by 0.5.
    let above = project(&pose, Vec3::new(0.0, 1.75, 0.03));
    let below = project(&pose, Vec3::new(0.0, 0.7, 0.03));
    let red = |rgb: [i32; 3]| rgb[0] > rgb[1] + 40 && rgb[0] > rgb[2] + 40;
    let grey = |rgb: [i32; 3]| (rgb[0] - rgb[1]).abs() < 20 && rgb[1] > 20;
    let [r_above, r_below] = [above, below].map(|at| pixel(&rest, at));
    let [h_above, h_below] = [above, below].map(|at| pixel(&half, at));
    println!(
        "panel: rest above {r_above:?} below {r_below:?}; lifted 0.5 above {h_above:?} below {h_below:?}"
    );
    assert!(red(r_above) && grey(r_below), "rest shape");
    assert!(
        grey(h_above),
        "lifted, the panel covers a pixel the rest shape does not: {h_above:?}"
    );
    assert!(
        red(h_below),
        "lifted, the wall shows where it stood: {h_below:?}"
    );
    // 5 m is held at 1 m: the same picture as a 1 m lift, unlike 0.5 m.
    let differing = |a: &[u8], b: &[u8]| {
        a.chunks(4)
            .zip(b.chunks(4))
            .filter(|(a, b)| (0..3).any(|c| (i32::from(a[c]) - i32::from(b[c])).abs() > 2))
            .count()
    };
    let (five_one, one_half) = (differing(&five, &one), differing(&one, &half));
    println!("pixels differing: 5 m vs 1 m {five_one}, 1 m vs 0.5 m {one_half}");
    assert_eq!(five_one, 0, "an offset of 5 m draws at 1 m");
    assert!(one_half > 200, "1 m and 0.5 m differ");
    // The noise builtins run per vertex: a lift of 0.5 through them draws
    // the 0.5 m picture, unlike the rest shape.
    let noise = draw(&panel_scene_with(NOISE_LIFT, Some(0.5)), pose);
    dump("vertex-panel-noise", &noise);
    let (noise_half, noise_rest) = (differing(&noise, &half), differing(&noise, &rest));
    println!("noise lift: {noise_half} pixels differ from 0.5 m, {noise_rest} from rest");
    assert_eq!(noise_half, 0, "noise lifts the panel 0.5 m");
    assert!(noise_rest > 200, "the noise moved the panel");

    // A slab 2 m above a floor, its shadow thrown toward -Z by a Sun
    // pitched 0.7 rad, seen from straight above; lifted 0.5 m, the shadow
    // moves 0.5 / tan(0.7) further.
    let slab_scene_with = |source: &str, slab: bool, lift: Option<f32>| {
        let mut objects = vec![mesh(
            "floor",
            [0.0, -0.05, 0.0],
            [12.0, 0.1, 12.0],
            r#"{"type":"cube"}"#,
            "floor",
        )];
        if slab {
            objects.push(mesh(
                "slab",
                [0.0, 2.0, 0.0],
                [2.0, 0.05, 2.0],
                r#"{"type":"cube"}"#,
                "slab",
            ));
        }
        frame(
            -0.7,
            &objects,
            &[
                ("slab", paint_with(source, lift)),
                ("floor", material([0.7, 0.7, 0.7], "", None)),
            ],
        )
    };
    let slab_scene = |slab: bool, lift: Option<f32>| slab_scene_with(LIFT, slab, lift);
    let pose = camera([0.0, 9.0, -2.4], Vec3::NEG_Y, Vec3::NEG_Z, false);
    let [open, still, lifted] = [(false, None), (true, None), (true, Some(0.5))]
        .map(|(slab, lift)| draw(&slab_scene(slab, lift), pose));
    dump("vertex-shadow-none", &open);
    dump("vertex-shadow-rest", &still);
    dump("vertex-shadow-lifted", &lifted);
    // At rest the shadow covers z -3.38 to -1.38; lifted, -3.97 to -1.97.
    let near = project(&pose, Vec3::new(0.0, 0.0, -1.6));
    let far = project(&pose, Vec3::new(0.0, 0.0, -3.7));
    let [o_near, o_far] = [near, far].map(|at| pixel(&open, at));
    let [s_near, s_far] = [near, far].map(|at| pixel(&still, at));
    let [l_near, l_far] = [near, far].map(|at| pixel(&lifted, at));
    println!(
        "floor: no slab near {o_near:?} far {o_far:?}; rest near {s_near:?} far {s_far:?}; lifted near {l_near:?} far {l_far:?}"
    );
    assert!(sum(s_near) + 60 < sum(o_near), "the rest slab shades near");
    assert!(
        (sum(s_far) - sum(o_far)).abs() <= 6,
        "but not far: {o_far:?} -> {s_far:?}"
    );
    assert!(
        (sum(l_near) - sum(o_near)).abs() <= 6,
        "lifted, its shadow leaves near: {o_near:?} -> {l_near:?}"
    );
    assert!(
        sum(l_far) + 60 < sum(o_far),
        "and reaches far: {o_far:?} -> {l_far:?}"
    );
    // The shadow pass defines the noise too and moves the shadow alike.
    let noise_shadow = draw(&slab_scene_with(NOISE_LIFT, true, Some(0.5)), pose);
    dump("vertex-shadow-noise", &noise_shadow);
    let differing_shadow = differing(&noise_shadow, &lifted);
    println!("noise-lifted slab: {differing_shadow} pixels differ from the 0.5 m lift");
    assert_eq!(differing_shadow, 0, "the noise-lifted shadow matches");

    // The material editor's preview draws a moving material on each shape,
    // moved.
    let scene_material =
        |lift: Option<f32>| frame(0.0, &[], &[("m", paint(lift))]).scene().materials["m"].clone();
    let (rest, moving) = (scene_material(None), scene_material(Some(0.5)));
    for shape in material_preview::PreviewShape::ALL {
        let [still, moved] = [&rest, &moving].map(|material| {
            let (frame, pose) = material_preview::material_preview(material, shape).unwrap();
            draw(&frame, pose)
        });
        let changed = differing(&still, &moved);
        println!("preview {shape:?}: {changed} pixels moved");
        assert!(changed > 100, "{shape:?}");
    }
}
