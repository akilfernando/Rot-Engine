//! Offscreen check that a Water surface draws lit and blended under a sky,
//! that its waves move with the Play clock, and that calm water does not.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection,
};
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
    let mut frame = ComponentDrawPlan::build_initial_frame(&scene, 1).unwrap();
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
