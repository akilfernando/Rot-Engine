//! Offscreen check of the view builtins and Mask alpha: a sphere whose
//! emission is a fresnel rim, from a perspective and an orthographic
//! camera, and a Mask material whose `alpha` function cuts a hole that
//! shows what is behind it and lets the Sun through in its shadow.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection,
};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};
use std::time::Duration;

pub(super) const SIZE: [u32; 2] = [256, 192];
const FOV_DEGREES: f32 = 40.0;
const ORTHO_SIZE: f32 = 3.0;

fn object(id: &str, translation: [f32; 3], rotation: [f32; 3], component: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
        "transform":{{"translation":{translation:?},"rotation":{rotation:?},"scale":[1,1,1]}},
        "components":[{component}]}}"#
    )
}

pub(super) fn mesh(
    id: &str,
    translation: [f32; 3],
    scale: [f32; 3],
    geometry: &str,
    material: &str,
) -> String {
    format!(
        r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
        "transform":{{"translation":{translation:?},"rotation":[0,0,0],"scale":{scale:?}}},
        "components":[{{"id":"{id}-mesh","enabled":true,"type":"mesh_renderer",
        "geometry":{geometry},"tint":[1,1,1,1],"material":"{material}"}}]}}"#
    )
}

/// A sun pointing down at `pitch` radians toward -Z, casting a shadow, and
/// `objects` with `materials` (`(id, JSON)`), under a dim sky.
pub(super) fn frame(
    pitch: f32,
    objects: &[String],
    materials: &[(&str, String)],
) -> SceneDrawFrame {
    let mut all = vec![object(
        "sun",
        [0.0; 3],
        [pitch, 0.0, 0.0],
        r#"{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{"type":"directional","shadow":{"enabled":true,
        "quality":"standard","depth_bias_texels":0.8,"normal_bias_texels":0.7}}}"#,
    )];
    all.extend(objects.iter().cloned());
    let materials: Vec<_> = materials
        .iter()
        .map(|(id, json)| format!(r#""{id}":{json}"#))
        .collect();
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"material-view-probe","objects":[{}],"materials":{{{}}},
        "background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.1,0.12,0.16],"horizon":[0.12,0.12,0.14],
        "ground":[0.1,0.1,0.1],"intensity":0.3}}}}}}"#,
        all.join(","),
        materials.join(",")
    );
    let scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

pub(super) fn material(tint: [f32; 3], extra: &str, shader: Option<&str>) -> String {
    let shader = shader.map_or_else(String::new, |source| {
        // The probe sources hold no quote, backslash or line break.
        format!(r#","surface_shader":"{source}""#)
    });
    format!(
        r#"{{"name":"m","tint":{tint:?},"filter":"linear","address":"repeat",
        "response":{{"type":"dielectric","roughness":0.8}}{extra}{shader}}}"#
    )
}

pub(super) fn camera(
    eye: [f32; 3],
    forward: Vec3,
    up: Vec3,
    orthographic: bool,
) -> TransformCameraPose {
    TransformCameraPose {
        eye,
        forward: forward.to_array(),
        up: up.to_array(),
        projection: if orthographic {
            TransformProjection::Orthographic {
                vertical_size: ORTHO_SIZE,
            }
        } else {
            TransformProjection::Perspective {
                vertical_fov_degrees: FOV_DEGREES,
            }
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

/// Where `world` lands in the image, 0..1 across and down.
pub(super) fn project(pose: &TransformCameraPose, world: Vec3) -> (f32, f32) {
    let aspect = SIZE[0] as f32 / SIZE[1] as f32;
    let view = Mat4::look_to_rh(
        Vec3::from(pose.eye),
        Vec3::from(pose.forward),
        Vec3::from(pose.up),
    );
    let projection = match pose.projection {
        TransformProjection::Orthographic { vertical_size } => {
            let half = vertical_size * 0.5;
            Mat4::orthographic_rh(-half * aspect, half * aspect, -half, half, 0.1, 100.0)
        }
        _ => Mat4::perspective_rh(FOV_DEGREES.to_radians(), aspect, 0.1, 100.0),
    };
    let ndc = (projection * view).project_point3(world);
    (ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5)
}

pub(super) fn pixel(image: &[u8], (x, y): (f32, f32)) -> [i32; 3] {
    let column = ((x * SIZE[0] as f32) as usize).min(SIZE[0] as usize - 1);
    let row = ((y * SIZE[1] as f32) as usize).min(SIZE[1] as usize - 1);
    let index = (row * SIZE[0] as usize + column) * 4;
    std::array::from_fn(|channel| i32::from(image[index + channel]))
}

pub(super) fn sum(rgb: [i32; 3]) -> i32 {
    rgb.iter().sum()
}

/// With `ROT_MATERIAL_VIEW_PROBE_DUMP` set to a folder, keep an image as a PPM.
pub(super) fn dump(name: &str, image: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_MATERIAL_VIEW_PROBE_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    for pixel in image.as_chunks::<4>().0 {
        bytes.extend_from_slice(&pixel[..3]);
    }
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

const RIM: &str = "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base + vec3<f32>(0.0, 0.6, 1.0) * fresnel(world, 3.0); }";
const NO_RIM: &str =
    "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }";
/// Holes where world x is below 0, in the surface and in its shadow.
const HOLE: &str = "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * select(0.2, 0.9, world.x > 0.0); }";

#[test]
#[ignore = "offscreen Vulkan material view and mask readback"]
fn material_view_gpu_probe() {
    let textures = BTreeMap::new();
    let harness = Harness::new(SIZE, 1);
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

    // A dark sphere of radius 1, lit from behind the camera's shoulder.
    let sphere = |shader: Option<&str>| {
        frame(
            -0.6,
            &[mesh(
                "ball",
                [0.0; 3],
                [2.0; 3],
                r#"{"type":"primitive","shape":"sphere"}"#,
                "paint",
            )],
            &[("paint", material([0.08, 0.08, 0.08], "", shader))],
        )
    };
    let front = Vec3::NEG_Z;
    for orthographic in [false, true] {
        let pose = camera([0.0, 0.0, 5.0], front, Vec3::Y, orthographic);
        let kind = if orthographic {
            "orthographic"
        } else {
            "perspective"
        };
        let [plain, rim, no_rim] =
            [None, Some(RIM), Some(NO_RIM)].map(|shader| draw(&sphere(shader), pose));
        dump(&format!("sphere-plain-{kind}"), &plain);
        dump(&format!("sphere-rim-{kind}"), &rim);
        dump(&format!("sphere-no-rim-{kind}"), &no_rim);
        let centre = project(&pose, Vec3::new(0.0, 0.0, 1.0));
        // A point turned 70 degrees from the camera, toward screen right;
        // for perspective, from the eye.
        let edge = if orthographic {
            Vec3::new(70_f32.to_radians().sin(), 0.0, 70_f32.to_radians().cos())
        } else {
            // Rotate the direction to the eye by 70 degrees about Y.
            let to_eye = Vec3::new(0.0, 0.0, 5.0).normalize();
            Quat::from_rotation_y(70_f32.to_radians()) * to_eye
        };
        let edge = project(&pose, edge);
        let [p_centre, p_edge] = [centre, edge].map(|at| pixel(&plain, at));
        let [r_centre, r_edge] = [centre, edge].map(|at| pixel(&rim, at));
        let [n_centre, n_edge] = [centre, edge].map(|at| pixel(&no_rim, at));
        println!(
            "{kind}: plain centre {p_centre:?} edge {p_edge:?}; fresnel centre {r_centre:?} edge {r_edge:?}; without fresnel centre {n_centre:?} edge {n_edge:?}"
        );
        // With fresnel, the edge gains far more than the centre.
        let gain_centre = sum(r_centre) - sum(p_centre);
        let gain_edge = sum(r_edge) - sum(p_edge);
        assert!(
            gain_edge > gain_centre + 60 && gain_centre <= 6,
            "{kind}: centre +{gain_centre}, edge +{gain_edge}"
        );
        assert!(
            r_edge[2] > r_edge[0] + 30,
            "{kind}: the rim is blue {r_edge:?}"
        );
        // Without it, the shader changes neither.
        for (shaded, bare) in [(n_centre, p_centre), (n_edge, p_edge)] {
            assert!(
                (0..3).all(|c| (shaded[c] - bare[c]).abs() <= 2),
                "{kind}: {bare:?} -> {shaded:?}"
            );
        }
    }

    // A thin Mask panel facing the camera, a red wall behind it, both
    // standing on a floor; the panel's alpha is 0.2 at x < 0 and 0.9 at
    // x > 0, against a cutoff of 0.5.
    let mask = r#","alpha_mode":"mask","alpha_cutoff":0.5,"double_sided":true"#;
    let panel_scene = |shader: Option<&str>| {
        frame(
            -0.9,
            &[
                mesh(
                    "panel",
                    [0.0, 1.0, 0.0],
                    [2.0, 2.0, 0.05],
                    r#"{"type":"cube"}"#,
                    "panel",
                ),
                mesh(
                    "wall",
                    [0.0, 1.0, -1.5],
                    [4.0, 2.0, 0.1],
                    r#"{"type":"cube"}"#,
                    "red",
                ),
            ],
            &[
                ("panel", material([0.7, 0.7, 0.7], mask, shader)),
                ("red", material([0.9, 0.05, 0.05], "", None)),
            ],
        )
    };
    let pose = camera([0.0, 1.0, 5.0], front, Vec3::Y, false);
    let [solid, holed] = [None, Some(HOLE)].map(|shader| draw(&panel_scene(shader), pose));
    dump("panel-solid", &solid);
    dump("panel-hole", &holed);
    let left = project(&pose, Vec3::new(-0.5, 1.0, 0.03));
    let right = project(&pose, Vec3::new(0.5, 1.0, 0.03));
    let [s_left, s_right] = [left, right].map(|at| pixel(&solid, at));
    let [h_left, h_right] = [left, right].map(|at| pixel(&holed, at));
    println!(
        "panel: without alpha left {s_left:?} right {s_right:?}; with alpha left {h_left:?} right {h_right:?}"
    );
    assert!(
        h_left[0] > h_left[1] + 40 && h_left[0] > h_left[2] + 40,
        "the hole shows the red wall: {h_left:?}"
    );
    assert!(
        (s_left[0] - s_left[1]).abs() < 20,
        "without alpha the panel is grey: {s_left:?}"
    );
    assert!(
        (0..3).all(|c| (h_right[c] - s_right[c]).abs() <= 2),
        "above the cutoff it is unchanged: {s_right:?} -> {h_right:?}"
    );

    // A slab 2 above a floor, its shadow thrown toward -Z by a low Sun,
    // seen from straight above.
    let slab_scene = |slab: bool, shader: Option<&str>| {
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
                "panel",
            ));
        }
        frame(
            -0.7,
            &objects,
            &[
                ("panel", material([0.7, 0.7, 0.7], mask, shader)),
                ("floor", material([0.7, 0.7, 0.7], "", None)),
            ],
        )
    };
    let pose = camera([0.0, 9.0, -2.4], Vec3::NEG_Y, Vec3::NEG_Z, false);
    let [open, solid, holed] = [(false, None), (true, None), (true, Some(HOLE))]
        .map(|(slab, shader)| draw(&slab_scene(slab, shader), pose));
    dump("shadow-none", &open);
    dump("shadow-solid", &solid);
    dump("shadow-hole", &holed);
    // The shadow's centre is 2 / tan(0.7) behind the slab's.
    let behind = -2.0 / 0.7_f32.tan();
    let left = project(&pose, Vec3::new(-0.5, 0.0, behind));
    let right = project(&pose, Vec3::new(0.5, 0.0, behind));
    let [o_left, o_right] = [left, right].map(|at| pixel(&open, at));
    let [s_left, s_right] = [left, right].map(|at| pixel(&solid, at));
    let [h_left, h_right] = [left, right].map(|at| pixel(&holed, at));
    println!(
        "floor: no slab left {o_left:?} right {o_right:?}; solid slab left {s_left:?} right {s_right:?}; alpha slab left {h_left:?} right {h_right:?}"
    );
    assert!(
        sum(s_left) + 60 < sum(o_left) && sum(s_right) + 60 < sum(o_right),
        "the solid slab shades the floor"
    );
    assert!(
        (sum(h_left) - sum(o_left)).abs() <= 6,
        "the hole casts no shadow: {o_left:?} -> {h_left:?}"
    );
    assert!(
        (sum(h_right) - sum(s_right)).abs() <= 6,
        "above the cutoff it still shades: {s_right:?} -> {h_right:?}"
    );

    // A new installation retires both banks, but the compiler handles must
    // survive until final cleanup even after the results have been consumed.
    crate::install_with_sample_limit(&harness.render, Some(1));
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    assert!(resources.surface_banks.workers.owns_jobs());
    assert!(resources.shadow_masks.workers.owns_jobs());
}
