//! Sprites with a 2D rig: a bent arm lies where the CPU works it out to,
//! flipped, sorted, lit, from an atlas page, in both halves of a split
//! screen and at a lower Render Scale, and what they cost.
use super::probe::{draw_frame, metrics, pose, shot, Shot, FLAT, SIZE};
use super::tests::{global, level, light, node, sprite};
use super::*;
use crate::particle_probe::Harness;
use rot_assets::atlas::{pack, Member};
use rot_assets::rig2d::{Rig2d, RigBone, RigPicture, RigSettings};
use rot_assets::{AtlasMap, SpriteAtlas, Texture, TextureCompression};
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_scene::{
    CameraView, Component, ComponentScene, ObjectHierarchy, ObjectNode, OrthographicClip,
    TransformLens, TransformOrthographic,
};
use rot_scene::sprite::SpriteRenderer;
use rot_scene::sprite_rig;

type Textures = BTreeMap<String, Arc<Texture>>;

const WIDE: u32 = 80;
const HIGH: u32 = 20;

/// A strip whose colour says how far along it a pixel is, with see-through
/// corners at its right end.
fn strip(x: u32, y: u32) -> [u8; 4] {
    let alpha = if x >= WIDE - 4 && !(4..HIGH - 4).contains(&y) {
        0
    } else {
        255
    };
    let shade = (x * 3) as u8;
    [
        255 - shade,
        shade,
        if y < HIGH / 2 { 200 } else { 40 },
        alpha,
    ]
}

fn picture(id: &str, wide: u32, high: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> Textures {
    // An uncompressed 32-bit TGA with a top-left origin.
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    tga.extend((wide as u16).to_le_bytes());
    tga.extend((high as u16).to_le_bytes());
    tga.extend([32, 0x28]);
    for y in 0..high {
        for x in 0..wide {
            let [r, g, b, a] = of(x, y);
            tga.extend([b, g, r, a]);
        }
    }
    let texture = rot_assets::decode_texture_source(
        rot_assets::TextureSourceFormat::Tga,
        &tga,
        rot_assets::TextureRole::BaseColor,
    );
    [(id.to_owned(), Arc::new(texture.unwrap()))].into()
}

fn bone(name: &str, parent: Option<&str>, from: [f32; 2], to: [f32; 2]) -> RigBone {
    RigBone {
        name: name.into(),
        parent: parent.map(str::to_owned),
        from,
        to,
        order: 0,
    }
}

/// The strip's rig, made as the editor makes it, with an elbow midway.
fn arm() -> Rig2d {
    let rgba: Vec<u8> = (0..HIGH)
        .flat_map(|y| (0..WIDE).flat_map(move |x| strip(x, y)))
        .collect();
    let picture = RigPicture {
        size: [WIDE, HIGH],
        rgba: &rgba,
        rect: [0, 0, WIDE, HIGH],
    };
    let mut rig = Rig2d::from_picture(&picture, RigSettings::default()).unwrap();
    let (half, middle) = (WIDE as f32 / 2.0, HIGH as f32 / 2.0);
    rig.bones = vec![
        bone("upper", None, [2.0, middle], [half, middle]),
        bone("fore", Some("upper"), [half, middle], [76.0, middle]),
    ];
    rig.set_weights();
    rig.validate().unwrap();
    rig
}

const SPAN: [f32; 2] = [2.0, 0.5];

fn look(change: SpriteRenderer) -> SpriteRenderer {
    SpriteRenderer {
        texture: Some("strip".into()),
        size: SPAN,
        rig: Some("rig".into()),
        ..change
    }
}

/// A sprite object with its rig's bones as children, the second one turned
/// by `bend` radians.
fn bent(id: &str, at: [f32; 3], rig: &Rig2d, value: SpriteRenderer, bend: f32) -> Vec<ObjectNode> {
    let mut objects = vec![sprite(id, at, value.clone())];
    let mut skin = objects[0].components[0].clone();
    skin.id = format!("{id}-skin");
    skin.kind = Component::Skin {
        joints: (rig.bones.iter())
            .map(|bone| format!("{id}-{}", bone.name))
            .collect(),
        inverse_bind_matrices: sprite_rig::inverse_binds(&value, rig),
    };
    objects[0].components.push(skin);
    let rests = sprite_rig::rest_transforms(&value, rig);
    for (index, (bone, mut rest)) in rig.bones.iter().zip(rests).enumerate() {
        if index == 1 {
            rest.rotation[2] += bend;
        }
        let mut child = node(
            &format!("{id}-{}", bone.name),
            [0.0; 3],
            Component::AudioListener,
        );
        child.components.clear();
        child.transform = rest;
        child.parent = Some(match &bone.parent {
            Some(parent) => format!("{id}-{parent}"),
            None => id.into(),
        });
        objects.push(child);
    }
    objects
}

fn shown(rig: &Rig2d) -> Shot {
    Shot {
        meshes: [("rig".to_owned(), Arc::new(rig.to_mesh().unwrap()))].into(),
        ..shot()
    }
}

fn frame_of(scene: &ComponentScene) -> rot_scene::SceneDrawFrame {
    scene.validate().unwrap();
    rot_scene::ComponentDrawPlan::build_initial_frame(scene, 1, &Default::default()).unwrap()
}

fn draw(harness: &Harness, objects: Vec<ObjectNode>, textures: &Textures, shot: &Shot) -> Vec<u8> {
    draw_frame(harness, &frame_of(&level(objects)), textures, shot)
}

/// Where a point of the picture goes with the elbow turned by `bend`: the
/// straight strip's place, then a turn about the elbow for the share of it
/// that follows the forearm.
fn posed(rig: &Rig2d, point: usize, bend: f32) -> [f64; 2] {
    let [x, y] = rig.points[point];
    let at = [
        f64::from((x / WIDE as f32 - 0.5) * SPAN[0]),
        f64::from((0.5 - y / HIGH as f32) * SPAN[1]),
    ];
    let fore: f64 = (rig.weights[point].iter())
        .filter(|(bone, _)| *bone == 1)
        .map(|(_, share)| f64::from(*share))
        .sum();
    let (sin, cos) = f64::from(bend).sin_cos();
    // The elbow is at the sprite's centre.
    let turned = [at[0] * cos - at[1] * sin, at[0] * sin + at[1] * cos];
    [0, 1].map(|side| at[side] * (1.0 - fore) + turned[side] * fore)
}

fn holds(corners: [[f64; 2]; 3], p: [f64; 2]) -> bool {
    let [a, b, c] = corners;
    let side =
        |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let sides = [side(a, b), side(b, c), side(c, a)];
    sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
}

fn middle<const N: usize>(corners: [[f64; N]; 3]) -> [f64; N] {
    std::array::from_fn(|side| corners.iter().map(|corner| corner[side]).sum::<f64>() / 3.0)
}

/// Compare the picture in the middle of every triangle with the strip's own
/// colour there. Returns how many were compared.
fn compare(harness: &Harness, image: &[u8], rig: &Rig2d, bend: f32, mirrored: bool) -> usize {
    let places: Vec<[[f64; 2]; 3]> = (rig.triangles.iter())
        .map(|corners| corners.map(|corner| posed(rig, corner as usize, bend)))
        .collect();
    let mut compared = 0;
    for (index, corners) in rig.triangles.iter().enumerate() {
        let at = middle(places[index]);
        if places.iter().filter(|corners| holds(**corners, at)).count() != 1 {
            continue;
        }
        let [x, y] = middle(corners.map(|corner| rig.points[corner as usize].map(f64::from)));
        let [r, g, b, _] = strip(x as u32, y as u32);
        // Beside a see-through pixel or the seam the picture is a mix.
        let solid = [-1.5, 1.5].into_iter().all(|dx: f64| {
            let beside = |dy: f64| strip((x + dx).max(0.0) as u32, (y + dy).max(0.0) as u32)[3];
            [-1.5, 1.5].into_iter().all(|dy| beside(dy) == 255)
        });
        if !solid || (y - f64::from(HIGH) / 2.0).abs() < 1.5 {
            continue;
        }
        let x = if mirrored { -at[0] } else { at[0] };
        let found = harness.pixel(image, x as f32, at[1] as f32);
        for (found, expected) in found.into_iter().zip([r, g, b]) {
            assert!(
                (found - i32::from(expected)).abs() <= 12,
                "triangle {index} at {at:?}: {found} for {expected}"
            );
        }
        compared += 1;
    }
    compared
}

fn most_apart(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap()
}

/// The share of pixels that differ by more than `least` in a channel.
fn differing(a: &[u8], b: &[u8], least: u8) -> f64 {
    let count = (a.chunks(4).zip(b.chunks(4)))
        .filter(|(a, b)| most_apart(a, b) > least)
        .count();
    count as f64 * 4.0 / a.len() as f64
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_bent_arm_lies_where_the_cpu_puts_it_gpu_probe() {
    let textures = picture("strip", WIDE, HIGH, strip);
    let rig = arm();
    let shot = shown(&rig);
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for bend in [0.0, 1.2, -0.8] {
            let arm = |value| bent("arm", [0.0; 3], &rig, look(value), bend);
            let image = draw(&harness, arm(Default::default()), &textures, &shot);
            let compared = compare(&harness, &image, &rig, bend, false);
            eprintln!("GPU probe: {samples}x, bent by {bend}: {compared} places agree");
            assert!(compared > rig.triangles.len() / 2, "{compared}");
            if bend == 1.2 {
                // The forearm left where it was at rest.
                assert_eq!(harness.pixel(&image, 0.8, 0.0), [0; 3]);
            }
            // Flip X mirrors all of that about the object's origin.
            let flipped = SpriteRenderer {
                flip_x: true,
                ..Default::default()
            };
            let image = draw(&harness, arm(flipped), &textures, &shot);
            assert_eq!(compare(&harness, &image, &rig, bend, true), compared);
        }
        // At rest it is the picture an unrigged sprite shows.
        let plain = SpriteRenderer {
            rig: None,
            ..look(Default::default())
        };
        let flat = draw(
            &harness,
            vec![sprite("arm", [0.0; 3], plain)],
            &textures,
            &shot,
        );
        let rest = bent("arm", [0.0; 3], &rig, look(Default::default()), 0.0);
        let rigged = draw(&harness, rest, &textures, &shot);
        let off = differing(&flat, &rigged, 24);
        eprintln!("GPU probe: {samples}x, at rest {off:.5} of the pixels differ");
        assert!(off < 0.002, "{off}");
    }
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn rigged_sprites_sort_and_batch_with_the_others_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = picture("strip", WIDE, HIGH, strip);
    let rig = arm();
    let shot = shown(&rig);
    let panel = |order| {
        sprite(
            "panel",
            [0.0; 3],
            SpriteRenderer {
                color: [0.0, 0.0, 1.0, 1.0],
                size: [0.6, 0.6],
                sorting_order: order,
                ..SpriteRenderer::default()
            },
        )
    };
    let with = |order| {
        let mut objects = bent("arm", [0.0; 3], &rig, look(Default::default()), 0.0);
        objects.push(panel(order));
        let image = draw(&harness, objects, &textures, &shot);
        harness.pixel(&image, 0.2, 0.1)
    };
    assert_eq!(with(1), [0, 0, 255], "the panel is over the arm");
    assert!(with(-1)[2] < 220, "the arm is over the panel");
    // Eight arms with one rig and picture are one draw.
    let crowd: Vec<_> = (0..8)
        .flat_map(|index| {
            let at = [index as f32 * 0.1 - 0.4, 0.0, 0.0];
            bent(
                &format!("arm{index}"),
                at,
                &rig,
                look(Default::default()),
                0.1 * index as f32,
            )
        })
        .collect();
    draw(&harness, crowd, &textures, &shot);
    let calls = metrics(&harness).draw_calls;
    draw(&harness, vec![panel(0)], &textures, &shot);
    assert_eq!(calls, metrics(&harness).draw_calls);
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_rigged_sprite_takes_light_and_atlas_pages_gpu_probe() {
    let rig = arm();
    let mut textures = picture("strip", WIDE, HIGH, strip);
    textures.extend(picture("other", 33, 57, |x, y| {
        [x as u8 * 7, y as u8 * 4, 255, 255]
    }));
    let map = {
        let members: Vec<_> = (textures.iter())
            .map(|(id, texture)| Member {
                id,
                texture,
                compression: TextureCompression::Automatic,
            })
            .collect();
        let mut map = AtlasMap::default();
        for page in pack(&SpriteAtlas::default(), &members).unwrap() {
            map.insert(&Arc::new(page), &textures);
        }
        Arc::new(map)
    };
    let shot = shown(&rig);
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let arm = |lit, flip_y| {
            let value = SpriteRenderer {
                lit,
                flip_y,
                ..Default::default()
            };
            bent("arm", [0.0; 3], &rig, look(value), 0.9)
        };
        let unlit = draw(&harness, arm(false, false), &textures, &shot);
        // Under plain white light the bent picture has its own colours.
        let mut objects = arm(true, false);
        objects.push(light("sun", [0.0; 3], global([1.0; 3])));
        let white = draw(&harness, objects, &textures, &shot);
        assert!(most_apart(&unlit, &white) <= 2);
        // A light where the hand went lights the hand and not the shoulder.
        let mut objects = arm(true, false);
        let hand = [0.9_f32.cos() * 0.8, 0.9_f32.sin() * 0.8, 0.0];
        let lamp = Light2d {
            inner_radius: 0.1,
            outer_radius: 0.4,
            ..Light2d::default()
        };
        objects.push(light("lamp", hand, lamp));
        let lamp = draw(&harness, objects, &textures, &shot);
        assert!(harness.pixel(&lamp, hand[0], hand[1] + 0.02)[1] > 100);
        assert_eq!(harness.pixel(&lamp, -0.8, 0.1), [0; 3]);
        // From a page of a Sprite Atlas it is the same picture.
        for (lit, flip_y) in [(false, false), (false, true), (true, false)] {
            let mut objects = arm(lit, flip_y);
            objects.push(light("sun", [0.0; 3], global([1.0; 3])));
            let packed = Shot {
                atlases: Some(map.clone()),
                ..shot.clone()
            };
            let apart = draw(&harness, objects.clone(), &textures, &shot);
            let together = draw(&harness, objects, &textures, &packed);
            assert!(apart.iter().any(|channel| *channel > 100));
            let most = most_apart(&apart, &together);
            eprintln!("GPU probe: {samples}x, lit {lit}, flip y {flip_y}: page differs by {most}");
            assert!(most <= 2, "{most}");
        }
    }
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_rigged_sprite_draws_in_every_view_gpu_probe() {
    let textures = picture("strip", WIDE, HIGH, strip);
    let rig = arm();
    let camera = |id: &str, x: f32, primary| {
        let lens = TransformOrthographic::new(
            3.0,
            None,
            OrthographicClip {
                near: 0.1,
                far: 100.0,
            },
        );
        node(
            id,
            [if primary { 0.0 } else { 10.0 }, 0.0, 5.0],
            Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(lens)),
                priority: 0,
                output: Some(CameraOutput::Viewport {
                    rect: [x, 0.0, 0.5, 1.0],
                    primary,
                    order: 0,
                }),
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        )
    };
    let wide = Harness::new([2 * SIZE[0], SIZE[1]], 1);
    let mut objects = bent("one", [0.0; 3], &rig, look(Default::default()), 1.2);
    objects.extend(bent(
        "two",
        [10.0, 0.0, 0.0],
        &rig,
        look(Default::default()),
        -0.8,
    ));
    objects.extend([camera("left", 0.0, true), camera("right", 0.5, false)]);
    let split = Shot {
        camera: None,
        ..shown(&rig)
    };
    let image = draw(&wide, objects, &textures, &split);
    let half = |right: bool| -> Vec<u8> {
        let row = 4 * 2 * SIZE[0] as usize;
        (image.chunks(row))
            .flat_map(|row| {
                let (left, other) = row.split_at(row.len() / 2);
                if right { other } else { left }.to_vec()
            })
            .collect()
    };
    let harness = Harness::new(SIZE, 1);
    let least = rig.triangles.len() / 2;
    assert!(compare(&harness, &half(false), &rig, 1.2, false) > least);
    assert!(compare(&harness, &half(true), &rig, -0.8, false) > least);
    // At half the resolution it is in the same place.
    let small = Shot {
        render_scale: 0.5,
        camera: Some(pose(FLAT)),
        ..shown(&rig)
    };
    let arm = bent("arm", [0.0; 3], &rig, look(Default::default()), 1.2);
    let full = draw(&harness, arm.clone(), &textures, &shown(&rig));
    let half = draw(&harness, arm, &textures, &small);
    let off = differing(&full, &half, 90);
    assert!(off < 0.03, "{off}");
}

/// A sprite whose rig is not imported shows its whole picture.
#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn a_missing_rig_shows_the_plain_picture_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let textures = picture("strip", WIDE, HIGH, strip);
    let rig = arm();
    let arm = bent("arm", [0.0; 3], &rig, look(Default::default()), 1.0);
    let missing = draw(&harness, arm, &textures, &shot());
    let plain = SpriteRenderer {
        rig: None,
        ..look(Default::default())
    };
    let flat = draw(
        &harness,
        vec![sprite("arm", [0.0; 3], plain)],
        &textures,
        &shot(),
    );
    assert_eq!(most_apart(&missing, &flat), 0);
}

/// 100 characters of about 200 points and 15 bones, against 100 sprites.
#[test]
#[ignore = "benchmark: rigged sprites at 1920x1080 on a GPU"]
fn rig2d_cost_timing() {
    let harness = Harness::new([1920, 1080], 1);
    let info = harness.render.adapter.get_info();
    eprintln!(
        "{:?} {} ({}), 1920x1080, 1x, {} build; load {}",
        info.backend,
        info.name,
        info.driver_info,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        std::fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .trim()
    );
    let of = |x: u32, y: u32| [x as u8 * 2, y as u8 * 2, 128, 255];
    let textures = picture("strip", 128, 128, of);
    let rgba: Vec<u8> = (0..128)
        .flat_map(|y| (0..128).flat_map(move |x| of(x, y)))
        .collect();
    let mut rig = Rig2d::from_picture(
        &RigPicture {
            size: [128, 128],
            rgba: &rgba,
            rect: [0, 0, 128, 128],
        },
        RigSettings {
            detail: 4,
            alpha: 10,
        },
    )
    .unwrap();
    rig.bones = (0..15)
        .map(|index| {
            let x = 4.0 + index as f32 * 8.0;
            let parent = (index > 0).then(|| format!("b{}", index - 1));
            bone(
                &format!("b{index}"),
                parent.as_deref(),
                [x, 64.0],
                [x + 8.0, 64.0],
            )
        })
        .collect();
    let start = Instant::now();
    rig.set_weights();
    eprintln!(
        "{} points, {} triangles, {} bones; weights in {:.1} ms",
        rig.points.len(),
        rig.triangles.len(),
        rig.bones.len(),
        start.elapsed().as_secs_f64() * 1e3
    );
    let median = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
    };
    for (name, rigged) in [("plain sprites", false), ("rigged sprites", true)] {
        let objects = (0..100)
            .flat_map(|index| {
                let at = [
                    (index % 10) as f32 * 0.5 - 2.3,
                    (index / 10) as f32 * 0.28 - 1.3,
                    0.0,
                ];
                let value = SpriteRenderer {
                    size: [0.4, 0.4],
                    ..look(Default::default())
                };
                let id = format!("c{index:02}");
                if rigged {
                    bent(&id, at, &rig, value, 0.05)
                } else {
                    vec![sprite(&id, at, SpriteRenderer { rig: None, ..value })]
                }
            })
            .collect();
        let scene = level(objects);
        let hierarchy = ObjectHierarchy::build(&scene.objects).unwrap();
        let indices = (scene.objects.iter().enumerate())
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let local: Vec<_> = (scene.objects.iter())
            .map(|object| object.transform.clone())
            .collect();
        let plan =
            rot_scene::ComponentDrawPlan::new(&scene, &hierarchy, &indices, 1, &Default::default())
                .unwrap();
        let (mut world, mut rotations) = (Vec::new(), Vec::new());
        let (mut poses, mut whole, mut passes) = (Vec::new(), Vec::new(), Vec::new());
        for step in 0..50 {
            // What a tick does: every world matrix, then the draw frame.
            let start = Instant::now();
            scene
                .resolve_world_matrices_into(&hierarchy, &local, &mut world)
                .unwrap();
            scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);
            let frame = plan.build_frame(&scene, &world, &rotations).unwrap();
            let posed = start.elapsed().as_secs_f64() * 1e6;
            let receipt = profiler::Receipt::default();
            let shot = Shot {
                receipt: Some(receipt.clone()),
                ..shown(&rig)
            };
            let start = Instant::now();
            draw_frame(&harness, &frame, &textures, &shot);
            harness
                .render
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            if step >= 10 {
                poses.push(posed);
                whole.push(start.elapsed().as_secs_f64() * 1e6);
                passes.extend(receipt.sample().passes.span_us);
            }
        }
        eprintln!(
            "100 {name}: {} draw calls, world poses and skins {:.0} us, all GPU passes {:.0} us, \
             frame to idle {:.0} us",
            metrics(&harness).draw_calls,
            median(&mut poses),
            median(&mut passes),
            median(&mut whole)
        );
    }
}
