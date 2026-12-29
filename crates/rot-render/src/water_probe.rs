//! Offscreen check that a Water surface draws lit and blended under a sky,
//! that its waves move with the Play clock and lift the surface, and that
//! calm water does not.
use super::particle_probe::{extent, Harness};
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection,
};
use rot_scene::water::WATER_SHADER;
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};

const SIZE: [u32; 2] = [256, 192];

/// A 6 by 6 water surface at the origin under a sky and a sun, with an
/// optional red cube just below its centre. `water` holds the surface's
/// extra JSON fields.
fn frame(water: Option<&str>, cube: bool, seconds: f32) -> SceneDrawFrame {
    let object = |id: &str, y: f32, component: &str| {
        format!(
            r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
            "transform":{{"translation":[0,{y},0],"rotation":[0,0,0],"scale":[1,1,1]}},
            "components":[{component}]}}"#
        )
    };
    let mut objects = vec![object(
        "sun",
        0.0,
        r#"{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{"type":"directional"}}"#,
    )];
    if let Some(water) = water {
        objects.push(object(
            "pond",
            0.0,
            &format!(r#"{{"id":"pond-water","enabled":true,"type":"water","size":[6,6],{water}}}"#),
        ));
    }
    if cube {
        objects.push(object(
            "cube",
            -0.6,
            r#"{"id":"cube-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{"type":"cube"},"tint":[1,0,0,1]}"#,
        ));
    }
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"water-probe","objects":[{}],"background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.1,0.28,0.72],"horizon":[0.58,0.74,0.9],
        "ground":[0.2,0.18,0.15],"intensity":1.0}}}}}}"#,
        objects.join(",")
    );
    let scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    let mut frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(seconds);
    frame
}

/// Looking down at the surface from above one edge.
fn camera() -> TransformCameraPose {
    let forward = Vec3::new(0.0, -4.0, -5.0).normalize();
    TransformCameraPose {
        eye: [0.0, 4.0, 5.0],
        forward: forward.to_array(),
        up: forward.cross(Vec3::Y).cross(forward).normalize().to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 45.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

fn pixel(image: &[u8], x: f32, y: f32) -> [i32; 3] {
    let column = (x * SIZE[0] as f32) as usize;
    let row = (y * SIZE[1] as f32) as usize;
    let index = (row * SIZE[0] as usize + column) * 4;
    std::array::from_fn(|channel| i32::from(image[index + channel]))
}

/// Pixels of the middle of the image that differ by more than 2 in a channel.
fn changed(a: &[u8], b: &[u8]) -> usize {
    let [width, height] = SIZE.map(|side| side as usize);
    let mut count = 0;
    for row in height / 4..height * 3 / 4 {
        for column in width / 4..width * 3 / 4 {
            let index = (row * width + column) * 4;
            if (0..3).any(|c| (i32::from(a[index + c]) - i32::from(b[index + c])).abs() > 2) {
                count += 1;
            }
        }
    }
    count
}

#[test]
#[ignore = "offscreen Vulkan water surface readback"]
fn water_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = BTreeMap::new();
    // A new material shader compiles on a worker; the first frame that
    // asks for it draws the plain material. Wait for it, then draw again.
    let draw = |frame: &SceneDrawFrame| {
        harness.draw_from(frame, &textures, false, ShadingMode::Lit, camera());
        harness
            .render
            .renderer
            .write()
            .callback_resources
            .get_mut::<Resources>()
            .unwrap()
            .surface_banks
            .finish_pending();
        harness.draw_from(frame, &textures, true, ShadingMode::Lit, camera())
    };
    let waves = r#""opacity":0.6,"wave_height":0.3"#;
    let empty = draw(&frame(None, false, 0.0));
    let cube_only = draw(&frame(None, true, 0.0));
    let water_only = draw(&frame(Some(waves), false, 0.0));
    let both = draw(&frame(Some(waves), true, 0.0));

    // The surface covers the middle of the view where there was only sky.
    let side = (0.7, 0.55);
    let (sky, water) = (
        pixel(&empty, side.0, side.1),
        pixel(&water_only, side.0, side.1),
    );
    assert!(
        (0..3).map(|c| (sky[c] - water[c]).abs()).sum::<i32>() > 30,
        "water draws over the sky: {sky:?} -> {water:?}"
    );
    // Blended: the red cube under its centre shows through, dimmed.
    let centre = (0.5, 0.62);
    let red = pixel(&cube_only, centre.0, centre.1)[0];
    let over = pixel(&both, centre.0, centre.1)[0];
    let alone = pixel(&water_only, centre.0, centre.1)[0];
    assert!(
        over > alone + 20 && over < red - 20,
        "the cube shows through the water: cube {red}, water {alone}, both {over}"
    );

    // The waves move with the Play clock.
    let later = draw(&frame(Some(waves), false, 1.3));
    let moved = changed(&water_only, &later);
    assert!(moved > 500, "waves move between two times: {moved} pixels");

    // Calm water does not change between those times.
    let calm = r#""opacity":0.6,"wave_height":0.0"#;
    let still = draw(&frame(Some(calm), false, 0.0));
    let still_later = draw(&frame(Some(calm), false, 1.3));
    assert_eq!(changed(&still, &still_later), 0, "calm water stays put");
    assert!(changed(&still, &water_only) > 500, "the waves were visible");
}

/// A 6 by 6 calm water surface at the origin over a red floor that rises
/// through it at x = -2 and slopes down to 2.5 below it at x = 3, under a
/// sky and a sun. `water` holds the surface's extra JSON fields.
fn sloped(water: Option<&str>) -> SceneDrawFrame {
    let slope = -(0.5_f32.atan());
    let mut objects = vec![
        r#"{"id":"sun","name":"sun","enabled":true,"parent":null,
        "transform":{"translation":[0,0,0],"rotation":[-1.2,0.3,0],"scale":[1,1,1]},
        "components":[{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{"type":"directional"}}]}"#
            .to_owned(),
        format!(
            r#"{{"id":"floor","name":"floor","enabled":true,"parent":null,
            "transform":{{"translation":[0,-1.056,0],"rotation":[0,0,{slope}],"scale":[14,0.1,8]}},
            "components":[{{"id":"floor-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{{"type":"cube"}},"tint":[1,0,0,1]}}]}}"#
        ),
    ];
    if let Some(water) = water {
        objects.push(format!(
            r#"{{"id":"pond","name":"pond","enabled":true,"parent":null,
            "transform":{{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]}},
            "components":[{{"id":"pond-water","enabled":true,"type":"water","size":[6,6],
            "color":[0.2,0.8,0.8],"deep_color":[0.0,0.05,0.4],"opacity":0.8,
            "wave_height":0.0,{water}}}]}}"#
        ));
    }
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"water-depth-probe","objects":[{}],"background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.1,0.28,0.72],"horizon":[0.58,0.74,0.9],
        "ground":[0.2,0.18,0.15],"intensity":1.0}}}}}}"#,
        objects.join(",")
    );
    let scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

/// Straight down from 8 above the surface, +X to the right.
fn overhead() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 8.0, 0.0],
        forward: [0.0, -1.0, 0.0],
        up: [0.0, 0.0, -1.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 45.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

/// The image column of the surface point at world `x`, `z` = 0.
fn column_of(x: f32) -> f32 {
    let half_width = 8.0 * 22.5_f32.to_radians().tan() * SIZE[0] as f32 / SIZE[1] as f32;
    0.5 + 0.5 * x / half_width
}

fn distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).sum()
}

#[test]
#[ignore = "offscreen Vulkan water depth colour and shoreline readback"]
fn water_depth_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let textures = BTreeMap::new();
        let draw = |frame: &SceneDrawFrame| {
            harness.draw_from(frame, &textures, false, ShadingMode::Lit, overhead());
            harness
                .render
                .renderer
                .write()
                .callback_resources
                .get_mut::<Resources>()
                .unwrap()
                .surface_banks
                .finish_pending();
            let image = harness.draw_from(frame, &textures, true, ShadingMode::Lit, overhead());
            let passes = harness.metrics.lock().unwrap().scene_passes;
            (image, passes)
        };
        let (floor, floor_passes) = draw(&sloped(None));
        let (water, water_passes) = draw(&sloped(Some(r#""clarity":2.0,"shore_fade":0.3"#)));
        let (hard, _) = draw(&sloped(Some(r#""clarity":2.0,"shore_fade":0.0"#)));
        let (deep, _) = draw(&sloped(Some(r#""clarity":0.05,"shore_fade":0.3"#)));
        let (clear, _) = draw(&sloped(Some(r#""clarity":100.0,"shore_fade":0.3"#)));
        // Both the single-sample and the multisampled depth binding ran.
        assert_eq!(harness.metrics.lock().unwrap().sample_count, samples);
        assert_eq!(
            floor_passes, 1,
            "{samples}x: a frame without water keeps one pass"
        );
        assert_eq!(water_passes, 2, "{samples}x: water reads the opaque depth");
        let at = |image: &[u8], x: f32| pixel(image, column_of(x), 0.5);

        // 0.075 above the floor the edge has barely faded in: mostly floor.
        let shore = -1.85;
        let (ground, faded, sharp) = (at(&floor, shore), at(&water, shore), at(&hard, shore));
        assert!(
            distance(faded, ground) * 3 < distance(sharp, ground) && faded[0] * 10 > ground[0] * 6,
            "{samples}x shore: floor {ground:?}, faded {faded:?}, hard {sharp:?}"
        );
        // 2.3 deep, past Clarity: the deep colour, as with Clarity 0.05.
        let far = 2.6;
        let (got, reference) = (at(&water, far), at(&deep, far));
        assert!(
            distance(got, reference) <= 6,
            "{samples}x deep: {got:?} against {reference:?}"
        );
        // 1 deep, half Clarity: between clear and deep water.
        let (mid, shallow, deepest) = (at(&water, 0.0), at(&clear, 0.0), at(&deep, 0.0));
        let span = distance(shallow, deepest);
        assert!(
            span > 40
                && distance(mid, shallow) > span / 5
                && distance(mid, deepest) > span / 5
                && distance(mid, shallow) < span
                && distance(mid, deepest) < span,
            "{samples}x mid: {mid:?} between {shallow:?} and {deepest:?}"
        );
    }
}

/// The water shader as it was before foam (`4f6a074f`), to check that
/// water without foam draws as it did.
const SHADER_BEFORE_FOAM: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, deep: vec3<f32>, waves: vec4<f32>, shore: vec2<f32>) -> vec3<f32> {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    let height = dot(waves.x * vec3<f32>(0.5, 0.3, 0.2), sin(phase));
    let trough = clamp(0.5 - 0.5 * height / max(waves.x, 0.0001), 0.0, 1.0);
    let depth = clamp(scene_depth(world) / max(shore.x, 0.05), 0.0, 1.0);
    return mix(base, deep, depth * mix(0.7, 1.0, trough));
}
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, shore: vec2<f32>) -> f32 {
    let edge = clamp(scene_depth(world) / max(shore.y, 0.0001), 0.0, 1.0);
    return base * edge * edge * (3.0 - 2.0 * edge);
}
fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, waves: vec4<f32>) -> vec3<f32> {
    let k = 6.2831855 / max(waves.y * vec3<f32>(1.0, 0.61, 0.37), vec3<f32>(0.001));
    let d0 = vec2<f32>(cos(waves.w), sin(waves.w));
    let d1 = vec2<f32>(cos(waves.w + 0.6), sin(waves.w + 0.6));
    let d2 = vec2<f32>(cos(waves.w - 0.9), sin(waves.w - 0.9));
    let along = vec3<f32>(dot(d0, world.xz), dot(d1, world.xz), dot(d2, world.xz));
    let phase = k * (along - waves.z * vec3<f32>(1.0, 0.78, 0.61) * time) + vec3<f32>(0.0, 1.3, 4.1);
    let slope = waves.x * vec3<f32>(0.5, 0.3, 0.2) * k * cos(phase);
    let rise = d0 * slope.x + d1 * slope.y + d2 * slope.z;
    return base - vec3<f32>(rise.x, 0.0, rise.y);
}
";

/// `frame` with its water drawn by `source`, or by its own shader when
/// `None`. Both go through the same frame rebuild.
fn with_shader(mut frame: SceneDrawFrame, source: Option<&str>) -> SceneDrawFrame {
    let material = frame
        .scene_mut()
        .materials
        .get_mut(&rot_scene::water::Water::material_id("pond-water"))
        .unwrap();
    if let Some(source) = source {
        material.surface_shader = Some(std::sync::Arc::from(source));
    }
    frame
}

#[test]
#[ignore = "offscreen Vulkan water foam readback"]
fn water_foam_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = BTreeMap::new();
    let draw = |frame: &SceneDrawFrame, camera: fn() -> TransformCameraPose| {
        harness.draw_from(frame, &textures, false, ShadingMode::Lit, camera());
        harness
            .render
            .renderer
            .write()
            .callback_resources
            .get_mut::<Resources>()
            .unwrap()
            .surface_banks
            .finish_pending();
        harness.draw_from(frame, &textures, true, ShadingMode::Lit, camera())
    };
    let at = |image: &[u8], x: f32| pixel(image, column_of(x), 0.5);

    // Without foam the water draws exactly as before foam, with waves
    // over open sky and with depth over the sloping floor. Both lift the
    // vertices by the waves, as the surface now does.
    let lifted = &WATER_SHADER[WATER_SHADER.find("fn vertex_offset").unwrap()..];
    let before_foam = format!("{SHADER_BEFORE_FOAM}{lifted}");
    for (scene, camera, label) in [
        (
            frame(Some(r#""opacity":0.6,"wave_height":0.3"#), true, 1.3),
            camera as fn() -> TransformCameraPose,
            "waves",
        ),
        (
            sloped(Some(r#""clarity":2.0,"shore_fade":0.3"#)),
            overhead,
            "shore",
        ),
    ] {
        let now = draw(&with_shader(scene.clone(), None), camera);
        let before = draw(&with_shader(scene, Some(&before_foam)), camera);
        let differ = now.iter().zip(&before).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{label}: {differ} bytes differ from before foam");
    }

    // Shore foam over the sloping floor.
    let base = r#""clarity":2.0,"shore_fade":0.3"#;
    let plain = draw(&sloped(Some(base)), overhead);
    let none = draw(&sloped(Some(&format!(r#"{base},"foam":0.0"#))), overhead);
    let foam = draw(&sloped(Some(&format!(r#"{base},"foam":0.3"#))), overhead);
    let full = draw(&sloped(Some(&format!(r#"{base},"foam":10.0"#))), overhead);
    let tinted = draw(
        &sloped(Some(&format!(
            r#"{base},"foam":0.3,"foam_color":[1.0,0.3,0.1]"#
        ))),
        overhead,
    );
    assert_eq!(plain, none, "Foam 0 changes nothing");
    // 0.075 deep: the foam colour, as where Foam reaches far past it.
    let shore = -1.85;
    let (water, foamy, white) = (at(&plain, shore), at(&foam, shore), at(&full, shore));
    assert!(
        distance(foamy, white) * 6 < distance(water, white) && foamy.iter().all(|c| *c > 150),
        "shore: water {water:?}, foam {foamy:?}, all foam {white:?}"
    );
    // Foam Color sets it.
    let tint = at(&tinted, shore);
    assert!(
        tint[0] > tint[1] + 60 && tint[1] > tint[2],
        "tinted foam {tint:?} against white {foamy:?}"
    );
    // 2.3 deep, far past Foam: unchanged.
    assert_eq!(
        at(&foam, 2.6),
        at(&plain, 2.6),
        "deep water has no shore foam"
    );

    // Whitecaps: on the tallest crest of the row through the middle, not
    // in its deepest trough.
    let water = rot_scene::water::Water {
        wave_height: 0.3,
        ..Default::default()
    };
    let (mut crest, mut trough) = ((0.0, f32::MIN), (0.0, f32::MAX));
    for step in 0..500 {
        let x = -2.5 + step as f32 * 0.01;
        let h = water.height_at(x, 0.0, 0.0);
        if h > crest.1 {
            crest = (x, h);
        }
        if h < trough.1 {
            trough = (x, h);
        }
    }
    let calm = draw(&frame(Some(r#""wave_height":0.3"#), false, 0.0), overhead);
    let capped = draw(
        &frame(Some(r#""wave_height":0.3,"whitecaps":0.5"#), false, 0.0),
        overhead,
    );
    let pale = |p: [i32; 3]| p.iter().sum::<i32>();
    let (top, bottom) = (at(&capped, crest.0), at(&capped, trough.0));
    assert_eq!(bottom, at(&calm, trough.0), "no whitecap in a trough");
    assert!(
        pale(top) > pale(bottom) + 60 && pale(top) > pale(at(&calm, crest.0)) + 60,
        "crest {crest:?}: {top:?} (calm {:?}), trough {trough:?}: {bottom:?}",
        at(&calm, crest.0)
    );
}

/// A 6 by 6 opaque water surface at the origin, `water` its extra JSON
/// fields, with a red post 0.4 wide and 3 tall standing through its centre,
/// at `seconds` of Play.
fn post(water: &str, seconds: f32) -> SceneDrawFrame {
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"water-post-probe","objects":[
        {{"id":"sun","name":"sun","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[-1.2,0.3,0],"scale":[1,1,1]}},
        "components":[{{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
        "intensity":1.0,"kind":{{"type":"directional"}}}}]}},
        {{"id":"post","name":"post","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[0,0,0],"scale":[0.4,3,0.4]}},
        "components":[{{"id":"post-mesh","enabled":true,"type":"mesh_renderer",
        "geometry":{{"type":"cube"}},"tint":[1,0,0,1]}}]}},
        {{"id":"pond","name":"pond","enabled":true,"parent":null,
        "transform":{{"translation":[0,0,0],"rotation":[0,0,0],"scale":[1,1,1]}},
        "components":[{{"id":"pond-water","enabled":true,"type":"water","size":[6,6],
        "color":[0.2,0.8,0.8],"deep_color":[0.1,0.6,0.7],"opacity":1.0,"shore_fade":0.0,
        {water}}}]}}],
        "background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.1,0.28,0.72],"horizon":[0.58,0.74,0.9],
        "ground":[0.2,0.18,0.15],"intensity":1.0}}}}}}"#
    );
    let scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    let mut frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(seconds);
    frame
}

/// Level with the post's middle, 4 in front of it, looking slightly down.
const POST_EYE: [f32; 3] = [0.0, 1.0, 4.0];

fn post_camera() -> TransformCameraPose {
    let forward = (Vec3::new(0.0, 0.2, 0.0) - Vec3::from(POST_EYE)).normalize();
    TransformCameraPose {
        eye: POST_EYE,
        forward: forward.to_array(),
        up: forward.cross(Vec3::Y).cross(forward).normalize().to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 45.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

/// The image row, from the top, where world point `at` is drawn.
fn row_of(at: Vec3) -> f32 {
    let camera = post_camera();
    let (forward, up) = (Vec3::from(camera.forward), Vec3::from(camera.up));
    let to = at - Vec3::from(POST_EYE);
    let tan = 22.5_f32.to_radians().tan();
    (0.5 - 0.5 * to.dot(up) / (to.dot(forward) * tan)) * SIZE[1] as f32
}

/// The first row, from the top, below the post's red in the middle
/// column: where the water hides it.
fn waterline(image: &[u8]) -> usize {
    let column = SIZE[0] as usize / 2;
    let red = |row: usize| {
        let index = (row * SIZE[0] as usize + column) * 4;
        let [r, g, b] = [0, 1, 2].map(|c| i32::from(image[index + c]));
        r > g + 60 && r > b + 60
    };
    let top = (0..SIZE[1] as usize)
        .find(|&row| red(row))
        .expect("the post shows");
    (top..SIZE[1] as usize)
        .find(|&row| !red(row))
        .expect("the water hides its foot")
}

#[test]
#[ignore = "offscreen Vulkan water waves moving the surface readback"]
fn water_waves_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = BTreeMap::new();
    let draw = |frame: &SceneDrawFrame, camera: fn() -> TransformCameraPose| {
        harness.draw_from(frame, &textures, false, ShadingMode::Lit, camera());
        harness
            .render
            .renderer
            .write()
            .callback_resources
            .get_mut::<Resources>()
            .unwrap()
            .surface_banks
            .finish_pending();
        harness.draw_from(frame, &textures, true, ShadingMode::Lit, camera())
    };
    // The times the waves are highest and lowest at the post.
    let water = rot_scene::water::Water {
        wave_height: 0.3,
        ..Default::default()
    };
    let (mut high, mut low) = ((0.0, f32::MIN), (0.0, f32::MAX));
    for step in 0..400 {
        let t = step as f32 * 0.02;
        let h = water.height_at(0.0, 0.0, t);
        if h > high.1 {
            high = (t, h);
        }
        if h < low.1 {
            low = (t, h);
        }
    }
    let waves = r#""wave_height":0.3"#;
    let mut lines = Vec::new();
    for (t, h) in [high, low] {
        let image = draw(&post(waves, t), post_camera);
        let line = waterline(&image);
        // The front face of the post, where the surface meets it.
        let expected = row_of(Vec3::new(0.0, h, 0.2));
        assert!(
            (line as f32 - expected).abs() <= 2.0,
            "at {t} s the waterline is row {line}, height_at {h} puts it at {expected}"
        );
        lines.push(line);
    }
    assert!(
        lines[1] >= lines[0] + 10,
        "the waterline drops from crest to trough: rows {lines:?}"
    );
    // Calm water stays at the rest level at both times.
    let calm = r#""wave_height":0.0"#;
    let still = [high.0, low.0].map(|t| waterline(&draw(&post(calm, t), post_camera)));
    assert_eq!(still[0], still[1], "calm water stays put");
    assert!((still[0] as f32 - row_of(Vec3::new(0.0, 0.0, 0.2))).abs() <= 2.0);

    // Wave Height 0 draws exactly as before the waves moved the surface:
    // the shader without its vertex function, on the same frames.
    let before = &WATER_SHADER[..WATER_SHADER.find("fn vertex_offset").unwrap()];
    for (scene, camera, label) in [
        (
            post(calm, 1.3),
            post_camera as fn() -> TransformCameraPose,
            "post",
        ),
        (
            frame(Some(r#""opacity":0.6,"wave_height":0.0"#), true, 1.3),
            camera,
            "cube",
        ),
        (
            sloped(Some(r#""clarity":2.0,"shore_fade":0.3,"foam":0.3"#)),
            overhead,
            "shore",
        ),
    ] {
        let now = draw(&with_shader(scene.clone(), None), camera);
        let then = draw(&with_shader(scene, Some(before)), camera);
        let differ = now.iter().zip(&then).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{label}: {differ} bytes differ from before");
    }
}

/// One frame's depth, sampled by a later pass of the same frame that keeps
/// the same texture attached read-only for its depth test. Runs at one and
/// at four samples; the second pass reads sample 0, as SSAO does.
#[test]
#[ignore = "offscreen Vulkan read-only depth attachment while sampled"]
fn scene_depth_read_only_gpu_probe() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .unwrap();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter))).unwrap();
    const SIDE: u32 = 64;
    for samples in [1, 4] {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let declaration = if samples > 1 {
            "texture_depth_multisampled_2d"
        } else {
            "texture_depth_2d"
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("read-only depth probe"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "@group(0) @binding(0) var scene_depth: {declaration};
                    struct Out {{ @builtin(position) position: vec4<f32>, @location(0) colour: vec4<f32> }};
                    @vertex fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) z: u32) -> Out {{
                        var corners = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
                        // Instance 0: depth 0.25 (opaque), 1: 0.1 (passes), 2: 0.5 (rejected).
                        var depths = array(0.25, 0.1, 0.5);
                        var colours = array(vec4(0.0), vec4(1.0, 0.0, 0.0, 1.0), vec4(0.0, 1.0, 0.0, 1.0));
                        return Out(vec4(corners[i], depths[z], 1.0), colours[z]);
                    }}
                    @fragment fn fs_opaque(input: Out) -> @location(0) vec4<f32> {{ return vec4(0.0, 0.0, 1.0, 1.0); }}
                    @fragment fn fs_read(input: Out) -> @location(0) vec4<f32> {{
                        let depth = textureLoad(scene_depth, vec2<i32>(input.position.xy), 0);
                        return vec4(depth * input.colour.r, input.colour.g, 0.0, 1.0);
                    }}"
                )
                .into(),
            ),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: samples > 1,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str, write: bool, layout: Option<&wgpu::PipelineLayout>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        let opaque = pipeline("fs_opaque", true, None);
        let read = pipeline("fs_read", false, Some(&pipeline_layout));
        let texture = |format, usage, count| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: extent([SIDE, SIDE]),
                    mip_level_count: 1,
                    sample_count: count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let depth = texture(
            DEPTH,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            samples,
        );
        let resolved = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent([SIDE, SIDE]),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let resolved_view = resolved.create_view(&Default::default());
        let colour = (samples > 1).then(|| {
            texture(
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                samples,
            )
        });
        let attachment = |load| wgpu::RenderPassColorAttachment {
            view: colour.as_ref().unwrap_or(&resolved_view),
            depth_slice: None,
            resolve_target: colour.as_ref().map(|_| &resolved_view),
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&depth),
            }],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("opaque"),
                color_attachments: &[Some(attachment(wgpu::LoadOp::Clear(wgpu::Color::BLACK)))],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&opaque);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("blended, depth read-only and sampled"),
                color_attachments: &[Some(attachment(wgpu::LoadOp::Load))],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&read);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 1..3);
        }
        let row = (SIDE * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * SIDE),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            resolved.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            extent([SIDE, SIDE]),
        );
        queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let error = pollster::block_on(scope.pop());
        assert!(error.is_none(), "{samples} samples: {error:?}");
        let data = buffer.slice(..).get_mapped_range().unwrap();
        let centre = ((SIDE / 2) * row + (SIDE / 2) * 4) as usize;
        let [r, g, b] = [0, 1, 2].map(|c| i32::from(data[centre + c]));
        // 0.25 of 255 is 64: the read saw the first pass's depth; green
        // stays 0: the read-only attachment still rejected the far draw.
        assert!(
            (r - 64).abs() <= 1 && g == 0 && b == 0,
            "{samples} samples: {r} {g} {b}"
        );
    }
}
