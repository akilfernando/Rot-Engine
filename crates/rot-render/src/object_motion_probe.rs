//! Motion vectors for objects that move, through the Game entry point: a
//! bar moving past a still camera under motion blur at 1x and 4x MSAA and
//! under TAA, a camera that follows it, a spawn, a skinned mesh, and what
//! is allocated while both effects are off.
use super::{particle_probe::Harness, *};
use rot_scene::{
    component_scene::{CameraClip, TransformCameraPose, TransformProjection},
    post_effects::{MotionBlurQuality, MotionBlurSettings},
    AntiAliasing, DisplayProfile, Lighting, OpaqueMaterial, PostProcess, SceneDrawFrame,
};

const SIZE: [u32; 2] = [320, 180];
const TICK: f32 = 1.0 / 60.0;
/// Metres the bar moves right in one tick: about eight pixels at 5 m.
const STEP: f32 = 0.25;

fn blur(strength: f32) -> PostProcess {
    PostProcess {
        motion_blur: MotionBlurSettings {
            strength,
            quality: MotionBlurQuality::High,
        },
        ..Default::default()
    }
}

fn anti_aliasing(anti_aliasing: AntiAliasing) -> PostProcess {
    PostProcess {
        anti_aliasing,
        ..Default::default()
    }
}

/// Upright bars, by ID and x in metres, 5 m in front of a dark wall so
/// far away that the camera moving a step blurs it by under half a pixel.
fn scene(post: PostProcess, bars: &[(&str, f32)]) -> Scene {
    let mut scene = Scene::empty("object-motion");
    scene.lighting = Lighting::Authored {
        ambient: rot_scene::Ambient {
            color: [1.0; 3],
            intensity: 0.3,
        },
        lights: BTreeMap::new(),
    };
    scene.display = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    scene.post_process = Some(post);
    scene.materials.insert(
        "bar".into(),
        OpaqueMaterial {
            tint: [1.0; 3],
            emission_color: [1.0; 3],
            emission_intensity: 1.0,
            ..Default::default()
        },
    );
    scene.materials.insert(
        "wall".into(),
        OpaqueMaterial {
            tint: [0.05; 3],
            ..Default::default()
        },
    );
    for (id, x) in bars {
        let mut bar = Object::cube(*id, None);
        bar.transform.translation = [*x, 0.0, -5.0];
        bar.transform.scale = [0.6, 8.0, 0.6];
        bar.material = Some("bar".into());
        scene.objects.push(bar);
    }
    let mut wall = Object::cube("wall", None);
    wall.transform.translation = [0.0, 0.0, -90.0];
    wall.transform.scale = [400.0, 200.0, 1.0];
    wall.material = Some("wall".into());
    scene.objects.push(wall);
    scene
}

/// The game camera at `x` metres along X, looking down -Z.
fn pose(x: f32) -> TransformCameraPose {
    TransformCameraPose {
        eye: [x, 0.0, 0.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        projection: TransformProjection::Perspective {
            vertical_fov_degrees: 60.0,
        },
        aspect_ratio: None,
        clip: Some(CameraClip {
            near: 0.1,
            far: Some(100.0),
        }),
    }
}

#[derive(Clone)]
struct Shot {
    time: f32,
    /// The camera's x in metres.
    camera: f32,
    /// The host's switches: blur while Play runs unpaused, and TAA.
    motion_blur: bool,
    temporal_aa: bool,
    debugger: Option<frame_debugger::Request>,
}

fn game(time: f32) -> Shot {
    Shot {
        time,
        camera: 0.0,
        motion_blur: true,
        temporal_aa: true,
        debugger: None,
    }
}

/// Bones, skin ranges and meshes for a hand-made skinned draw.
type Skinned<'a> = (
    &'a [Mat4],
    &'a [(u32, u32)],
    &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
);

/// Draw the Game view until it paints and return its pixels. `custom`
/// draws a hand-made DrawScene in place of the frame's.
fn draw_with(
    harness: &Harness,
    scene: &Scene,
    shot: &Shot,
    custom: Option<Skinned<'_>>,
) -> Vec<u8> {
    let mut frame = SceneDrawFrame::new(scene.clone(), None);
    frame.set_shader_time(shot.time);
    let no_meshes = BTreeMap::new();
    let meshes = custom.map_or(&no_meshes, |(_, _, meshes)| meshes);
    for _ in 0..8 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(true, |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    lens_effects: true,
                    motion_blur: shot.motion_blur,
                    temporal_aa: shot.temporal_aa,
                    frame_debugger: shot.debugger.clone(),
                    ..Default::default()
                };
                let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                surface.set_transform_camera(Some(pose(shot.camera)));
                receipt = match custom {
                    None => render_viewport_draw_frame(
                        ui,
                        &frame,
                        &[],
                        meshes,
                        &BTreeMap::new(),
                        &mut navigation,
                        surface,
                    ),
                    Some((bones, ranges, _)) => {
                        let draw = DrawScene {
                            transform_camera: surface.transform_camera,
                            shader_time: shot.time,
                            skin_matrices: bones,
                            skin_ranges: ranges,
                            ..scene.into()
                        };
                        render_draw_scene(
                            ui,
                            draw,
                            &[],
                            meshes,
                            &BTreeMap::new(),
                            &mut navigation,
                            surface,
                        )
                    }
                }
                .receipt;
            });
        });
        if receipt.is_fresh_painted() {
            return pixels;
        }
    }
    panic!("the view never painted a fresh scene image");
}

fn draw(harness: &Harness, scene: &Scene, shot: Shot) -> Vec<u8> {
    draw_with(harness, scene, &shot, None)
}

/// Run `f` on the Game view's motion vectors.
fn velocity<T>(harness: &Harness, f: impl FnOnce(&mut post_velocity::View) -> T) -> T {
    let mut renderer = harness.render.renderer.write();
    let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
    let view = resources.views[ViewKey::Game.index()]
        .as_mut()
        .expect("the Game view drew");
    f(&mut view.velocity)
}

fn luma(pixels: &[u8], x: u32, y: u32) -> f32 {
    let at = ((y * SIZE[0] + x) * 4) as usize;
    0.2126 * f32::from(pixels[at])
        + 0.7152 * f32::from(pixels[at + 1])
        + 0.0722 * f32::from(pixels[at + 2])
}

fn row(pixels: &[u8]) -> Vec<f32> {
    (0..SIZE[0]).map(|x| luma(pixels, x, SIZE[1] / 2)).collect()
}

/// The pixels of the middle row more than 4 luma from both the wall's
/// level and the bar's in `sharp`: the bar's edge ramps.
fn ramp(pixels: &[u8], sharp: &[u8]) -> usize {
    let reference = row(sharp);
    let (low, high) = reference
        .iter()
        .fold((f32::MAX, 0.0_f32), |(low, high), &v| {
            (low.min(v), high.max(v))
        });
    let margin = 4.0;
    row(pixels)
        .into_iter()
        .filter(|&v| v > low + margin && v < high - margin)
        .count()
}

/// The middle row's columns `range`, as luma.
fn span(pixels: &[u8], range: std::ops::Range<u32>) -> Vec<f32> {
    let row = row(pixels);
    range.map(|x| row[x as usize]).collect()
}

/// The light above the wall's level in the four columns of the middle row
/// left of `edge`: the trailing side of a bar moving right.
fn trail(pixels: &[u8], edge: u32, wall: f32) -> f32 {
    row(pixels)[edge as usize - 4..edge as usize]
        .iter()
        .map(|&v| (v - wall).max(0.0))
        .sum()
}

/// The first lit column of the middle row.
fn left_edge(pixels: &[u8], wall: f32) -> u32 {
    row(pixels)
        .iter()
        .position(|&v| v > wall + 60.0)
        .expect("the bar is in view") as u32
}

/// Write the image as a PPM when `ROT_OBJECT_MOTION_DUMP` names a folder.
fn dump(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_OBJECT_MOTION_DUMP") else {
        return;
    };
    let mut bytes = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    bytes.extend(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]),
    );
    std::fs::write(
        std::path::Path::new(&folder).join(format!("{name}.ppm")),
        bytes,
    )
    .unwrap();
}

fn passes(request: frame_debugger::Request) -> Vec<frame_debugger::Pass> {
    let capture = request
        .take()
        .expect("the capture finished")
        .expect("the capture succeeded");
    capture.events.iter().map(|event| event.pass).collect()
}

#[test]
#[ignore = "offscreen Vulkan motion vectors through the Game view: motion blur, TAA, skinning"]
fn object_motion_gpu_probe() {
    let x = |tick: u32| -1.0 + STEP * tick as f32;
    let bar = |post: PostProcess, tick: u32| scene(post, &[("bar", x(tick))]);
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let name = |what: &str| format!("{samples}x-{what}");

        // Both effects off: sharp references, and nothing is allocated or
        // drawn for vectors.
        let off = blur(0.0);
        let sharp_a = draw(&harness, &bar(off.clone(), 0), game(1.0));
        let request = frame_debugger::Request::default();
        let sharp_b = draw(
            &harness,
            &bar(off.clone(), 1),
            Shot {
                debugger: Some(request.clone()),
                ..game(1.0 + TICK)
            },
        );
        assert!(!velocity(&harness, |v| v.allocated()), "{samples}x: off");
        let sample_count = view_metrics(&harness.render, ViewKey::Game)
            .unwrap()
            .lock()
            .unwrap()
            .sample_count;
        assert_eq!(sample_count, samples);
        let off_passes = passes(request);
        assert!(!off_passes.contains(&frame_debugger::Pass::Velocity));
        let spawned = |post: PostProcess, tick| scene(post, &[("bar", x(tick)), ("spawned", 1.5)]);
        let spawn_sharp = draw(&harness, &spawned(off.clone(), 2), game(1.0 + 2.0 * TICK));
        let follow_sharp = draw(
            &harness,
            &bar(off.clone(), 1),
            Shot {
                camera: x(1),
                ..game(1.0)
            },
        );
        dump(&name("sharp"), &sharp_b);

        // Blur on, the camera still: the first frame is sharp, and the
        // bar's next step blurs its edges.
        let on = blur(1.0);
        let first = draw(&harness, &bar(on.clone(), 0), game(1.0));
        assert!(first == sharp_a, "{samples}x: the first frame is sharp");
        let request = frame_debugger::Request::default();
        let blurred = draw(
            &harness,
            &bar(on.clone(), 1),
            Shot {
                debugger: Some(request.clone()),
                ..game(1.0 + TICK)
            },
        );
        dump(&name("blurred"), &blurred);
        let (sharp_ramp, blur_ramp) = (ramp(&sharp_b, &sharp_b), ramp(&blurred, &sharp_b));
        eprintln!("{samples}x edge ramp: sharp {sharp_ramp} px, moving {blur_ramp} px");
        assert!(
            blur_ramp >= sharp_ramp + 4,
            "{samples}x: the moving bar's edges should blur: {sharp_ramp} -> {blur_ramp}"
        );
        assert_eq!(velocity(&harness, |v| v.drawn()), 1, "only the bar moved");
        // The Velocity pass follows the scene and comes before the blur.
        let on_passes = passes(request);
        let at = |pass| on_passes.iter().position(|p| *p == pass);
        let vectors = at(frame_debugger::Pass::Velocity).expect("a Velocity pass");
        assert!(at(frame_debugger::Pass::Color).unwrap() < vectors);
        assert!(vectors < at(frame_debugger::Pass::MotionBlur).unwrap());
        let mut without = on_passes.clone();
        without.retain(|pass| *pass != frame_debugger::Pass::Velocity);
        let mut blurred_off = off_passes.clone();
        blurred_off.retain(|pass| *pass != frame_debugger::Pass::MotionBlur);
        let mut blurred_on = without;
        blurred_on.retain(|pass| *pass != frame_debugger::Pass::MotionBlur);
        assert_eq!(
            blurred_on, blurred_off,
            "{samples}x: only the vectors were added"
        );

        // The same tick again draws the same pixels.
        let redraw = draw(&harness, &bar(on.clone(), 1), game(1.0 + TICK));
        assert!(
            redraw == blurred,
            "{samples}x: a redraw of the tick changed"
        );

        // A bar spawned on the next tick has no previous place: sharp,
        // while the first bar keeps blurring.
        let spawn = draw(&harness, &spawned(on.clone(), 2), game(1.0 + 2.0 * TICK));
        dump(&name("spawn"), &spawn);
        // The spawned bar's columns, about 198 to 217, with a margin.
        let around = 176..240;
        assert_eq!(
            span(&spawn, around.clone()),
            span(&spawn_sharp, around),
            "{samples}x: the spawned bar is sharp"
        );
        assert!(ramp(&spawn, &spawn_sharp) >= ramp(&spawn_sharp, &spawn_sharp) + 4);

        // Paused, the host turns blur off: sharp, and the vectors go.
        let paused = draw(
            &harness,
            &bar(on.clone(), 1),
            Shot {
                motion_blur: false,
                temporal_aa: false,
                ..game(1.0 + 3.0 * TICK)
            },
        );
        assert!(paused == sharp_b, "{samples}x: a paused frame is sharp");
        assert!(!velocity(&harness, |v| v.allocated()));

        // A camera that follows the bar keeps it sharp; reprojected through
        // depth alone, it would smear.
        let follow = |harness: &Harness, start: f32| {
            draw(
                harness,
                &bar(on.clone(), 0),
                Shot {
                    camera: x(0),
                    ..game(start)
                },
            );
            draw(
                harness,
                &bar(on.clone(), 1),
                Shot {
                    camera: x(1),
                    ..game(start + TICK)
                },
            )
        };
        let followed = follow(&harness, 5.0);
        dump(&name("followed"), &followed);
        assert!(
            followed == follow_sharp,
            "{samples}x: the followed bar blurred"
        );
        velocity(&harness, |v| v.camera_only = true);
        let smeared = follow(&harness, 7.0);
        velocity(&harness, |v| v.camera_only = false);
        assert!(
            ramp(&smeared, &follow_sharp) >= ramp(&follow_sharp, &follow_sharp) + 4,
            "{samples}x: depth alone should smear the followed bar"
        );
    }

    // TAA: a bar moving for ten ticks leaves a trail when its history is
    // put back through depth alone; with vectors it leaves none.
    let harness = Harness::new(SIZE, 4);
    let reference = draw(
        &harness,
        &bar(anti_aliasing(AntiAliasing::Off), 10),
        game(10.0),
    );
    let wall = row(&reference)[2];
    let edge = left_edge(&reference, wall);
    let run = |start: f32| {
        let mut image = Vec::new();
        for tick in 0..=10 {
            let taa = bar(anti_aliasing(AntiAliasing::Taa), tick);
            image = draw(&harness, &taa, game(start + tick as f32 * TICK));
        }
        image
    };
    let moved = run(20.0);
    dump("taa-moved", &moved);
    assert!(velocity(&harness, |v| v.allocated()));
    velocity(&harness, |v| v.camera_only = true);
    let camera_only = run(30.0);
    velocity(&harness, |v| v.camera_only = false);
    dump("taa-camera-only", &camera_only);
    let (with, without) = (trail(&moved, edge, wall), trail(&camera_only, edge, wall));
    eprintln!(
        "TAA trail behind the bar, luma over the wall in 4 columns: {without:.1} through \
         depth, {with:.1} with vectors"
    );
    assert!(without > 40.0, "the camera-only history should trail");
    assert!(with < 0.25 * without, "the moving bar left a trail");
    // FXAA with blur 0 drops the vectors.
    draw(
        &harness,
        &bar(anti_aliasing(AntiAliasing::Fxaa), 10),
        game(40.0),
    );
    assert!(!velocity(&harness, |v| v.allocated()));

    skinned_mesh_moves_its_vectors();
}

/// A skinned quad whose bone moves under a still camera, the object's own
/// transform unchanged: its vectors come from the previous bones.
fn skinned_mesh_moves_its_vectors() {
    let harness = Harness::new(SIZE, 1);
    let mut quad = rot_assets::parse_obj(
        b"v -0.3 -2 0\nv 0.3 -2 0\nv 0.3 2 0\nv -0.3 2 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n",
    )
    .unwrap();
    quad.skin_joints = Some(vec![[1, 0, 0, 0]; quad.vertices.len()]);
    quad.skin_weights = Some(vec![[1.0, 0.0, 0.0, 0.0]; quad.vertices.len()]);
    let meshes = BTreeMap::from([("skinned-quad".to_owned(), Arc::new(quad))]);
    let skinned = |post: PostProcess| {
        let mut scene = scene(post, &[]);
        let mut hero = Object::cube("hero", None);
        hero.mesh = Some("skinned-quad".into());
        hero.material = Some("bar".into());
        scene.objects.insert(0, hero);
        scene
    };
    let bones = |tick: u32| {
        [
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::new(-1.0 + STEP * tick as f32, 0.0, -5.0)),
        ]
    };
    let ranges = [(0, 2)];
    let shot = |time| Shot {
        temporal_aa: false,
        ..game(time)
    };
    let pose = |scene: &Scene, tick: u32, time: f32| {
        draw_with(
            &harness,
            scene,
            &shot(time),
            Some((&bones(tick), &ranges, &meshes)),
        )
    };
    let (off, on) = (skinned(blur(0.0)), skinned(blur(1.0)));
    let sharp = pose(&off, 1, 1.0);
    pose(&on, 0, 2.0);
    let moved = pose(&on, 1, 2.0 + TICK);
    dump("skinned", &moved);
    assert_eq!(
        velocity(&harness, |v| v.drawn()),
        1,
        "the skinned quad drew vectors"
    );
    let (sharp_ramp, moved_ramp) = (ramp(&sharp, &sharp), ramp(&moved, &sharp));
    eprintln!("skinned edge ramp: sharp {sharp_ramp} px, moving {moved_ramp} px");
    assert!(moved_ramp >= sharp_ramp + 4);
}
