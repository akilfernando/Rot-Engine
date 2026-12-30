//! Offscreen checks of Foliage: a group without the new settings draws the
//! same pixels as before them, and a Draw Distance hides the far plant.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection,
};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};

const SIZE: [u32; 2] = [256, 192];
/// Splits the scene fields from the objects in [`frame`]'s `scene_extra`.
const ADDED: &str = "objects:";

#[path = "foliage_zone_probe.rs"]
mod zones;

/// A sun and one foliage group of white cubes, half a metre wide and two
/// high, at `placements` (`[x, z]` in the group's space; its scale of 0.5
/// across halves them in the world). `extra` holds more Foliage fields and
/// `scene_extra` more scene fields, after [`ADDED`] more objects.
fn frame(placements: &[[f32; 2]], extra: &str, scene_extra: &str, seconds: f32) -> SceneDrawFrame {
    let (scene_extra, objects) = scene_extra.split_once(ADDED).unwrap_or((scene_extra, ""));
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
          "placements":[{}]{extra}}}]}}{objects}]{scene_extra}}}}}"#,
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

/// The mean column of the lit pixels in the image row at `y` (`[0, 1]`
/// image coordinates), in pixels.
fn lit_column(image: &[u8], y: f32) -> f32 {
    let [width, height] = SIZE.map(|side| side as usize);
    let row = ((y * height as f32) as usize).min(height - 1);
    let lit: Vec<usize> = (0..width)
        .filter(|column| {
            let index = (row * width + column) * 4;
            (0..3).map(|c| i32::from(image[index + c])).sum::<i32>() > 60
        })
        .collect();
    assert!(!lit.is_empty(), "the plant crosses row {row}");
    lit.iter().sum::<usize>() as f32 / lit.len() as f32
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

/// A plant 3 m away is drawn and one 20 m away (placed at 6 and 40 before
/// the group's scale) is not with a Draw Distance of 20 m; without one both
/// are.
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

/// One plant 6 m away in a wind blowing toward +X. With a Wind Response its
/// top moves between quarter turns of the sway and its foot barely moves;
/// without one, or in a calm scene, nothing moves.
#[test]
#[ignore = "offscreen Vulkan foliage readback"]
fn foliage_wind_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = BTreeMap::new();
    let wind = r#","wind":{"direction":0,"strength":0.5,"speed":0.25}"#;
    // Quarter turns of a sway at 0.25 sways a second.
    let times = [0.0, 1.0, 2.0, 3.0];
    // The cube runs from y = -1 to 1: rows 1.85 m and 0.05 m above its foot.
    let (_, top) = on_screen(0.0, 0.85, -6.0);
    let (_, base) = on_screen(0.0, -0.95, -6.0);
    let columns = |extra: &str, scene_extra: &str| {
        times.map(|seconds| {
            let image = harness.draw_from(
                &frame(&[[0.0, -12.0]], extra, scene_extra, seconds),
                &textures,
                true,
                ShadingMode::Lit,
                camera(),
            );
            (lit_column(&image, top), lit_column(&image, base))
        })
    };
    let spread = |values: [(f32, f32); 4], pick: fn((f32, f32)) -> f32| {
        let values = values.map(pick);
        values.iter().cloned().fold(f32::MIN, f32::max)
            - values.iter().cloned().fold(f32::MAX, f32::min)
    };
    let swaying = columns(r#","wind_response":1"#, wind);
    let still = columns("", wind);
    let calm = columns(r#","wind_response":1"#, "");
    println!("top and base columns, swaying: {swaying:?}");
    println!("without a Wind Response: {still:?}; calm: {calm:?}");
    assert!(
        spread(swaying, |pair| pair.0) > 4.0,
        "the top moves: {swaying:?}"
    );
    // The foot moves by its height over the top's: 0.05 / 1.85.
    assert!(
        spread(swaying, |pair| pair.1) <= (0.1 * spread(swaying, |pair| pair.0)).max(1.0),
        "the foot barely moves: {swaying:?}"
    );
    // The top leans downwind (+X, to the right) of where it stands still.
    assert!(swaying.iter().all(|pair| pair.0 >= still[0].0 - 0.5));
    assert_eq!(spread(still, |pair| pair.0), 0.0, "{still:?}");
    assert_eq!(spread(calm, |pair| pair.0), 0.0, "{calm:?}");
    assert_eq!(still, calm);
}
