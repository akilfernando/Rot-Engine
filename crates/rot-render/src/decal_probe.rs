//! Offscreen check that a Decal projects its texture onto the opaque
//! surfaces inside its box: a floor and a raised step, not a wall parallel
//! to the projection, nothing outside the box, the right mip at the step's
//! edge, tint and Sorting Order, and from inside the box.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{
    CameraClip, ComponentScene, TransformCameraPose, TransformProjection,
};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};
use std::time::Duration;

const SIZE: [u32; 2] = [256, 192];
const FOV_DEGREES: f32 = 45.0;

/// Mips 0 to 2 are blue on their left half and green on their right; the
/// smaller mips are red. The probe's views need at most mip 2, so a pixel
/// that picks a far smaller mip, as a depth edge's wrong gradient would,
/// shows red.
fn pattern() -> Arc<rot_assets::Texture> {
    let mut mips = Vec::new();
    let mut side = 64_u32;
    loop {
        let bytes = (0..side * side)
            .flat_map(|index| {
                if side < 16 {
                    [255, 0, 0, 255]
                } else if index % side < side / 2 {
                    [0, 0, 255, 255]
                } else {
                    [0, 255, 0, 255]
                }
            })
            .collect();
        mips.push(rot_assets::TextureMip {
            width: side,
            height: side,
            bytes,
        });
        if side == 1 {
            break;
        }
        side /= 2;
    }
    let texture = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 64,
        height: 64,
        mips,
    };
    rot_assets::validate_texture(&texture).unwrap();
    Arc::new(texture)
}

fn white() -> Arc<rot_assets::Texture> {
    let texture = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 1,
        height: 1,
        mips: vec![rot_assets::TextureMip {
            width: 1,
            height: 1,
            bytes: vec![255; 4],
        }],
    };
    rot_assets::validate_texture(&texture).unwrap();
    Arc::new(texture)
}

fn object(id: &str, translation: [f32; 3], scale: [f32; 3], component: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"{id}","enabled":true,"parent":null,
        "transform":{{"translation":{translation:?},"rotation":[0,0,0],"scale":{scale:?}}},
        "components":[{component}]}}"#
    )
}

fn grey_box(id: &str, translation: [f32; 3], scale: [f32; 3]) -> String {
    object(
        id,
        translation,
        scale,
        &format!(
            r#"{{"id":"{id}-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{{"type":"cube"}},"tint":[0.6,0.6,0.6,1]}}"#
        ),
    )
}

/// A grey floor whose top is y = 0, a step whose top is y = 0.3 at
/// x 1..2, and a wall facing +X at x = -1.7, under a sky and a sun, with
/// `decals` (`(id, translation, extra JSON fields)`) added.
fn frame(decals: &[(&str, [f32; 3], &str)]) -> SceneDrawFrame {
    let mut objects = vec![
        object(
            "sun",
            [0.0; 3],
            [1.0; 3],
            r#"{"id":"sun-light","enabled":true,"type":"light","color":[1,1,1],
            "intensity":1.0,"kind":{"type":"directional"}}"#,
        ),
        grey_box("floor", [0.0, -0.05, 0.0], [10.0, 0.1, 10.0]),
        grey_box("step", [1.5, 0.15, 0.0], [1.0, 0.3, 5.0]),
        grey_box("wall", [-1.8, 0.5, 0.0], [0.2, 1.0, 2.0]),
    ];
    for (id, translation, fields) in decals {
        objects.push(object(
            id,
            *translation,
            [1.0; 3],
            &format!(r#"{{"id":"{id}-decal","enabled":true,"type":"decal",{fields}}}"#),
        ));
    }
    let file = format!(
        r#"{{"format":"rot-scene","format_version":23,"scene":{{
        "id":"decal-probe","objects":[{}],"background":[0,0,0],
        "display":{{"type":"surface_hdr","exposure_stops":0.0}},
        "sky":{{"zenith":[0.1,0.28,0.72],"horizon":[0.58,0.74,0.9],
        "ground":[0.2,0.18,0.15],"intensity":1.0}}}}}}"#,
        objects.join(",")
    );
    let scene = ComponentScene::read_json(file.as_bytes()).unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

fn camera(eye: [f32; 3], forward: Vec3, up: Vec3) -> TransformCameraPose {
    TransformCameraPose {
        eye,
        forward: forward.to_array(),
        up: up.to_array(),
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: FOV_DEGREES,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

/// Looking down at the decal from in front of it.
fn outside() -> TransformCameraPose {
    let forward = Vec3::new(0.0, -5.0, -6.0).normalize();
    camera(
        [0.0, 5.0, 6.0],
        forward,
        forward.cross(Vec3::Y).cross(forward).normalize(),
    )
}

/// Where `world` lands in the image, 0..1 across and down.
fn project(pose: &TransformCameraPose, world: Vec3) -> (f32, f32) {
    let aspect = SIZE[0] as f32 / SIZE[1] as f32;
    let view = Mat4::look_to_rh(
        Vec3::from(pose.eye),
        Vec3::from(pose.forward),
        Vec3::from(pose.up),
    );
    let projection = Mat4::perspective_rh(FOV_DEGREES.to_radians(), aspect, 0.1, 100.0);
    let ndc = (projection * view).project_point3(world);
    (ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5)
}

fn pixel(image: &[u8], (x, y): (f32, f32)) -> [i32; 3] {
    let column = ((x * SIZE[0] as f32) as usize).min(SIZE[0] as usize - 1);
    let row = ((y * SIZE[1] as f32) as usize).min(SIZE[1] as usize - 1);
    let index = (row * SIZE[0] as usize + column) * 4;
    std::array::from_fn(|channel| i32::from(image[index + channel]))
}

/// With `ROT_DECAL_PROBE_DUMP` set to a folder, keep an image as a PPM.
fn dump(name: &str, image: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_DECAL_PROBE_DUMP") else {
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

fn distance(a: [i32; 3], b: [i32; 3]) -> i32 {
    (0..3).map(|c| (a[c] - b[c]).abs()).sum()
}

#[test]
#[ignore = "offscreen Vulkan decal projection readback"]
fn decal_gpu_probe() {
    let textures = BTreeMap::from([
        ("pattern".to_owned(), pattern()),
        ("white".to_owned(), white()),
    ]);
    let pattern_decal = r#""texture":"pattern","size":[4,1,3]"#;
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        // A new material shader compiles on a worker; the first frame that
        // asks for it draws the plain material. Wait for it, then draw again.
        let draw = |frame: &SceneDrawFrame, pose: TransformCameraPose| {
            // Textures upload in the background; draw until they are in.
            for _ in 0..200 {
                harness.draw_from(frame, &textures, false, ShadingMode::Lit, pose);
                if !maintain_assets(&harness.render, &harness.context).unwrap() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            harness
                .render
                .renderer
                .write()
                .callback_resources
                .get_mut::<Resources>()
                .unwrap()
                .surface_banks
                .finish_pending();
            let image = harness.draw_from(frame, &textures, true, ShadingMode::Lit, pose);
            let passes = harness.metrics.lock().unwrap().scene_passes;
            (image, passes)
        };
        let view = outside();
        let (plain, plain_passes) = draw(&frame(&[]), view);
        let (decal, decal_passes) = draw(&frame(&[("mark", [0.0; 3], pattern_decal)]), view);
        dump(&format!("plain-{samples}x"), &plain);
        dump(&format!("decal-{samples}x"), &decal);
        assert_eq!(harness.metrics.lock().unwrap().sample_count, samples);
        assert_eq!(plain_passes, 1, "{samples}x: no decal keeps one pass");
        assert_eq!(
            decal_passes, 2,
            "{samples}x: a decal reads the opaque depth"
        );
        let at = |image: &[u8], world: Vec3| pixel(image, project(&view, world));

        // The floor at x < 0 shows the texture's blue half, the step's top
        // at x > 0 its green half.
        let floor = Vec3::new(-0.8, 0.0, 0.6);
        let (bare, painted) = (at(&plain, floor), at(&decal, floor));
        assert!(
            painted[2] > painted[0] + 40 && painted[2] > painted[1] + 40,
            "{samples}x floor: {bare:?} -> {painted:?}"
        );
        let step = Vec3::new(1.5, 0.3, 0.4);
        let (bare, painted) = (at(&plain, step), at(&decal, step));
        assert!(
            painted[1] > painted[0] + 40 && painted[1] > painted[2] + 40,
            "{samples}x step: {bare:?} -> {painted:?}"
        );
        // Outside the box the frame is unchanged, byte for byte.
        for world in [Vec3::new(-3.0, 0.0, 0.5), Vec3::new(0.5, 0.0, 2.2)] {
            assert_eq!(
                at(&plain, world),
                at(&decal, world),
                "{samples}x outside at {world}"
            );
        }
        let outline = |image: &[u8]| {
            let [width, height] = SIZE.map(|side| side as usize);
            (0..width * height)
                .filter(|&i| (0..3).any(|c| image[i * 4 + c] != plain[i * 4 + c]))
                .collect::<Vec<_>>()
        };
        let changed = outline(&decal);
        assert!(
            changed.len() > 2_000,
            "{samples}x: {} pixels",
            changed.len()
        );
        // No changed pixel picked a smaller mip, not even at the step's edges.
        let red: Vec<_> = changed
            .iter()
            .filter(|&&i| {
                let [r, g, b] = [0, 1, 2].map(|c| i32::from(decal[i * 4 + c]));
                r > g.max(b) + 8
            })
            .collect();
        assert!(
            red.is_empty(),
            "{samples}x: {} pixels show a wrong mip",
            red.len()
        );
        // The wall facing +X is parallel to the projection: it fades out.
        let wall = Vec3::new(-1.7, 0.25, 0.4);
        let (bare, painted) = (at(&plain, wall), at(&decal, wall));
        assert!(
            distance(bare, painted) <= 3,
            "{samples}x wall: {bare:?} -> {painted:?}"
        );

        // Tint, and Sorting Order where two decals overlap.
        let red_decal = r#""texture":"white","color":[1,0,0,1],"size":[2,1,2]"#;
        let green = |order: i32| {
            format!(r#""texture":"white","color":[0,1,0,1],"size":[2,1,2],"sorting_order":{order}"#)
        };
        let overlap = Vec3::new(-0.25, 0.0, 0.25);
        for (order, wins_green) in [(1, true), (-1, false)] {
            let green = green(order);
            let pair = frame(&[
                ("red", [0.0, 0.0, 0.0], red_decal),
                ("green", [-0.5, 0.0, 0.5], &green),
            ]);
            let (image, _) = draw(&pair, view);
            let [r, g, b] = at(&image, overlap);
            assert!(
                b + 20 < r.max(g) && ((g > r + 40) == wins_green) && ((r > g + 40) != wins_green),
                "{samples}x order {order}: {:?}",
                [r, g, b]
            );
            // Each tint alone where only it covers.
            let only_red = at(&image, Vec3::new(0.8, 0.0, -0.8));
            assert!(
                only_red[0] > only_red[1] + 40,
                "{samples}x red: {only_red:?}"
            );
        }

        // From inside a tall box, looking down, the floor still shows it.
        let inside = camera([0.0, 1.5, 0.6], Vec3::NEG_Y, Vec3::NEG_Z);
        let tall = r#""texture":"pattern","size":[4,4,3]"#;
        let (bare, _) = draw(&frame(&[]), inside);
        let (seen, _) = draw(&frame(&[("mark", [0.0; 3], tall)]), inside);
        let left = project(&inside, Vec3::new(-0.6, 0.0, 0.6));
        let (bare, seen) = (pixel(&bare, left), pixel(&seen, left));
        assert!(
            seen[2] > seen[0] + 40 && distance(bare, seen) > 60,
            "{samples}x inside: {bare:?} -> {seen:?}"
        );
    }
}
