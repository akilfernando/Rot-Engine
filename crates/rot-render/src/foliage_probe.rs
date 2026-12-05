//! Offscreen checks of Foliage: a group without the new settings draws the
//! same pixels as before them, and a Draw Distance hides the far plant.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection,
};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};

const SIZE: [u32; 2] = [256, 192];

/// A sun and one foliage group of white cubes, half a metre wide and two
/// high, at `placements` (`[x, z]`). `extra` holds more Foliage fields and
/// `scene_extra` more scene fields.
fn frame(placements: &[[f32; 2]], extra: &str, scene_extra: &str, seconds: f32) -> SceneDrawFrame {
    let placements: Vec<String> = placements
        .iter()
        .map(|[x, z]| format!("[{x},0,{z},0,1]"))
        .collect();
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"foliage-probe","background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "objects":[
        {{"id":"sun","name":"sun","enabled":true,"parent":null,
          "transform":{{"translation":[0,0,0],"rotation":[-0.9,0.4,0],"scale":[1,1,1]}},
          "components":[{{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
          "intensity":2.0,"kind":{{"type":"directional"}}}}]}},
        {{"id":"grove","name":"grove","enabled":true,"parent":null,
          "transform":{{"translation":[0,0,0],"rotation":[0,0,0],"scale":[0.5,2,0.5]}},
          "components":[{{"id":"grove-foliage","enabled":true,"type":"foliage",
          "placements":[{}]{extra}}}]}}]{scene_extra}}}}}"#,
        placements.join(",")
    );
    let scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    let mut frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(seconds);
    frame
}

/// From one metre up, looking along -Z.
fn camera() -> TransformCameraPose {
    TransformCameraPose {
        eye: [0.0, 1.0, 0.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 50.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(200.0),
        }),
    }
}

/// The brightest pixel within a few pixels of `(x, y)` in `[0, 1]` image
/// coordinates, as the sum of its channels.
fn brightness(image: &[u8], x: f32, y: f32) -> i32 {
    let [width, height] = SIZE.map(|side| side as i32);
    let (cx, cy) = ((x * width as f32) as i32, (y * height as f32) as i32);
    let mut best = 0;
    for row in (cy - 2).max(0)..(cy + 3).min(height) {
        for column in (cx - 2).max(0)..(cx + 3).min(width) {
            let index = ((row * width + column) * 4) as usize;
            best = best.max((0..3).map(|c| i32::from(image[index + c])).sum());
        }
    }
    best
}

/// FNV-1a of the image, to compare runs before and after a change.
fn image_hash(image: &[u8]) -> u64 {
    image.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Where a plant's middle lands on screen, in `[0, 1]` image coordinates.
fn on_screen(x: f32, y: f32, z: f32) -> (f32, f32) {
    let view = Mat4::look_at_rh(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, -1.0), Vec3::Y);
    let projection = Mat4::perspective_rh(
        50f32.to_radians(),
        SIZE[0] as f32 / SIZE[1] as f32,
        0.1,
        200.0,
    );
    let clip = projection * view * glam::Vec4::new(x, y, z, 1.0);
    let ndc = clip.truncate() / clip.w;
    ((ndc.x + 1.0) * 0.5, (1.0 - ndc.y) * 0.5)
}

/// Five plants in a row: a group with no Draw Distance and no wind. The
/// printed hash is the same as before those settings existed.
#[test]
#[ignore = "offscreen Vulkan foliage readback"]
fn foliage_defaults_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = BTreeMap::new();
    let row = [
        [-1.5, -4.0],
        [-0.5, -6.0],
        [0.5, -9.0],
        [1.5, -14.0],
        [0.0, -30.0],
    ];
    let image = harness.draw_from(
        &frame(&row, "", "", 0.0),
        &textures,
        true,
        ShadingMode::Lit,
        camera(),
    );
    let lit = row
        .iter()
        .filter(|[x, z]| {
            let (u, v) = on_screen(*x, 0.6, *z);
            brightness(&image, u, v) > 60
        })
        .count();
    assert_eq!(lit, row.len(), "every plant draws");
    println!("foliage defaults: hash {:016x}", image_hash(&image));
}

/// A plant 6 m away is drawn and one 40 m away is not with a Draw Distance
/// of 20 m; without one both are.
#[test]
#[ignore = "offscreen Vulkan foliage readback"]
fn foliage_draw_distance_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = BTreeMap::new();
    let plants = [[-0.6, -6.0], [0.6, -40.0]];
    let draw = |extra: &str| {
        harness.draw_from(
            &frame(&plants, extra, "", 0.0),
            &textures,
            true,
            ShadingMode::Lit,
            camera(),
        )
    };
    let every = draw("");
    let limited = draw(r#","draw_distance":20"#);
    let (near, far) = (on_screen(-0.6, 0.6, -6.0), on_screen(0.6, 0.6, -40.0));
    let values = [
        brightness(&every, near.0, near.1),
        brightness(&every, far.0, far.1),
        brightness(&limited, near.0, near.1),
        brightness(&limited, far.0, far.1),
    ];
    println!("near, far without and with a Draw Distance: {values:?}");
    assert!(values[0] > 60 && values[1] > 60, "both draw: {values:?}");
    assert_eq!(values[2], values[0], "the near plant is unchanged");
    assert!(values[3] < 10, "the far plant is gone: {values:?}");
}
