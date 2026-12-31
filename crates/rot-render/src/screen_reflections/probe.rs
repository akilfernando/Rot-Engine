//! Screen Reflections through the Game entry point, against rays followed
//! through the same room on the CPU.
//!
//! The rooms are made so that a pixel can be read: boxes of plain red and
//! blue on a floor of polished metal, no light, and a Reflection Probe that
//! is green all round. A floor pixel is then green where it keeps its baked
//! reflection, red or blue where it mirrors a box, and in between the two
//! shares add up to one: the mirrored light replaces the baked.
use super::reference::{mirrored_pixel, Lens, Room};
use crate::particle_probe::Harness;
use crate::*;
use glam::{Quat, Vec2, Vec3};
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[path = "kinds_probe.rs"]
mod kinds;

const SIZE: [u32; 2] = [320, 180];
const FOV: f32 = 60.0;
/// The light of the boxes and of the probe, a channel each.
const BOX: f32 = 0.6;
const BAKED: f32 = 0.4;

fn node(id: &str, at: [f32; 3], turn: [f32; 3], scale: [f32; 3], mut part: Value) -> Value {
    part["id"] = json!(format!("{id}-part"));
    part["enabled"] = json!(true);
    json!({"id":id, "name":id, "enabled":true, "parent":null,
        "transform":{"translation":at, "rotation":turn, "scale":scale}, "components":[part]})
}

fn cube(id: &str, [low, high]: [Vec3; 2], material: &str) -> Value {
    node(
        id,
        (0.5 * (low + high)).to_array(),
        [0.0; 3],
        (high - low).to_array(),
        json!({"type":"mesh_renderer", "geometry":{"type":"cube"}, "material":material,
            "tint":[1.0, 1.0, 1.0, 1.0]}),
    )
}

/// A room, the camera in it and its settings.
#[derive(Clone)]
struct Stage {
    /// Each with its material, `red` or `blue`.
    boxes: Vec<([Vec3; 2], &'static str)>,
    eye: Vec3,
    /// Pitch and yaw of the camera.
    turn: [f32; 2],
    /// The Vertical Size of an orthographic camera.
    flat: Option<f32>,
    reflections: Value,
    /// Over the floor's material.
    floor: Value,
    post: Value,
    extra: Vec<Value>,
}

/// A red cube in front of a blue wall.
fn stage() -> Stage {
    Stage {
        boxes: vec![
            (
                [Vec3::new(-0.5, 0.0, -4.5), Vec3::new(0.5, 1.0, -3.5)],
                "red",
            ),
            (
                [Vec3::new(-9.0, 0.0, -8.0), Vec3::new(1.5, 2.0, -7.5)],
                "blue",
            ),
        ],
        eye: Vec3::new(0.4, 1.5, 0.0),
        turn: [-0.3, 0.0],
        flat: None,
        reflections: json!({"enabled":true}),
        floor: json!({}),
        post: json!({}),
        extra: Vec::new(),
    }
}

impl Stage {
    fn with(&self, fields: Value) -> Self {
        let mut stage = self.clone();
        for (name, value) in fields.as_object().unwrap() {
            stage.reflections[name] = value.clone();
        }
        stage
    }

    fn room(&self) -> Room {
        Room(self.boxes.iter().map(|(corners, _)| *corners).collect())
    }

    fn lens(&self) -> Lens {
        let turn = Quat::from_rotation_y(self.turn[1]) * Quat::from_rotation_x(self.turn[0]);
        let aspect = SIZE[0] as f32 / SIZE[1] as f32;
        Lens {
            view: Mat4::from_rotation_translation(turn, self.eye).inverse(),
            projection: match self.flat {
                None => Mat4::perspective_rh(FOV.to_radians(), aspect, 0.1, 100.0),
                Some(size) => {
                    let half = 0.5 * size;
                    Mat4::orthographic_rh(-half * aspect, half * aspect, -half, half, 0.1, 100.0)
                }
            },
            size: SIZE,
        }
    }

    fn camera(&self, id: &str) -> Value {
        let clip = json!({"near":0.1, "far":100.0});
        let view = match self.flat {
            None => json!({"type":"transform_perspective", "vertical_fov_degrees":FOV,
                "clip":clip}),
            Some(size) => json!({"type":"transform_orthographic", "vertical_size":size,
                "clip":clip}),
        };
        node(
            id,
            self.eye.to_array(),
            [self.turn[0], self.turn[1], 0.0],
            [1.0; 3],
            json!({"type":"camera", "view":view}),
        )
    }

    fn scene(&self) -> ComponentScene {
        self.scene_of(vec![self.camera("camera")])
    }

    fn scene_of(&self, mut objects: Vec<Value>) -> ComponentScene {
        for (index, (corners, material)) in self.boxes.iter().enumerate() {
            objects.push(cube(&format!("box-{index}"), *corners, material));
        }
        objects.push(cube(
            "floor",
            [Vec3::new(-40.0, -0.2, -40.0), Vec3::new(40.0, 0.0, 40.0)],
            "floor",
        ));
        objects.push(node(
            "probe",
            [0.0; 3],
            [0.0; 3],
            [1.0; 3],
            json!({"type":"reflection_probe", "panorama":"green", "radius":90.0,
                "blend_distance":0.0}),
        ));
        objects.extend(self.extra.iter().cloned());
        let plain = |tint: [f32; 3]| {
            json!({"response":{"type":"unlit"}, "tint":tint, "filter":"linear",
                "address":"repeat"})
        };
        let mut glass = plain([0.2, 0.2, 0.2]);
        glass["alpha_mode"] = json!("blend");
        glass["opacity"] = json!(0.5);
        let mut floor = json!({"response":{"type":"dielectric", "roughness":0.08},
            "metallic":1.0, "tint":[1.0, 1.0, 1.0], "filter":"linear", "address":"repeat"});
        for (name, value) in self.floor.as_object().unwrap() {
            floor[name] = value.clone();
        }
        let mut post = json!({"ssao":{"enabled":false}, "bloom":{"enabled":false},
            "grading":{"tonemapper":"none"}, "anti_aliasing":"off"});
        if !self.reflections.is_null() {
            post["screen_reflections"] = self.reflections.clone();
        }
        for (name, value) in self.post.as_object().unwrap() {
            post[name] = value.clone();
        }
        let file = json!({"format":"rot-scene", "format_version":23, "scene":{
            "id":"screen-reflections-probe", "objects":objects, "background":[0.0, 0.0, 0.0],
            "ambient":{"color":[0.0, 0.0, 0.0], "intensity":0.0},
            "materials":{"red":plain([BOX, 0.0, 0.0]), "blue":plain([0.0, 0.0, BOX]),
                "glass":glass, "floor":floor},
            "display":{"type":"surface_hdr", "exposure_stops":0.0}, "post_process":post}});
        ComponentScene::read_json(file.to_string().as_bytes()).unwrap()
    }
}

#[derive(Clone, Default)]
struct Shot {
    /// Samples a pixel; 0 is one, as is 1.
    samples: u32,
    render_scale: Option<f64>,
    limit: Option<rot_scene::ReflectionLimit>,
    /// Temporal anti-aliasing, at this time.
    temporal: Option<f32>,
    receipt: Option<profiler::Receipt>,
    /// Lose the frame once it is encoded.
    dropped: bool,
}

fn smooth(samples: u32) -> Shot {
    Shot {
        samples,
        ..Shot::default()
    }
}

/// How many materials have their pipelines, for the scene and for mirrors.
fn ready(harness: &Harness) -> [usize; 2] {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>();
    resources.map_or([0; 2], |resources| {
        let mirrors = resources.screen_reflections.surfaces.ready();
        [resources.surface_banks.ready(), mirrors]
    })
}

/// Wait for the pipelines a frame asked for. True when some became ready
/// since `before`: a worker may finish between two views of one frame, and
/// the first of them was then drawn without.
fn waits(harness: &Harness, before: [usize; 2]) -> bool {
    {
        let mut renderer = harness.render.renderer.write();
        if let Some(resources) = renderer.callback_resources.get_mut::<Resources>() {
            resources.lod_fades.finish();
            resources.surface_banks.finish_pending();
            resources.screen_reflections.surfaces.finish_pending();
        }
    }
    ready(harness) != before
}

/// Draw the Game view until it paints with its shaders ready.
fn draw(harness: &Harness, scene: &ComponentScene, shot: &Shot) -> Vec<u8> {
    let mut scene = scene.clone();
    if shot.samples > 1 {
        scene.post_process.as_mut().unwrap().anti_aliasing = rot_scene::AntiAliasing::Msaa4x;
    }
    if shot.temporal.is_some() {
        scene.post_process.as_mut().unwrap().anti_aliasing = rot_scene::AntiAliasing::Taa;
    }
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(shot.temporal.unwrap_or_default());
    let textures: BTreeMap<String, Arc<rot_assets::Texture>> = [
        ("green", reflection_probe_tests::panorama([0.0, BAKED, 0.0])),
        ("bumps-5", kinds::bumps(5.0)),
        ("bumps-10", kinds::bumps(10.0)),
    ]
    .map(|(name, texture)| (name.to_owned(), texture))
    .into();
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let before = ready(harness);
        let mut receipt = FrameReceipt::default();
        harness.drop_next.set(shot.dropped);
        let pixels = harness.composite(shot.receipt.is_none(), |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    temporal_aa: shot.temporal.is_some(),
                    profiler: shot.receipt.clone(),
                    ..Default::default()
                };
                navigation.quality.screen_reflections = shot.limit;
                if let Some(scale) = shot.render_scale {
                    navigation.quality.render_scale =
                        rot_scene::quality::RenderScale::new(scale).unwrap();
                }
                let surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                receipt = render_game_draw_frame(
                    ui,
                    &frame,
                    &[],
                    &BTreeMap::new(),
                    &textures,
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        let waited = waits(harness, before);
        if shot.dropped {
            return Vec::new();
        }
        if receipt.is_fresh_painted() && !waited {
            return pixels;
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

/// The size of the Game view's pictures and of a ray, while it has them.
fn made(harness: &Harness) -> Option<([u32; 2], u32)> {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    resources.views[ViewKey::Game.index()]
        .as_ref()
        .and_then(|view| view.reflections.allocated())
}

/// A pixel as light, 0 to 1 a channel.
fn light(pixels: &[u8], x: u32, y: u32) -> [f32; 3] {
    let index = 4 * (y * SIZE[0] + x) as usize;
    [0, 1, 2].map(|channel| {
        let value = f32::from(pixels[index + channel]) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// What a pixel must show.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    /// Something else than the floor.
    Other,
    /// Floor that mirrors a box the picture shows, in full.
    Mirror(usize),
    /// Floor whose ray meets no box.
    Baked,
    /// Floor whose ray ends where the picture fades it or cannot know.
    Between,
}

fn shows(stage: &Stage, room: &Room, lens: &Lens, x: f32, y: f32) -> Shows {
    let (from, along) = lens.ray(Vec2::new(x, y) + 0.5);
    let Some((far, None)) = room.meets(from, along).filter(|(far, _)| *far < 60.0) else {
        return Shows::Other;
    };
    let point = from + along * far;
    let ray = along * Vec3::new(1.0, -1.0, 1.0);
    let Some((travel, Some(which))) = room.meets(point + Vec3::Y * 1e-3, ray) else {
        return Shows::Baked;
    };
    let place = point + ray * travel;
    let at = lens.pixel(place);
    let uv = at / Vec2::new(SIZE[0] as f32, SIZE[1] as f32);
    let (start, toward) = lens.ray(at);
    let clear = room
        .meets(start, toward)
        .is_some_and(|(far, _)| far > (place - start).dot(toward) - 0.02);
    let distance = stage.reflections["distance"].as_f64().unwrap_or(20.0) as f32;
    let whole =
        uv.min(1.0 - uv).min_element() > 0.09 && travel < 0.68 * distance && ray.dot(-along) < 0.48;
    if clear && whole {
        Shows::Mirror(which)
    } else {
        Shows::Between
    }
}

/// How a picture agrees with the rays: pixels right and all, of those that
/// must mirror and those that must not; and the most the two shares of a
/// floor pixel are off from one.
#[derive(Debug, Default)]
struct Score {
    mirror: [usize; 2],
    baked: [usize; 2],
    off: f32,
}

impl Score {
    fn assert(&self, name: &str, share: f32) {
        eprintln!("GPU probe: {name}: {self:?}");
        for (what, [right, all]) in [("mirror", self.mirror), ("baked", self.baked)] {
            assert!(all > 60, "{name}: only {all} pixels to compare ({what})");
            assert!(
                right as f32 >= share * all as f32,
                "{name}: {right} of {all} right ({what})"
            );
        }
        assert!(self.off < 0.06, "{name}: shares off by {}", self.off);
    }
}

/// `plain` is the same picture without Screen Reflections.
fn score(stage: &Stage, picture: &[u8], plain: &[u8]) -> Score {
    let (room, lens) = (stage.room(), stage.lens());
    let mut score = Score::default();
    for (x, y) in (4..SIZE[1] - 4)
        .step_by(2)
        .flat_map(|y| (4..SIZE[0] - 4).step_by(2).map(move |x| (x, y)))
    {
        let here = |dx: f32, dy: f32| shows(stage, &room, &lens, x as f32 + dx, y as f32 + dy);
        let what = here(0.0, 0.0);
        let around = [(-3.0, 0.0), (3.0, 0.0), (0.0, -3.0), (0.0, 3.0)];
        if what == Shows::Other || !around.iter().all(|(dx, dy)| here(*dx, *dy) == what) {
            continue;
        }
        let [red, green, blue] = light(picture, x, y);
        // How much of a reflection the floor shows, from its baked one.
        let whole = light(plain, x, y)[1] / BAKED;
        let [red, green, blue] = [red / BOX, green / BAKED, blue / BOX].map(|c| c / whole);
        score.off = score.off.max((red + green + blue - 1.0).abs());
        match what {
            Shows::Mirror(which) => {
                let seen = if stage.boxes[which].1 == "red" {
                    red
                } else {
                    blue
                };
                score.mirror[0] += usize::from(seen > 0.9);
                score.mirror[1] += 1;
            }
            Shows::Baked => {
                score.baked[0] += usize::from(green > 0.95);
                score.baked[1] += 1;
            }
            _ => {}
        }
    }
    score
}

fn off(stage: &Stage) -> Stage {
    Stage {
        reflections: Value::Null,
        ..stage.clone()
    }
}

/// The floor shows each box where a ray through the room says, at every
/// quality, with and without samples, for both kinds of camera.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_floor_mirrors_where_the_rays_lead_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let mut moved = stage();
        moved.boxes[0].0 = moved.boxes[0].0.map(|at| at + Vec3::new(1.2, 0.3, 0.8));
        let mut turned = stage();
        turned.eye = Vec3::new(-2.0, 1.2, 0.5);
        turned.turn = [-0.25, -0.35];
        let mut flat = stage();
        flat.flat = Some(6.0);
        flat.turn = [-0.45, 0.2];
        flat.eye = Vec3::new(1.0, 3.0, 1.0);
        for (name, stage) in [
            ("cube", stage()),
            ("moved cube", moved),
            ("turned camera", turned),
            ("orthographic", flat),
        ] {
            let plain = draw(&harness, &off(&stage).scene(), &smooth(samples));
            for quality in ["low", "medium", "high"] {
                let stage = stage.with(json!({"quality":quality}));
                let picture = draw(&harness, &stage.scene(), &smooth(samples));
                let name = format!("{samples}x {name}, {quality}");
                save(&name, &picture);
                score(&stage, &picture, &plain).assert(&name, 0.96);
                // Only the floor changes.
                let (room, lens) = (stage.room(), stage.lens());
                let mut glows = 0;
                for (x, y) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))) {
                    let other = |dx: f32, dy: f32| {
                        shows(&stage, &room, &lens, x as f32 + dx, y as f32 + dy) == Shows::Other
                    };
                    // Each pixel holds shares of the boxes, of the floor's
                    // reflection and of nothing: more is light from nowhere.
                    let [red, green, blue] = light(&picture, x, y);
                    glows += usize::from(red / BOX + green / BAKED + blue / BOX > 1.06);
                    // With samples a pixel beside a box is part floor.
                    let edges = [(0.0, 0.0), (-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)];
                    let edges = &edges[..if samples > 1 { 5 } else { 1 }];
                    if edges.iter().all(|(dx, dy)| other(*dx, *dy)) {
                        assert_eq!(
                            light(&picture, x, y),
                            light(&plain, x, y),
                            "{name}: a box changed at {x}, {y}"
                        );
                    }
                }
                // Where a box stands on the floor the two have one depth. A
                // pixel in a few hundred there is within its last bits and
                // cannot be told; a margin of half a pixel lit whole rows.
                eprintln!("GPU probe: {name}: {glows} pixels too bright");
                assert!(glows <= 1, "{name}: {glows} pixels hold light from nowhere");
            }
        }
        // The cube's corner, by the plane mirror alone.
        let stage = stage().with(json!({"quality":"high"}));
        let picture = draw(&harness, &stage.scene(), &smooth(samples));
        let lens = stage.lens();
        let corner = Vec3::new(-0.5, 1.0, -3.5);
        let at = mirrored_pixel(&lens, Vec3::ZERO, Vec3::Y, corner);
        let (x, y) = (at.x as u32, at.y as u32);
        let [inside, outside] =
            [(x + 4, y - 4), (x - 4, y - 4)].map(|(x, y)| light(&picture, x, y));
        eprintln!("GPU probe: {samples}x corner at {at}: {inside:?} in it, {outside:?} beside it");
        assert!(inside[0] > 0.4 && outside[0] < 0.05);
    }
}

/// Every way of mirroring nothing: no pass, no memory, and the picture of a
/// scene that never heard of it.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn nothing_is_made_or_drawn_while_off_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let look = |scene: &ComponentScene, limit| {
            let receipt = profiler::Receipt::default();
            let shot = |receipt| Shot {
                samples,
                limit,
                receipt,
                ..Shot::default()
            };
            draw(&harness, scene, &shot(Some(receipt.clone())));
            (harness.render.device)
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            let passes = receipt.sample().passes;
            let ran = passes.get(profiler::GpuPass::Reflections).is_some();
            (draw(&harness, scene, &shot(None)), ran)
        };
        // Glass, so that the scene is split into its two halves for it.
        let mut stage = stage();
        stage.extra = vec![cube(
            "pane",
            [Vec3::new(-2.0, 0.5, -3.0), Vec3::new(-1.5, 1.0, -2.5)],
            "glass",
        )];
        let (plain, ran) = look(&off(&stage).scene(), None);
        assert!(!ran && made(&harness).is_none());
        let (lit, ran) = look(&stage.scene(), None);
        assert!(ran && lit != plain);
        assert_eq!(made(&harness), Some((SIZE, 2)));
        for (name, stage, limit) in [
            (
                "off",
                stage.with(json!({"enabled":false, "distance":9.0})),
                None,
            ),
            ("no intensity", stage.with(json!({"intensity":0.0})), None),
            (
                "a level that draws none",
                stage.clone(),
                Some(rot_scene::ReflectionLimit::Off),
            ),
        ] {
            let (picture, ran) = look(&stage.scene(), limit);
            assert!(!ran && made(&harness).is_none(), "{name}");
            assert!(picture == plain, "{name}");
        }
        // A floor too rough to mirror, or lit by nothing.
        for (name, floor) in [
            (
                "rough",
                json!({"response":{"type":"dielectric", "roughness":0.5}}),
            ),
            ("unlit", json!({"response":{"type":"unlit"}})),
            ("see-through", json!({"alpha_mode":"blend", "opacity":0.5})),
        ] {
            let stage = Stage {
                floor,
                ..stage.clone()
            };
            let (plain, _) = look(&off(&stage).scene(), None);
            let (picture, ran) = look(&stage.scene(), None);
            assert!(!ran && made(&harness).is_none(), "{name}");
            assert!(picture == plain, "{name}");
        }
        // Legacy SDR has no HDR picture to mirror.
        let sdr = |stage: &Stage| {
            let mut scene = stage.scene();
            scene.display = rot_scene::DisplayProfile::LegacySdr;
            look(&scene, None).0
        };
        assert!(sdr(&stage) == sdr(&off(&stage)) && made(&harness).is_none());
        // A level lowers the quality and never raises it.
        for (quality, limit, scale) in [
            ("high", None, 1),
            ("high", Some(rot_scene::ReflectionLimit::Medium), 2),
            ("low", Some(rot_scene::ReflectionLimit::High), 2),
        ] {
            look(&stage.with(json!({"quality":quality})).scene(), limit);
            assert_eq!(made(&harness), Some((SIZE, scale)), "{quality}");
        }
    }
}

/// Rays that leave the picture, pass behind a thin rail or end past the
/// Mirror Distance give way to the probe, in proportion.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_miss_keeps_the_probe_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        // A wall higher than the picture: its mirror fades out on the way up.
        let mut tall = stage();
        tall.boxes = vec![
            (
                [Vec3::new(-9.0, 0.0, -6.0), Vec3::new(9.0, 9.0, -5.5)],
                "red",
            ),
            (
                [Vec3::new(20.0, 0.0, -6.0), Vec3::new(21.0, 1.0, -5.5)],
                "blue",
            ),
        ];
        tall.turn[0] = -0.45;
        let plain = draw(&harness, &off(&tall).scene(), &smooth(samples));
        let picture = draw(&harness, &tall.scene(), &smooth(samples));
        save(&format!("{samples}x edge"), &picture);
        let (room, lens) = (tall.room(), tall.lens());
        let floor: Vec<u32> = (0..SIZE[1])
            .filter(|y| shows(&tall, &room, &lens, 160.0, *y as f32) != Shows::Other)
            .collect();
        let column: Vec<[f32; 3]> = (floor.iter())
            .map(|&y| {
                let whole = light(&plain, 160, y)[1] / BAKED;
                let [red, green, blue] = light(&picture, 160, y);
                [red / BOX, green / BAKED, blue / BOX].map(|c| c / whole)
            })
            .collect();
        // How sure the shader is of a ray, by where the wall it meets shows.
        let sure = |y: u32| {
            let (from, along) = lens.ray(Vec2::new(160.5, y as f32 + 0.5));
            let point = from + along * (-from.y / along.y);
            let ray = along * Vec3::new(1.0, -1.0, 1.0);
            let (travel, _) = room.meets(point + Vec3::Y * 1e-3, ray).unwrap();
            let uv = lens.pixel(point + ray * travel) / Vec2::from(SIZE.map(|edge| edge as f32));
            let inside = uv.min(1.0 - uv).min_element();
            let share = (inside / 0.08).clamp(0.0, 1.0);
            share * share * (3.0 - 2.0 * share)
        };
        // With samples the first pixel is part wall.
        let first = usize::from(samples > 1);
        let sums = column.iter().map(|[r, g, b]| (r + g + b - 1.0).abs());
        let most = sums.skip(first).fold(0.0, f32::max);
        let last = column.last().unwrap();
        let fade = floor.iter().zip(&column).skip(first);
        let fade = fade.map(|(y, shares)| (shares[0] - sure(*y)).abs());
        let fade = fade.fold(0.0, f32::max);
        let between = column.iter().filter(|c| c[0] > 0.02 && c[0] < 0.98).count();
        eprintln!(
            "GPU probe: {samples}x to the edge: shares off by {most:.3}, the fade over {between} \
             pixels by {fade:.3}, at the bottom {last:?}"
        );
        assert!(most < 0.06, "replaced, not added");
        assert!(
            column[first][0] > 0.9,
            "the wall's foot: {:?}",
            column[first]
        );
        assert!(last[1] > 0.95, "past the picture the probe stays");
        // A hard line would be off by a half or more where it falls.
        assert!(between >= 6 && fade < 0.1, "fades to the picture's end");

        // A thin rail in front of the wall. (Rays off a level floor stay in
        // the upright plane through the camera: a post never crosses them.)
        let mut thin = tall.clone();
        thin.turn[0] = -0.2;
        thin.boxes[1].0 = [Vec3::new(-9.0, 0.7, -2.55), Vec3::new(9.0, 0.8, -2.45)];
        let smeared = |thickness: f32| {
            let stage = thin.with(json!({"thickness":thickness, "quality":"high"}));
            let picture = draw(&harness, &stage.scene(), &smooth(samples));
            save(&format!("{samples}x rail {thickness}"), &picture);
            let (room, lens) = (stage.room(), stage.lens());
            (0..SIZE[1])
                .flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)))
                .filter(|(x, y)| light(&picture, *x, *y)[2] > 0.2)
                .filter(|(x, y)| {
                    let near = |dy: f32| {
                        let what = shows(&stage, &room, &lens, *x as f32, *y as f32 + dy);
                        matches!(what, Shows::Mirror(0) | Shows::Baked)
                    };
                    near(-2.0) && near(0.0) && near(2.0)
                })
                .count()
        };
        let (kept, deep) = (smeared(0.1), smeared(10.0));
        eprintln!("GPU probe: {samples}x behind a thin rail: {kept} wrong pixels, {deep} if deep");
        assert!(deep > 50 && kept * 10 < deep);

        // Out with the distance.
        let near = stage().with(json!({"distance":4.0}));
        let picture = draw(&harness, &near.scene(), &smooth(samples));
        let blue = (0..SIZE[1])
            .flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)))
            .filter(|(x, y)| {
                shows(&near, &near.room(), &near.lens(), *x as f32, *y as f32) != Shows::Other
                    && light(&picture, *x, *y)[2] > 0.3
            })
            .count();
        let whole = draw(&harness, &stage().scene(), &smooth(samples));
        eprintln!("GPU probe: {samples}x {blue} pixels mirror the wall 4 metres away");
        assert!(picture != whole);
    }
}

/// Up to the Roughness Limit a mirror gets softer and weaker; a coat over a
/// rough floor mirrors as a coat.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_rough_floor_mirrors_softly_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let look = |floor: Value, reflections: Value| {
        let stage = Stage {
            floor,
            ..stage().with(json!({"quality":"high"})).with(reflections)
        };
        let plain = draw(&harness, &off(&stage).scene(), &smooth(1));
        (draw(&harness, &stage.scene(), &smooth(1)), plain, stage)
    };
    let rough = |roughness: f64| json!({"response":{"type":"dielectric", "roughness":roughness}});
    // Across the cube's left edge, a little above its foot in the mirror.
    let at = mirrored_pixel(
        &stage().lens(),
        Vec3::ZERO,
        Vec3::Y,
        Vec3::new(-0.5, 0.7, -3.5),
    );
    let across = |picture: &[u8]| {
        let row: Vec<f32> = (-14..=14)
            .map(|dx| light(picture, (at.x as i32 + dx) as u32, at.y as u32)[0])
            .collect();
        let most = row.iter().fold(0.0f32, |a, b| a.max(*b));
        let part = row.iter().filter(|c| **c > 0.1 * most && **c < 0.9 * most);
        (most, part.count())
    };
    let mut shown = Vec::new();
    for roughness in [0.08, 0.2, 0.28] {
        let (picture, ..) = look(rough(roughness), json!({}));
        save(&format!("rough {roughness}"), &picture);
        shown.push(across(&picture));
    }
    eprintln!("GPU probe: brightest red and width of its edge by roughness: {shown:?}");
    assert!(shown[2].1 > shown[0].1 + 2, "softer");
    let (weak, ..) = look(rough(0.42), json!({}));
    let (strong, ..) = look(rough(0.42), json!({"roughness_limit":1.0}));
    let (weak, strong) = (across(&weak).0, across(&strong).0);
    eprintln!("GPU probe: at roughness 0.42: {weak:.3}, with a limit of 1 {strong:.3}");
    assert!(weak < 0.8 * strong && weak > 0.0);
    // Half the intensity leaves half of the baked reflection.
    let (half, plain, _) = look(rough(0.08), json!({"intensity":0.5}));
    let (x, y) = (at.x as u32 + 8, at.y as u32);
    let ([red, green, _], [_, whole, _]) = (light(&half, x, y), light(&plain, x, y));
    let (red, green) = (red / BOX / (whole / BAKED), green / whole);
    assert!(
        (red - 0.5).abs() < 0.04 && (green - 0.5).abs() < 0.04,
        "{red} {green}"
    );
    // A matte floor under a coat.
    let coated = json!({"response":{"type":"dielectric", "roughness":0.9}, "metallic":0.0,
        "tint":[0.0, 0.0, 0.0], "coat":1.0, "coat_roughness":0.08});
    let (picture, plain, stage) = look(coated, json!({}));
    save("coat", &picture);
    let (room, lens) = (stage.room(), stage.lens());
    let what = shows(&stage, &room, &lens, x as f32, y as f32);
    assert_eq!(what, Shows::Mirror(0));
    let (seen, before) = (light(&picture, x, y), light(&plain, x, y));
    eprintln!("GPU probe: a coat mirrors {seen:?}, before {before:?}");
    let share = before[1] / BAKED;
    assert!(share > 0.03, "a coat reflects");
    assert!((seen[0] / BOX / share - 1.0).abs() < 0.25 && seen[1] < 0.35 * before[1]);
}

/// A Normal map leans the shaded normals of a floor whose mesh is flat: far
/// off, such a floor would find itself in the picture. It glows blue, which
/// its reflections of the probe and of the red cube do not.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_floor_with_a_normal_map_does_not_mirror_itself_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for bumps in ["bumps-5", "bumps-10"] {
            for quality in ["low", "medium", "high"] {
                let mut stage = stage().with(json!({"quality":quality}));
                stage.boxes.truncate(1);
                stage.boxes[0].0 = [Vec3::new(-2.5, 0.0, -7.0), Vec3::new(-0.5, 2.0, -6.0)];
                stage.eye = Vec3::new(0.0, 1.6, 0.0);
                stage.turn = [-0.06, 0.0];
                // A tile is twenty metres and holds 64 texels each way.
                stage.floor = json!({"emission_color":[0.0, 0.0, 0.3], "normal_texture":bumps,
                    "uv_tiling":[4.0, 4.0], "filter":"nearest"});
                let plain = draw(&harness, &off(&stage).scene(), &smooth(samples));
                let picture = draw(&harness, &stage.scene(), &smooth(samples));
                let name = format!("{samples}x {bumps}, {quality}");
                save(&name, &picture);
                let (room, lens) = (stage.room(), stage.lens());
                let (mut floor, mut itself, mut cube) = (0, 0, 0);
                for (x, y) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))) {
                    let around = [(0.0, 0.0), (-2.0, 0.0), (2.0, 0.0), (0.0, -2.0), (0.0, 2.0)];
                    if around.iter().any(|(dx, dy)| {
                        shows(&stage, &room, &lens, x as f32 + dx, y as f32 + dy) == Shows::Other
                    }) {
                        continue;
                    }
                    let (before, after) = (light(&plain, x, y), light(&picture, x, y));
                    floor += 1;
                    itself += usize::from(after[2] > before[2] + 0.06);
                    cube += usize::from(after[0] > before[0] + 0.3);
                }
                eprintln!(
                    "GPU probe: {name}: {itself} of {floor} floor pixels mirror the floor, \
                     {cube} the cube"
                );
                assert!(floor > 10_000 && cube > 200, "{name}");
                assert!(itself * 500 < floor, "{name}: {itself} of {floor}");
            }
        }
    }
}

/// A polished step on a polished floor, both mirroring one wall: along the
/// step's edges a pixel's samples are part step, part floor, and it holds one
/// mirror. The other's samples keep their baked reflection; no pixel may be
/// darker or brighter than that.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn where_two_mirrors_meet_nothing_glows_gpu_probe() {
    let harness = Harness::new(SIZE, 4);
    let mut stage = stage().with(json!({"quality":"high"}));
    stage.boxes = vec![(
        [Vec3::new(-12.0, 0.0, -8.0), Vec3::new(12.0, 5.0, -7.5)],
        "red",
    )];
    // Turned a little, so that its edges cross the pixels at a slant.
    let (middle, half, turn) = (Vec3::new(0.4, 0.15, -4.0), Vec3::new(1.2, 0.15, 0.6), 0.1);
    stage.extra = vec![node(
        "step",
        middle.to_array(),
        [0.0, turn, 0.0],
        (2.0 * half).to_array(),
        json!({"type":"mesh_renderer", "geometry":{"type":"cube"},
            "material":"floor", "tint":[1.0, 1.0, 1.0, 1.0]}),
    )];
    let plain = draw(&harness, &off(&stage).scene(), &smooth(4));
    let picture = draw(&harness, &stage.scene(), &smooth(4));
    save("two mirrors", &picture);
    let lens = stage.lens();
    let shares = |x: u32, y: u32| {
        let [red, green, _] = light(&picture, x, y);
        let whole = light(&plain, x, y)[1] / BAKED;
        [red / BOX / whole, green / BAKED / whole]
    };
    // The top's edges but the one in front, which the step's front is under.
    let corners = [(-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (1.0, 1.0)].map(|(x, z)| {
        let corner = Vec3::new(x * half.x, half.y, z * half.z);
        lens.pixel(middle + Quat::from_rotation_y(turn) * corner)
    });
    let (mut edge, mut baked, mut most, mut off) = (0, 0.0_f32, 0.0_f32, 0.0_f32);
    for (x, y) in (8..SIZE[1] - 8).flat_map(|y| (8..SIZE[0] - 8).map(move |x| (x, y))) {
        let at = Vec2::new(x as f32, y as f32) + 0.5;
        for ends in corners.windows(2) {
            let along = (ends[1] - ends[0]).normalize();
            let (far, length) = ((at - ends[0]).dot(along), ends[0].distance(ends[1]));
            let out = along.perp();
            if (at - ends[0]).dot(out).abs() > 0.5 || far < 4.0 || far > length - 4.0 {
                continue;
            }
            // Both sides mirror the wall three pixels away from the edge.
            let red = |far: f32| {
                let at = at + out * far;
                shares(at.x as u32, at.y as u32)[0] > 0.9
            };
            if !red(-3.0) || !red(3.0) {
                continue;
            }
            let [red, green] = shares(x, y);
            edge += 1;
            baked += green;
            most = most.max(green);
            off = off.max((red + green - 1.0).abs());
        }
    }
    eprintln!(
        "GPU probe: {edge} pixels on the edges between two mirrors: {:.2} of their light is \
         baked, at most {most:.2}, shares off by {off:.3}",
        baked / edge.max(1) as f32
    );
    assert!(edge > 60, "{edge}");
    assert!(off < 0.06, "{off}");
}

/// Mirrors change what auto exposure meters: turned on, changed or turned
/// off in a view that stands still, they keep it drawing until it has
/// adapted.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_change_of_mirrors_lets_auto_exposure_adapt_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let lit = Stage {
        post: json!({"auto_exposure":{"enabled":true}}),
        ..stage()
    };
    let until = |stage: &Stage| {
        draw(&harness, &stage.scene(), &smooth(1));
        let mut renderer = harness.render.renderer.write();
        let resources = renderer.callback_resources.get_mut::<Resources>().unwrap();
        let view = resources.views[ViewKey::Game.index()].as_mut().unwrap();
        view.post.lens().adapts_until().expect("adapting")
    };
    until(&off(&lit));
    let mut last = until(&off(&lit));
    assert_eq!(until(&off(&lit)), last, "drawing again alone does not");
    for (name, stage) in [
        ("on", lit.clone()),
        ("weaker", lit.with(json!({"intensity":0.5}))),
        ("off", off(&lit)),
    ] {
        let now = until(&stage);
        assert!(now > last, "{name}");
        assert_eq!(until(&stage), now, "{name}, drawn again");
        last = now;
    }
}

/// Split screen, a smaller scene picture and glass over the floor.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn every_view_and_glass_in_front_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let stage = stage();
        let half = |id: &str, turn: f32, x: f32, primary: bool| {
            let mut camera = Stage {
                turn: [stage.turn[0], turn],
                ..stage.clone()
            }
            .camera(id);
            camera["components"][0]["output"] = json!({"type":"viewport",
                "rect":[x, 0.0, 0.5, 1.0], "primary":primary, "order":0});
            camera
        };
        // Both halves look at the cube; then the right one looks away.
        let both = [0.0, std::f32::consts::PI].map(|turn| {
            let cameras = vec![
                half("left", 0.0, 0.0, true),
                half("right", turn, 0.5, false),
            ];
            draw(&harness, &stage.scene_of(cameras), &smooth(samples))
        });
        save(&format!("{samples}x split"), &both[0]);
        let red = |picture: &[u8], from: u32| {
            (0..SIZE[1])
                .flat_map(|y| (from..from + SIZE[0] / 2).map(move |x| (x, y)))
                .filter(|(x, y)| {
                    let [red, green, _] = light(picture, *x, *y);
                    red > 0.3 && green < 0.05
                })
                .count()
        };
        let counts = [(0, 0), (0, 160), (1, 0), (1, 160)].map(|(p, x)| red(&both[p], x));
        eprintln!("GPU probe: {samples}x split screen: red pixels {counts:?}");
        assert!(counts[0] > 400 && counts[0] == counts[1] && counts[2] == counts[0]);
        assert_eq!(counts[3], 0, "a view mirrors its own picture alone");
        for y in (0..SIZE[1]).step_by(3) {
            for x in (0..SIZE[0] / 2).step_by(3) {
                assert_eq!(light(&both[0], x, y), light(&both[0], x + 160, y));
            }
        }
        // Render Scale mirrors the same with fewer pixels.
        for scale in [0.5, 0.77] {
            let shot = Shot {
                render_scale: Some(scale),
                ..smooth(samples)
            };
            let plain = draw(&harness, &off(&stage).scene(), &shot);
            let picture = draw(&harness, &stage.scene(), &shot);
            score(&stage, &picture, &plain).assert(&format!("{samples}x at {scale}"), 0.9);
        }
        // Glass over a part of the floor halves what is behind it and adds
        // its own; the floor does not mirror the glass.
        let mut covered = stage.clone();
        covered.extra = vec![cube(
            "pane",
            [Vec3::new(-0.2, 0.2, -2.02), Vec3::new(0.6, 1.2, -2.0)],
            "glass",
        )];
        let scene = covered.scene();
        let behind = draw(&harness, &stage.scene(), &smooth(samples));
        let picture = draw(&harness, &scene, &smooth(samples));
        save(&format!("{samples}x glass"), &picture);
        // How far inside the pane's front a pixel looks, in metres; there one
        // pixel is about a centimetre.
        let lens = stage.lens();
        let within = |x: u32, y: u32| {
            let (from, along) = lens.ray(Vec2::new(x as f32, y as f32) + 0.5);
            let at = from + along * ((-2.0 - from.z) / along.z);
            (at.x + 0.2).min(0.6 - at.x).min(at.y - 0.2).min(1.2 - at.y)
        };
        let (mut under, mut away) = (0.0f32, 0.0f32);
        let mut count = 0;
        for (x, y) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))) {
            let (inside, outside) = (within(x, y) > 0.03, within(x, y) < -0.05);
            let (seen, clear) = (light(&picture, x, y), light(&behind, x, y));
            for channel in 0..3 {
                if inside {
                    let expected = 0.5 * clear[channel] + 0.5 * 0.2;
                    under = under.max((seen[channel] - expected).abs());
                    count += 1;
                } else if outside {
                    away = away.max((seen[channel] - clear[channel]).abs());
                }
            }
        }
        eprintln!("GPU probe: {samples}x glass: off by {under:.4} behind it, {away:.4} elsewhere");
        assert!(count > 1000 && under < 0.02 && away == 0.0);
    }
}

/// Each picture is of its own frame: after a cut, another size, another
/// quality, a frame that was never shown and a view switched off and on.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn nothing_of_the_last_frame_is_left_gpu_probe() {
    for samples in [1, 4] {
        let fresh = |stage: &Stage| {
            let harness = Harness::new(SIZE, samples);
            draw(&harness, &stage.scene(), &smooth(samples))
        };
        let here = stage();
        let mut there = stage();
        there.eye = Vec3::new(-3.0, 1.0, -1.0);
        there.turn = [-0.3, -0.7];
        let (first, second) = (fresh(&here), fresh(&there));
        let harness = Harness::new(SIZE, samples);
        let see = |stage: &Stage| draw(&harness, &stage.scene(), &smooth(samples));
        assert!(see(&here) == first);
        assert!(see(&there) == second, "a cut");
        assert!(see(&here) == first, "and back");
        let small = Shot {
            render_scale: Some(0.6),
            ..smooth(samples)
        };
        draw(&harness, &there.scene(), &small);
        assert!(see(&here) == first, "another size");
        see(&there.with(json!({"quality":"high"})));
        assert!(see(&here) == first, "another quality");
        see(&off(&there));
        assert!(see(&here) == first, "off and on");
        let lost = Shot {
            dropped: true,
            ..smooth(samples)
        };
        for stage in [&there, &off(&there), &there.with(json!({"quality":"high"}))] {
            draw(&harness, &stage.scene(), &lost);
            assert!(see(&here) == first, "a frame that was never shown");
        }
        let new = Harness::new(SIZE, samples);
        draw(&new, &there.scene(), &lost);
        let after = draw(&new, &here.scene(), &smooth(samples));
        save(&format!("{samples}x first frame lost"), &after);
        save(&format!("{samples}x first frame"), &first);
        assert!(after == first, "a first frame that was never shown");
    }
}

/// A moving camera and a moving cube keep a mirror in its place, with and
/// without TAA, and no pixel flickers that the ray itself does not change.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_moving_camera_keeps_a_steady_mirror_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    for (quality, temporal) in [
        ("low", false),
        ("medium", false),
        ("medium", true),
        ("high", true),
    ] {
        let (mut flicker, mut pairs) = (0usize, 0usize);
        let mut before: Option<(Stage, Vec<u8>)> = None;
        for step in 0..24 {
            let mut stage = stage().with(json!({"quality":quality}));
            stage.eye.x = 0.1 + 0.02 * step as f32;
            stage.turn[1] = 0.003 * step as f32;
            stage.boxes[0].0 = (stage.boxes[0].0).map(|at| at + Vec3::X * 0.01 * step as f32);
            let shot = Shot {
                temporal: temporal.then_some(1.0 + step as f32 / 60.0),
                ..Shot::default()
            };
            let picture = draw(&harness, &stage.scene(), &shot);
            let name = format!("moving, {quality}, TAA {temporal}, step {step}");
            if step % 8 == 7 {
                let plain = Harness::new(SIZE, 1);
                let plain = draw(&plain, &off(&stage).scene(), &Shot::default());
                score(&stage, &picture, &plain).assert(&name, 0.94);
                save(&name, &picture);
            }
            if let Some((then, old)) = &before {
                let (rooms, lenses) = ([then.room(), stage.room()], [then.lens(), stage.lens()]);
                for (x, y) in (6..SIZE[1] - 6)
                    .step_by(3)
                    .flat_map(|y| (6..SIZE[0] - 6).step_by(3).map(move |x| (x, y)))
                {
                    let what = |i: usize, dx: f32, dy: f32| {
                        let stage = if i == 0 { then } else { &stage };
                        shows(stage, &rooms[i], &lenses[i], x as f32 + dx, y as f32 + dy)
                    };
                    let here = what(0, 0.0, 0.0);
                    let same = matches!(here, Shows::Mirror(_) | Shows::Baked)
                        && (0..2).all(|i| {
                            [(-4.0, 0.0), (4.0, 0.0), (0.0, -4.0), (0.0, 4.0)]
                                .iter()
                                .all(|(dx, dy)| what(i, *dx, *dy) == here)
                        });
                    if same {
                        let (a, b) = (light(old, x, y), light(&picture, x, y));
                        pairs += 1;
                        flicker += usize::from((0..3).any(|c| (a[c] - b[c]).abs() > 0.06));
                    }
                }
            }
            before = Some((stage, picture));
        }
        let share = flicker as f32 / pairs as f32;
        eprintln!("GPU probe: {quality}, TAA {temporal}: {flicker} of {pairs} pixels flicker");
        assert!(pairs > 10_000 && share < 0.01, "{share}");
    }
    // Without TAA nothing changes from draw to draw.
    let still = stage().scene();
    let first = draw(&harness, &still, &Shot::default());
    assert!(first == draw(&harness, &still, &Shot::default()));
}

/// GPU time of the pass and of every pass at 1080p, for each quality. The
/// cases take turns, forwards and then backwards, so that a load that comes
/// or goes falls on all of them.
#[ignore = "benchmark: Screen Reflections at 1920x1080 on a GPU"]
#[test]
fn screen_reflections_cost_timing() {
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let spread = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        let at = |share: f64| {
            let last = values.len().saturating_sub(1) as f64;
            values.get((share * last) as usize).copied().unwrap_or(0.0)
        };
        [at(0.5), at(0.1), at(0.9)]
    };
    for samples in [1, 4] {
        let harness = Harness::new([1920, 1080], samples);
        let info = harness.render.adapter.get_info();
        eprintln!(
            "{:?} {} ({}), 1920x1080, {samples}x; load {}",
            info.backend,
            info.name,
            info.driver_info,
            load().trim()
        );
        let mut cases = vec![("off".to_owned(), off(&stage()).scene())];
        for quality in ["low", "medium", "high"] {
            let stage = stage().with(json!({"quality":quality}));
            cases.push((quality.to_owned(), stage.scene()));
        }
        let mut times = vec![(Vec::new(), Vec::new()); cases.len()];
        for round in 0..12 {
            for step in 0..cases.len() {
                let case = if round % 2 == 0 {
                    step
                } else {
                    cases.len() - 1 - step
                };
                for frame in 0..5 {
                    let receipt = profiler::Receipt::default();
                    let shot = Shot {
                        receipt: Some(receipt.clone()),
                        ..smooth(samples)
                    };
                    draw(&harness, &cases[case].1, &shot);
                    (harness.render.device)
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                    // The first frames of a case make its images.
                    if round == 0 || frame < 2 {
                        continue;
                    }
                    let passes = receipt.sample().passes;
                    let pass = passes.get(profiler::GpuPass::Reflections);
                    times[case].0.push(pass.unwrap_or(0.0) / 1e3);
                    times[case].1.extend(passes.span_us.map(|us| us / 1e3));
                }
            }
        }
        for ((name, _), (pass, span)) in cases.iter().zip(times) {
            let count = pass.len();
            let ([pass, low, high], [every, first, last]) = (spread(pass), spread(span));
            eprintln!(
                "{name:>7}: pass {pass:.2} ms ({low:.2} to {high:.2}), every pass {every:.2} ms \
                 ({first:.2} to {last:.2}), {count} frames"
            );
        }
        eprintln!("load after {}", load().trim());
    }
}

/// Write a picture for a person to look at, where `ROT_REFLECTIONS_PROBE_DUMP`
/// names a folder.
fn save(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_REFLECTIONS_PROBE_DUMP") else {
        return;
    };
    let mut file = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    file.extend(pixels.chunks(4).flat_map(|pixel| &pixel[..3]));
    let path = std::path::Path::new(&folder).join(format!("{name}.ppm"));
    std::fs::write(path, file).unwrap();
}
