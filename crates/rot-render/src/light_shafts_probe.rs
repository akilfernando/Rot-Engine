//! Light Shafts through the Game entry point, against the same integral
//! added up on the CPU.
//!
//! The scenes are black under a black fog, so a pixel shows only the light
//! the fog scatters. The reference walks each ray in fine steps, asks
//! boxes instead of shadow maps what is blocked, and takes how much the fog
//! fades from the formula of the surface shader's own fog.
use crate::light_cookies::tests::quarters;
use crate::particle_probe::Harness;
use crate::*;
use glam::{Quat, Vec3};
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SIZE: [u32; 2] = [320, 180];
const FOV: f32 = 60.0;

fn node(id: &str, at: [f32; 3], turn: [f32; 3], scale: [f32; 3], mut part: Value) -> Value {
    part["id"] = json!(format!("{id}-part"));
    part["enabled"] = json!(true);
    json!({"id":id, "name":id, "enabled":true, "parent":null,
        "transform":{"translation":at, "rotation":turn, "scale":scale}, "components":[part]})
}

/// A box of the scene: its middle and its size.
#[derive(Clone, Copy)]
struct Block([f32; 3], [f32; 3]);

impl Block {
    fn node(self, id: usize) -> Value {
        node(
            &format!("block-{id}"),
            self.0,
            [0.0; 3],
            self.1,
            json!({"type":"mesh_renderer", "geometry":{"type":"cube"}, "material":"black",
                "tint":[1.0, 1.0, 1.0, 1.0]}),
        )
    }

    /// Where a ray enters it, if it does.
    fn hit(self, start: Vec3, way: Vec3) -> Option<f32> {
        let half = 0.5 * Vec3::from(self.1);
        let from = start - Vec3::from(self.0);
        let (a, b) = ((-half - from) / way, (half - from) / way);
        let (enter, leave) = (a.min(b).max_element(), a.max(b).min_element());
        (enter <= leave && leave > 0.0).then_some(enter.max(0.0))
    }
}

/// A light of the scene, as the file holds it and as the reference sees it.
#[derive(Clone, Copy, Default)]
struct Lamp {
    at: [f32; 3],
    /// Fixed-axis Euler rotation; the light shines along local -Z.
    turn: [f32; 3],
    color: [f32; 3],
    intensity: f32,
    range: f32,
    /// Inner and outer half angles of a spot.
    cone: Option<[f32; 2]>,
    shadow: bool,
}

impl Lamp {
    fn node(&self, id: &str) -> Value {
        let shadow = json!({"enabled":self.shadow, "depth_bias_texels":1.5});
        let kind = match (self.range > 0.0, self.cone) {
            (false, _) => json!({"type":"directional", "shadow":{"enabled":self.shadow,
                "quality":"high", "depth_bias_texels":1.0, "normal_bias_texels":1.0}}),
            (true, None) => json!({"type":"point", "range":self.range, "shadow":shadow}),
            (true, Some([inner, outer])) => json!({"type":"spot", "range":self.range,
                "inner_degrees":inner, "outer_degrees":outer, "shadow":shadow}),
        };
        let mut part = json!({"type":"light", "color":self.color, "intensity":self.intensity,
            "kind":kind});
        if self.range > 0.0 {
            part["light_shafts"] = json!(true);
        }
        node(id, self.at, self.turn, [1.0; 3], part)
    }

    /// Towards where it shines from.
    fn incoming(&self) -> Vec3 {
        crate::lighting_gpu::incoming_direction(self.turn)
    }

    /// The light at a point and the way it comes from.
    fn reaches(&self, point: Vec3, blocks: &[Block]) -> (f32, Vec3) {
        let (way, distance, mut bright) = if self.range > 0.0 {
            let delta = Vec3::from(self.at) - point;
            let distance = delta.length();
            let q = (distance / self.range).powi(2).min(1.0);
            (
                delta / distance.max(1e-6),
                distance,
                (1.0 - q * q).powi(2) / (1.0 + distance * distance),
            )
        } else {
            (self.incoming(), 1e5, 1.0)
        };
        if let Some([inner, outer]) = self.cone {
            let chord = |degrees: f32| 4.0 * (0.5 * degrees.to_radians()).sin().powi(2);
            let off = (way - self.incoming()).length_squared();
            let soft = (chord(outer) - off) / (chord(outer) - chord(inner));
            bright *= soft.clamp(0.0, 1.0).powi(2);
        }
        let blocked = self.shadow
            && blocks
                .iter()
                .any(|block| block.hit(point, way).is_some_and(|hit| hit < distance));
        (if blocked { 0.0 } else { bright }, way)
    }
}

#[derive(Clone, Copy)]
enum Lens {
    Perspective,
    /// With this Vertical Size.
    Flat(f32),
}

/// A scene the probes draw and the reference walks.
#[derive(Clone)]
struct Room {
    fog: Value,
    blocks: Vec<Block>,
    lamps: Vec<Lamp>,
    eye: [f32; 3],
    /// Pitch and yaw of the camera.
    turn: [f32; 2],
    lens: Lens,
    post: Value,
    extra: Vec<Value>,
}

impl Room {
    fn new(fog: Value, blocks: &[Block], lamps: &[Lamp]) -> Self {
        Self {
            fog,
            blocks: blocks.to_vec(),
            lamps: lamps.to_vec(),
            eye: [0.0, 1.5, 0.0],
            turn: [0.0; 2],
            lens: Lens::Perspective,
            post: json!({}),
            extra: Vec::new(),
        }
    }

    fn camera(&self) -> Value {
        let view = match self.lens {
            Lens::Perspective => {
                json!({"type":"transform_perspective", "vertical_fov_degrees":FOV,
                "clip":{"near":0.1, "far":1000.0}})
            }
            Lens::Flat(size) => json!({"type":"transform_orthographic", "vertical_size":size,
                "clip":{"near":0.1, "far":100.0}}),
        };
        node(
            "camera",
            self.eye,
            [self.turn[0], self.turn[1], 0.0],
            [1.0; 3],
            json!({"type":"camera", "view":view}),
        )
    }

    fn scene(&self) -> ComponentScene {
        let mut objects = vec![self.camera()];
        objects.extend(self.blocks.iter().enumerate().map(|(id, b)| b.node(id)));
        objects.extend(
            (self.lamps.iter().enumerate()).map(|(id, lamp)| lamp.node(&format!("lamp-{id}"))),
        );
        objects.extend(self.extra.iter().cloned());
        self.scene_of(objects)
    }

    fn scene_of(&self, objects: Vec<Value>) -> ComponentScene {
        let mut post = json!({"ssao":{"enabled":false}, "bloom":{"enabled":false},
            "grading":{"tonemapper":"none"}, "anti_aliasing":"off"});
        for (name, value) in self.post.as_object().unwrap() {
            post[name] = value.clone();
        }
        let black = json!({"response":{"type":"unlit"}, "tint":[0.0, 0.0, 0.0],
            "filter":"linear", "address":"repeat"});
        let mut scene = json!({"id":"light-shafts-probe", "objects":objects,
            "background":[0.0, 0.0, 0.0], "materials":{"black":black, "glass":black, "screen":black},
            "display":{"type":"surface_hdr", "exposure_stops":0.0}, "post_process":post});
        if !self.fog.is_null() {
            scene["fog"] = self.fog.clone();
        }
        let file = json!({"format":"rot-scene", "format_version":23, "scene":scene});
        ComponentScene::read_json(file.to_string().as_bytes()).unwrap()
    }

    /// The ray through a pixel's middle, and its length for a metre forward.
    fn ray(&self, x: f32, y: f32) -> (Vec3, Vec3, f32) {
        let turn = Quat::from_rotation_y(self.turn[1]) * Quat::from_rotation_x(self.turn[0]);
        let [width, height] = SIZE.map(|edge| edge as f32);
        let aspect = width / height;
        let clip = [
            (x + 0.5) / width * 2.0 - 1.0,
            1.0 - (y + 0.5) / height * 2.0,
        ];
        let eye = Vec3::from(self.eye);
        match self.lens {
            Lens::Perspective => {
                let half = (FOV / 2.0).to_radians().tan();
                let way = turn * Vec3::new(clip[0] * half * aspect, clip[1] * half, -1.0);
                (eye, way.normalize(), way.length())
            }
            Lens::Flat(size) => {
                let half = 0.5 * size;
                let at = turn * Vec3::new(clip[0] * half * aspect, clip[1] * half, 0.0);
                (eye + at, turn * Vec3::NEG_Z, 1.0)
            }
        }
    }

    /// The scattered light at a pixel, added up in fine steps.
    fn reference(&self, x: f32, y: f32) -> [f32; 3] {
        const STEPS: usize = 4000;
        let fog: rot_scene::Fog = serde_json::from_value(self.fog.clone()).unwrap();
        let (start, way, _) = self.ray(x, y);
        let end = (self.blocks.iter())
            .filter_map(|block| block.hit(start, way))
            .fold(f32::INFINITY, f32::min);
        assert!(end.is_finite(), "the reference has no sky");
        let g = fog.light_shafts.scattering;
        let phase = |toward: f32| 0.25 * (1.0 - g * g) / (1.0 + g * g - 2.0 * g * toward).powf(1.5);
        let mut sum = Vec3::ZERO;
        let mut thick = 0.0f64;
        let mut before = 0.0;
        for step in 0..STEPS {
            let length = end / STEPS as f32;
            let along = (step as f32 + 0.5) * length;
            let at = start + way * along;
            let thinned = (-fog.height_falloff * (at.y - fog.height)).exp();
            thick += f64::from(fog.density * thinned * length);
            let faded = match fog.mode {
                rot_scene::FogMode::Linear => {
                    (along + 0.5 * length - fog.start) / (fog.end - fog.start)
                }
                rot_scene::FogMode::Exponential => (1.0 - (-thick).exp()) as f32,
                rot_scene::FogMode::ExponentialSquared => (1.0 - (-thick * thick).exp()) as f32,
            }
            .clamp(0.0, fog.max_opacity);
            for lamp in &self.lamps {
                let (bright, from) = lamp.reaches(at, &self.blocks);
                sum += Vec3::from(lamp.color)
                    * (lamp.intensity * bright * phase(from.dot(way)) * (faded - before));
            }
            before = faded;
        }
        (sum * fog.light_shafts.strength).to_array()
    }
}

#[derive(Clone, Default)]
struct Shot {
    time: f32,
    /// Samples a pixel; 0 is one, as is 1.
    samples: u32,
    render_scale: Option<f64>,
    limit: Option<rot_scene::ShaftLimit>,
    temporal: bool,
    receipt: Option<profiler::Receipt>,
    textures: BTreeMap<String, Arc<rot_assets::Texture>>,
}

fn smooth(samples: u32) -> Shot {
    Shot {
        samples,
        ..Shot::default()
    }
}

/// Draw the Game view until it paints with its shaders ready.
fn draw(harness: &Harness, scene: &ComponentScene, shot: &Shot) -> Vec<u8> {
    let mut scene = scene.clone();
    if shot.samples > 1 {
        scene.post_process.as_mut().unwrap().anti_aliasing = rot_scene::AntiAliasing::Msaa4x;
    }
    let mut frame =
        rot_scene::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    frame.set_shader_time(shot.time);
    for _ in 0..200 {
        maintain_assets(&harness.render, &harness.context).unwrap();
        let mut receipt = FrameReceipt::default();
        let pixels = harness.composite(shot.receipt.is_none(), |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let mut navigation = NavigationOptions {
                    view_key: ViewKey::Game,
                    show_controls: false,
                    player_view: true,
                    temporal_aa: shot.temporal,
                    profiler: shot.receipt.clone(),
                    ..Default::default()
                };
                navigation.quality.light_shafts = shot.limit;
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
                    &shot.textures,
                    &mut navigation,
                    surface,
                )
                .receipt;
            });
        });
        let waited = (harness.render.renderer.write().callback_resources)
            .get_mut::<Resources>()
            .is_some_and(|resources| resources.surface_banks.finish_pending());
        if receipt.is_fresh_painted() && !waited {
            let renderer = harness.render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            let metrics = resources.metrics[ViewKey::Game.index()].lock().unwrap();
            assert_eq!(metrics.sample_count, shot.samples.max(1));
            return pixels;
        }
    }
    panic!("the Game view never painted a fresh scene image");
}

/// The size of what the Game view holds for Light Shafts.
fn made(harness: &Harness) -> Option<[u32; 2]> {
    let renderer = harness.render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>().unwrap();
    resources.views[ViewKey::Game.index()]
        .as_ref()
        .and_then(|view| view.post.light_shafts_allocated())
}

/// A pixel as light, 0 to 1 a channel.
fn light(pixels: &[u8], x: usize, y: usize) -> [f32; 3] {
    let index = 4 * (y * SIZE[0] as usize + x);
    [0, 1, 2].map(|channel| {
        let value = f32::from(pixels[index + channel]) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

/// How far a picture is from the reference on a grid of its pixels: on
/// average, at most, and the reference's brightest.
fn compare(name: &str, room: &Room, pixels: &[u8]) -> [f32; 3] {
    let (mut sum, mut worst, mut most, mut count) = (0.0, 0.0f32, 0.0f32, 0.0);
    let mut place = (0, 0);
    for y in (5..SIZE[1] as usize).step_by(17) {
        for x in (4..SIZE[0] as usize).step_by(19) {
            let expected = room.reference(x as f32, y as f32);
            let got = light(pixels, x, y);
            for channel in 0..3 {
                let off = (got[channel] - expected[channel]).abs();
                if off > worst {
                    (worst, place) = (off, (x, y));
                }
                sum += off;
                most = most.max(expected[channel]);
                count += 1.0;
            }
        }
    }
    let average = sum / count;
    eprintln!(
        "GPU probe: {name}: off by {average:.4} on average, {worst:.4} at most at {place:?}; the \
         reference reaches {most:.3}"
    );
    assert!(most < 0.97, "{name}: nothing clips");
    [average, worst, most]
}

fn fog(fields: Value) -> Value {
    let mut fog = json!({"mode":"exponential", "color":[0.0, 0.0, 0.0], "density":0.06,
        "sky_affect":0.0, "light_shafts":{"enabled":true}});
    for (name, value) in fields.as_object().unwrap() {
        fog[name] = value.clone();
    }
    fog
}

/// Everything in view ends at this wall, 20 metres away.
const WALL: Block = Block([0.0, 1.5, -20.5], [80.0, 60.0, 1.0]);

/// A sun from the upper left, ahead of the camera.
fn sun() -> Lamp {
    Lamp {
        turn: [-0.7, -2.4, 0.0],
        color: [1.0, 0.8, 0.5],
        intensity: 0.8,
        shadow: true,
        ..Lamp::default()
    }
}

fn point() -> Lamp {
    Lamp {
        at: [1.5, 2.0, -6.0],
        color: [1.0, 0.5, 0.2],
        intensity: 6.0,
        range: 8.0,
        ..Lamp::default()
    }
}

fn spot() -> Lamp {
    Lamp {
        at: [-3.0, 4.5, -8.0],
        turn: [-1.2, -0.6, 0.0],
        color: [0.4, 0.8, 1.0],
        intensity: 16.0,
        range: 12.0,
        cone: Some([15.0, 24.0]),
        ..Lamp::default()
    }
}

/// The stated sum: strength * integral of light * phase * visibility dF,
/// where F is the share the surface shader's fog fades.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn open_and_blocked_light_match_the_sum_gpu_probe() {
    let everything = Block([0.0, 30.0, -10.0], [200.0, 1.0, 200.0]);
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for (name, fog) in [
            ("exponential", fog(json!({}))),
            (
                "exponential squared",
                fog(
                    json!({"mode":"exponential_squared", "light_shafts":{"enabled":true,
                    "scattering":0.0, "strength":2.0}}),
                ),
            ),
            (
                "linear",
                fog(json!({"mode":"linear", "start":4.0, "end":30.0,
                    "light_shafts":{"enabled":true, "scattering":0.8, "strength":0.5}})),
            ),
            (
                "at most a third",
                fog(json!({"density":0.2, "max_opacity":0.33})),
            ),
            (
                "low lying",
                fog(json!({"density":0.12, "height":1.0, "height_falloff":0.7})),
            ),
        ] {
            // From the side, so that the wall is not in the way.
            let side = Lamp {
                turn: [-0.7, 1.5, 0.0],
                ..sun()
            };
            let lit = Lamp {
                shadow: false,
                ..side
            };
            let open = Room::new(fog.clone(), &[WALL], &[lit]);
            let picture = draw(&harness, &open.scene(), &smooth(samples));
            let name = format!("{samples}x open sun, {name}");
            let [_, worst, most] = compare(&name, &open, &picture);
            assert!(most > 0.08, "{name}: {most}");
            // Nothing is sampled where nothing blocks: exact but for the
            // half-size picture and 8 bits.
            assert!(worst < 0.01, "{name}: {worst}");
            // The same with a map to read, which holds nothing in the way.
            let mapped = Room::new(fog.clone(), &[WALL], &[side]);
            let picture = draw(&harness, &mapped.scene(), &smooth(samples));
            let [_, worst, _] = compare(&format!("{name}, with shadows"), &open, &picture);
            assert!(worst < 0.01, "{name}: {worst}");
            let shut = Room::new(fog.clone(), &[WALL, everything], &[side]);
            let picture = draw(&harness, &shut.scene(), &smooth(samples));
            let [_, worst, most] = compare(&format!("{name}, shut out"), &shut, &picture);
            assert!(most == 0.0 && worst == 0.0, "{name}: {worst}");
        }
        for (name, lamp, fog) in [
            (
                "spot",
                spot(),
                fog(json!({"light_shafts":{"enabled":true, "strength":6.0}})),
            ),
            ("point", point(), fog(json!({}))),
            (
                "point in low fog",
                point(),
                fog(json!({"density":0.15, "height":1.0, "height_falloff":0.7})),
            ),
        ] {
            let room = Room::new(fog, &[WALL], &[lamp]);
            let picture = draw(&harness, &room.scene(), &smooth(samples));
            let [average, worst, most] =
                compare(&format!("{samples}x one {name}"), &room, &picture);
            assert!(most > 0.05, "{name}: {most}");
            assert!(average < 0.004 && worst < 0.03, "{name}: {average} {worst}");
        }
    }
}

/// Sun through a hole in a roof, with a pillar across half of it.
fn hall(quality: &str) -> Room {
    let roof = |at: [f32; 3], size: [f32; 3]| Block(at, size);
    Room::new(
        fog(json!({"light_shafts":{"enabled":true, "quality":quality, "scattering":0.3}})),
        &[
            WALL,
            // Around a hole 3 metres wide and 2 deep above (0, 6, -10).
            roof([-21.5, 6.0, -10.0], [40.0, 0.4, 60.0]),
            roof([21.5, 6.0, -10.0], [40.0, 0.4, 60.0]),
            roof([0.0, 6.0, -31.0], [3.0, 0.4, 40.0]),
            roof([0.0, 6.0, 11.0], [3.0, 0.4, 40.0]),
            Block([0.3, 9.0, -10.0], [0.5, 6.0, 8.0]),
        ],
        &[Lamp {
            turn: [-1.25, 0.5, 0.0],
            intensity: 8.0,
            ..sun()
        }],
    )
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_beam_stands_where_the_light_gets_in_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        for (quality, most_off) in [("low", 0.02), ("medium", 0.012), ("high", 0.01)] {
            let room = hall(quality);
            let picture = draw(&harness, &room.scene(), &smooth(samples));
            if samples == 1 {
                save(&format!("beam-{quality}"), &picture);
            }
            let [average, _, most] =
                compare(&format!("{samples}x beam, {quality}"), &room, &picture);
            assert!(most > 0.1 && average < most_off, "{average} of {most}");
        }
        // A post in front of a lamp cuts its glow; without shadows it does not.
        let post = Block([1.0, 1.5, -5.6], [0.3, 8.0, 0.3]);
        for (name, lamp) in [
            ("point", point()),
            (
                "spot",
                Lamp {
                    at: [2.0, 1.6, -6.0],
                    turn: [0.0, 1.95, 0.0],
                    ..spot()
                },
            ),
        ] {
            let look = |shadow| {
                let room = Room::new(
                    fog(json!({"light_shafts":{"enabled":true, "quality":"high",
                        "strength":2.0}})),
                    &[WALL, post],
                    &[Lamp { shadow, ..lamp }],
                );
                let picture = draw(&harness, &room.scene(), &smooth(samples));
                let name = format!("{samples}x {name} by a post, shadows {shadow}");
                let [average, ..] = compare(&name, &room, &picture);
                assert!(average < 0.002, "{name}: {average}");
                picture
            };
            let (cut, whole) = (look(true), look(false));
            let most = (0..SIZE[0] as usize * SIZE[1] as usize)
                .map(|at| {
                    light(&whole, at, 0)[0].max(light(&whole, at, 0)[2])
                        - light(&cut, at, 0)[0].max(light(&cut, at, 0)[2])
                })
                .fold(0.0, f32::max);
            eprintln!("GPU probe: {samples}x the post takes {most:.3} from the {name}");
            assert!(most > 0.03, "{name}: {most}");
        }
    }
}

/// The mean light of a square of pixels.
fn around(pixels: &[u8], x: usize, y: usize) -> f32 {
    let mut sum = 0.0;
    for (dx, dy) in (0..8).flat_map(|dx| (0..8).map(move |dy| (dx, dy))) {
        sum += light(pixels, x + dx - 4, y + dy - 4)[0];
    }
    sum / 64.0
}

/// Every way of having no light in the fog: no pass, no memory, and the
/// picture of a scene that never heard of it.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn nothing_is_made_or_drawn_while_off_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let look = |room: &Room, limit| {
            let receipt = profiler::Receipt::default();
            let shot = |receipt| Shot {
                samples,
                limit,
                receipt,
                ..Shot::default()
            };
            draw(&harness, &room.scene(), &shot(Some(receipt.clone())));
            (harness.render.device)
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            let passes = receipt.sample().passes;
            let ran = passes.get(profiler::GpuPass::LightShafts).is_some();
            (draw(&harness, &room.scene(), &shot(None)), ran)
        };
        let mut unlit = point();
        unlit.intensity = 0.0;
        let with = |shafts: Value, lamps: &[Lamp]| {
            let mut fog = fog(json!({"color":[0.2, 0.3, 0.4], "light_shafts":shafts}));
            if shafts.is_null() {
                fog.as_object_mut().unwrap().remove("light_shafts");
            }
            Room::new(fog, &[WALL, Block([1.0, 1.0, -6.0], [1.0; 3])], lamps)
        };
        let on = json!({"enabled":true});
        let (lit, ran) = look(&with(on.clone(), &[sun(), point()]), None);
        assert_eq!(made(&harness), Some([160, 90]));
        let (plain, off) = look(&with(Value::Null, &[sun(), point()]), None);
        assert!(plain != lit && ran && !off);
        assert_eq!(made(&harness), None, "given back");
        for (name, room, limit) in [
            (
                "off",
                with(json!({"strength":2.0}), &[sun(), point()]),
                None,
            ),
            (
                "no strength",
                with(json!({"enabled":true, "strength":0.0}), &[sun(), point()]),
                None,
            ),
            (
                "a level that draws none",
                with(on.clone(), &[sun(), point()]),
                Some(rot_scene::ShaftLimit::Off),
            ),
            ("no light", with(on.clone(), &[]), None),
            ("a dark light", with(on.clone(), &[unlit]), None),
        ] {
            let (picture, ran) = look(&room, limit);
            assert!(!ran && made(&harness).is_none(), "{name}");
            assert!(picture == plain, "{name}");
        }
        for (name, fields) in [
            ("no fog in the way", json!({"density":0.0})),
            ("clear", json!({"max_opacity":0.0})),
        ] {
            let room = Room::new(fog(fields), &[WALL], &[sun()]);
            assert!(!look(&room, None).1 && made(&harness).is_none(), "{name}");
        }
        // Legacy SDR has no HDR picture to add light to.
        let mut legacy = with(on.clone(), &[sun(), point()]).scene();
        legacy.display = rot_scene::DisplayProfile::LegacySdr;
        let mut shown = with(Value::Null, &[sun(), point()]).scene();
        shown.display = rot_scene::DisplayProfile::LegacySdr;
        let pictures = [legacy, shown].map(|scene| draw(&harness, &scene, &smooth(samples)));
        assert!(made(&harness).is_none() && pictures[0] == pictures[1]);
        // A level lowers the quality and never raises it.
        for (quality, limit, size) in [
            ("high", rot_scene::ShaftLimit::Low, [80, 45]),
            ("low", rot_scene::ShaftLimit::High, [80, 45]),
            ("high", rot_scene::ShaftLimit::Medium, [160, 90]),
        ] {
            look(
                &with(json!({"enabled":true, "quality":quality}), &[sun()]),
                Some(limit),
            );
            assert_eq!(made(&harness), Some(size), "{quality} under {limit:?}");
        }
    }
}

#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn every_kind_of_view_shows_the_same_light_gpu_probe() {
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        // Render Scale draws the same light with fewer pixels.
        let room = hall("medium");
        for scale in [0.5, 0.77] {
            let shot = Shot {
                render_scale: Some(scale),
                ..smooth(samples)
            };
            let picture = draw(&harness, &room.scene(), &shot);
            let [average, ..] = compare(&format!("{samples}x at {scale}"), &room, &picture);
            assert!(average < 0.006, "{average}");
        }
        // An orthographic view, whose rays are parallel.
        for (name, mut room) in [
            ("sun", hall("high")),
            ("point", Room::new(fog(json!({})), &[WALL], &[point()])),
            (
                "spot",
                Room::new(
                    fog(json!({"light_shafts":{"enabled":true, "strength":6.0}})),
                    &[WALL],
                    &[spot()],
                ),
            ),
            (
                "low fog",
                Room::new(
                    fog(json!({"density":0.12, "height":1.0, "height_falloff":0.7})),
                    &[WALL],
                    &[point()],
                ),
            ),
        ] {
            room.lens = Lens::Flat(9.0);
            room.turn = [-0.25, 0.3];
            room.eye = [1.0, 2.5, 0.0];
            let picture = draw(&harness, &room.scene(), &smooth(samples));
            let [average, _, most] =
                compare(&format!("{samples}x orthographic, {name}"), &room, &picture);
            assert!(
                average < 0.005 && most > 0.03,
                "{name}: {average} of {most}"
            );
        }
        // Split screen: each half sees its own.
        let half = |id: &str, turn: f32, x: f32, primary: bool| {
            let mut camera = Room {
                turn: [0.0, turn],
                ..room.clone()
            }
            .camera();
            camera["id"] = json!(id);
            camera["components"][0]["id"] = json!(format!("{id}-part"));
            camera["components"][0]["output"] = json!({"type":"viewport",
                "rect":[x, 0.0, 0.5, 1.0], "primary":primary, "order":0});
            camera
        };
        let room = Room::new(fog(json!({})), &[WALL], &[point()]);
        let mut objects = vec![half("left", 0.0, 0.0, true), half("right", 3.1, 0.5, false)];
        objects.extend([WALL.node(0), point().node("lamp")]);
        let split = draw(&harness, &room.scene_of(objects), &smooth(samples));
        let whole = draw(&harness, &room.scene(), &smooth(samples));
        // The lamp is 0.25 to the right of the middle a metre ahead.
        let across = 0.25 / (FOV / 2.0).to_radians().tan() * SIZE[1] as f32 / 2.0;
        let (at, middle) = (across as usize, SIZE[1] as usize / 2 - 13);
        let [seen, away] = [80, 240].map(|x| around(&split, x + at, middle));
        let alone = around(&whole, 160 + at, middle);
        eprintln!("GPU probe: {samples}x split screen {seen:.3} and {away:.3}, alone {alone:.3}");
        assert!((seen - alone).abs() < 0.01 && alone > 0.2 && away < 0.02);
        // A screen in a dry room shows a camera's own fog.
        let mut feed = room.camera();
        feed["id"] = json!("feed-camera");
        feed["components"][0]["id"] = json!("feed-part");
        feed["components"][0]["output"] = json!({"type":"texture", "name":"feed",
            "size":[128, 72], "format":"rgba8_srgb", "excluded_objects":["monitor"]});
        let mut objects = vec![feed, WALL.node(0), point().node("lamp")];
        objects.push(node(
            "camera",
            [0.0, 100.0, 0.0],
            [0.0; 3],
            [1.0; 3],
            json!({"type":"camera", "view":{"type":"transform_perspective",
                "vertical_fov_degrees":FOV, "clip":{"near":0.1, "far":1000.0}}}),
        ));
        objects.push(node(
            "monitor",
            [0.0, 100.0, -1.0],
            [0.0; 3],
            [2.0, 1.125, 0.01],
            json!({"type":"mesh_renderer", "geometry":{"type":"cube"}, "material":"screen",
                "tint":[1.0, 1.0, 1.0, 1.0], "cast_shadows":"off"}),
        ));
        let mut fed = room.scene_of(objects);
        let screen = fed.materials.get_mut("screen").unwrap();
        screen.tint = [1.0; 3];
        screen.base_color_render_texture =
            Some(rot_scene::camera_output::RenderTextureName("feed".into()));
        draw(&harness, &fed, &smooth(samples));
        let picture = draw(&harness, &fed, &smooth(samples));
        save(&format!("feed-{samples}"), &picture);
        let brightest = (0..SIZE[0] as usize * SIZE[1] as usize)
            .map(|at| light(&picture, at, 0)[0])
            .fold(0.0, f32::max);
        eprintln!("GPU probe: {samples}x render texture reaches {brightest:.3}");
        assert!(brightest > 0.15);
    }
}

/// The sky has no distance, so a beam in front of it counts whole for the
/// first 100 metres and by Sky Affect beyond.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn light_stands_in_front_of_the_sky_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let mut lit = sun();
    lit.shadow = false;
    let look = |density: f32, sky: f32, blocks: &[Block], lamp: Lamp| {
        let mut room = Room::new(
            fog(json!({"density":density, "sky_affect":sky})),
            blocks,
            &[lamp],
        );
        room.turn[0] = 0.0;
        draw(&harness, &room.scene(), &smooth(1))
    };
    let far = Block([0.0, 0.0, -400.5], [1000.0, 1000.0, 1.0]);
    let at = |pixels: &[u8]| around(pixels, 160, 100);
    // 30 metres of fog leave 95% faded: the sky's distance does not matter.
    let (thick, wall) = (look(0.1, 0.0, &[], lit), look(0.1, 0.0, &[far], lit));
    // Thin fog: 9.5% within 100 metres, 33% before the wall.
    let (near, whole) = (look(0.001, 0.0, &[], lit), look(0.001, 1.0, &[], lit));
    let back = look(0.001, 0.0, &[far], lit);
    let [thick, wall, near, whole, back] = [thick, wall, near, whole, back].map(|p| at(&p));
    eprintln!(
        "GPU probe: sky in thick fog {thick:.3}, a far wall {wall:.3}; in thin fog {near:.3}, with \
         Sky Affect {whole:.3}, a far wall {back:.3}"
    );
    assert!((thick - wall).abs() < 0.01 && wall > 0.05);
    let share = (near / thick - 0.095).abs();
    assert!(share < 0.02 && whole / thick > 0.9, "{share}");
    assert!((back / thick - 0.33).abs() < 0.05);
    // A lamp glows in front of the sky as in front of a wall.
    let (sky, wall) = (
        look(0.06, 0.0, &[], point()),
        look(0.06, 0.0, &[far], point()),
    );
    assert!(sky == wall && (0..320).any(|x| light(&sky, x, 70)[0] > 0.2));
}

/// A moving camera with TAA keeps the light of a still one, and a view that
/// settles has no pattern left in it.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_moving_camera_keeps_steady_beams_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    for temporal in [false, true] {
        let mut room = hall("medium");
        room.post = json!({"anti_aliasing":if temporal { "taa" } else { "off" }});
        let (mut sum, mut frames) = (0.0, 0.0);
        for step in 0..24 {
            room.eye[0] = -0.6 + 0.05 * step as f32;
            room.turn[1] = 0.004 * step as f32;
            let picture = draw(
                &harness,
                &room.scene(),
                &Shot {
                    time: 1.0 + step as f32 / 60.0,
                    temporal,
                    ..Shot::default()
                },
            );
            if step % 8 == 7 {
                let name = format!("moving, TAA {temporal}, step {step}");
                let [average, ..] = compare(&name, &room, &picture);
                sum += average;
                frames += 1.0;
            }
            if step == 23 {
                save(&format!("moving-{temporal}"), &picture);
            }
        }
        let average = sum / frames;
        assert!(average < 0.004, "TAA {temporal}: {average}");
    }
}

/// Without TAA nothing changes from draw to draw, and the steps leave no
/// stripes: neighbours differ no more than the light itself makes them.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn a_still_view_shows_no_bands_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    for (quality, most_off) in [("low", 0.01), ("medium", 0.006), ("high", 0.005)] {
        // Slats across the sun: a step missed would show as a stripe.
        let slats: Vec<Block> = (0..12)
            .map(|slat| Block([-9.0 + 1.6 * slat as f32, 7.0, -8.0], [0.8, 0.2, 40.0]))
            .collect();
        let mut room = hall(quality);
        room.blocks = [vec![WALL], slats].concat();
        room.lamps[0].turn = [-1.35, 1.2, 0.0];
        room.lamps[0].intensity = 3.0;
        let first = draw(&harness, &room.scene(), &smooth(1));
        assert!(first == draw(&harness, &room.scene(), &smooth(1)));
        save(&format!("slats-{quality}"), &first);
        let [average, ..] = compare(&format!("slats, {quality}"), &room, &first);
        // The second difference along a row: what a jagged step adds to the
        // picture over its own smooth change.
        let rough = |at: &dyn Fn(f32, f32) -> f32| {
            let mut sum = 0.0;
            for (x, y) in (0..20).flat_map(|x| (0..8).map(move |y| (x, y))) {
                let (x, y) = (20.0 + 14.0 * x as f32, 96.0 + 10.0 * y as f32);
                sum += (at(x - 1.0, y) + at(x + 1.0, y) - 2.0 * at(x, y)).abs();
            }
            sum / 160.0
        };
        let shown = rough(&|x, y| light(&first, x as usize, y as usize)[0]);
        let true_ = rough(&|x, y| room.reference(x, y)[0]);
        eprintln!("GPU probe: {quality}: roughness {shown:.4}, the reference's own {true_:.4}");
        assert!(average < most_off, "{quality}: {average}");
        assert!(shown < true_ + 0.002, "{quality}: {shown} over {true_}");
    }
}

/// Under water the water stands where the fog would: no light is added
/// there, and the line between them is the water's own.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn the_water_wins_under_its_line_gpu_probe() {
    let sea = |on: bool| {
        node(
            "sea",
            [0.0; 3],
            [0.0; 3],
            [1.0; 3],
            json!({"type":"water", "opacity":0.0, "underwater":on, "size":[60.0, 60.0],
                "depth":20.0, "wave_height":0.0, "underwater_distortion":0.0,
                "underwater_color":[0.0, 0.0, 0.2], "underwater_visibility":5.0}),
        )
    };
    for samples in [1, 4] {
        let harness = Harness::new(SIZE, samples);
        let look = |height: f32, on: bool, shafts: bool| {
            let mut lit = sun();
            lit.shadow = false;
            let mut room = Room::new(
                fog(json!({"light_shafts":{"enabled":shafts}})),
                &[WALL],
                &[lit],
            );
            room.eye = [0.0, height, 0.0];
            room.extra = vec![sea(on)];
            draw(&harness, &room.scene(), &smooth(samples))
        };
        // Deep: not even a pass.
        let deep = look(-4.0, true, true);
        assert!(made(&harness).is_none() && deep == look(-4.0, true, false));
        // Half under: the water's half is as without, the air's as in air.
        let half = look(0.0, true, true);
        assert!(made(&harness).is_some());
        let (dark, air) = (look(0.0, true, false), look(0.0, false, true));
        let rows = |a: &[u8], b: &[u8], rows: std::ops::Range<usize>| {
            rows.flat_map(|y| (0..SIZE[0] as usize).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let (a, b) = (light(a, x, y), light(b, x, y));
                    (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f32::max)
                })
                .fold(0.0, f32::max)
        };
        let (under, over) = (rows(&half, &dark, 95..180), rows(&half, &air, 0..85));
        let lit = around(&half, 160, 40);
        eprintln!("GPU probe: {samples}x waterline: off by {under:.4} under it, {over:.4} above; lit {lit:.3}");
        assert!(under == 0.0 && over < 0.003 && lit > 0.02);
    }
}

/// See-through things leave no depth: they get the light of the whole ray
/// to what is behind them. Two halves of one cookie colour two beams.
#[ignore = "requires GPU Vulkan adapter"]
#[test]
fn glass_and_cookies_gpu_probe() {
    let harness = Harness::new(SIZE, 1);
    let room = Room::new(fog(json!({})), &[WALL], &[point()]);
    let plain = draw(&harness, &room.scene(), &smooth(1));
    let mut scene = Room {
        extra: vec![node(
            "pane",
            [0.0, 1.5, -2.0],
            [0.0; 3],
            [8.0, 8.0, 0.1],
            json!({"type":"mesh_renderer", "geometry":{"type":"cube"}, "material":"glass",
                "tint":[1.0, 1.0, 1.0, 1.0], "cast_shadows":"off"}),
        )],
        ..room.clone()
    }
    .scene();
    let glass = scene.materials.get_mut("glass").unwrap();
    glass.alpha_mode = rot_scene::AlphaMode::Blend;
    glass.opacity = 0.5;
    let behind = draw(&harness, &scene, &smooth(1));
    let most = (0..SIZE[0] as usize * SIZE[1] as usize)
        .map(|at| (light(&plain, at, 0)[0] - light(&behind, at, 0)[0]).abs())
        .fold(0.0, f32::max);
    eprintln!("GPU probe: black glass in front changes the light by {most:.4}");
    assert!(most < 0.005);
    // Green shines through the right half of the picture alone.
    let shot = Shot {
        textures: BTreeMap::from([("quarters".to_owned(), quarters(256))]),
        ..Shot::default()
    };
    let white = |lamp: Lamp| Lamp {
        color: [1.0; 3],
        ..lamp
    };
    for (name, lamp) in [
        (
            "spot",
            white(Lamp {
                at: [0.0, 6.0, -8.0],
                turn: [-std::f32::consts::FRAC_PI_2, 0.0, 0.0],
                intensity: 16.0,
                ..spot()
            }),
        ),
        (
            "sun",
            white(Lamp {
                turn: [-std::f32::consts::FRAC_PI_2, 0.0, 0.0],
                shadow: true,
                ..sun()
            }),
        ),
    ] {
        let mut room = Room::new(
            fog(json!({"light_shafts":{"enabled":true, "strength":4.0}})),
            &[WALL],
            &[lamp],
        );
        room.eye[1] = 3.0;
        let mut scene = room.scene();
        for part in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let rot_scene::component_scene::Component::Light { cookie, .. } = &mut part.kind {
                *cookie = Some(rot_scene::LightCookie {
                    texture: "quarters".into(),
                    size: 40.0,
                });
            }
        }
        let picture = draw(&harness, &scene, &shot);
        save(&format!("cookie-{name}"), &picture);
        let [left, right] = [150, 170].map(|x| light(&picture, x, 90));
        eprintln!("GPU probe: cookie of a {name}: left {left:?}, right {right:?}");
        let (less, more) = (left[1].min(right[1]), left[1].max(right[1]));
        assert!(more > 0.03 && less < 0.3 * more, "{name}");
    }
}

/// GPU time of the pass and of every pass at 1080p, for each quality, with
/// the sun and with eight lights. The cases take turns, forwards and then
/// backwards, so that a load that comes or goes falls on all of them.
#[ignore = "benchmark: Light Shafts at 1920x1080 on a GPU"]
#[test]
fn light_shafts_cost_timing() {
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let spread = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        let at = |share: f64| {
            let last = values.len().saturating_sub(1) as f64;
            values.get((share * last) as usize).copied().unwrap_or(0.0)
        };
        [at(0.5), at(0.1), at(0.9)]
    };
    let shadowed = |lamp: Lamp| Lamp {
        shadow: true,
        ..lamp
    };
    let lamps: Vec<Lamp> = (0..8)
        .map(|index| {
            let at = [
                -7.0 + 4.6 * (index % 4) as f32,
                3.0,
                -6.0 - 6.0 * (index / 4) as f32,
            ];
            // Two spots and a point with shadows, within the sixteen tiles.
            match index {
                0 | 1 => shadowed(Lamp { at, ..spot() }),
                2 => shadowed(Lamp { at, ..point() }),
                3 | 4 => Lamp { at, ..spot() },
                _ => Lamp { at, ..point() },
            }
        })
        .collect();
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
        let mut cases = Vec::new();
        for (lights, chosen) in [
            ("sun", vec![hall("low").lamps[0]]),
            ("8 lights", lamps.clone()),
            ("sun, 8 lights", [hall("low").lamps, lamps.clone()].concat()),
        ] {
            for quality in ["off", "low", "medium", "high"] {
                let mut room = hall(if quality == "off" { "low" } else { quality });
                if quality == "off" {
                    room.fog["light_shafts"] = json!({});
                }
                room.lamps = chosen.clone();
                cases.push((format!("{lights}, {quality}"), room.scene()));
            }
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
                    draw(
                        &harness,
                        &cases[case].1,
                        &Shot {
                            time: (round * 5 + frame) as f32 / 60.0,
                            receipt: Some(receipt.clone()),
                            ..smooth(samples)
                        },
                    );
                    (harness.render.device)
                        .poll(wgpu::PollType::wait_indefinitely())
                        .unwrap();
                    // The first frames of a case make its images and maps.
                    if round == 0 || frame < 2 {
                        continue;
                    }
                    let passes = receipt.sample().passes;
                    let pass = passes.get(profiler::GpuPass::LightShafts);
                    times[case].0.push(pass.unwrap_or(0.0) / 1e3);
                    times[case].1.extend(passes.span_us.map(|us| us / 1e3));
                }
            }
        }
        for ((name, _), (pass, span)) in cases.iter().zip(times) {
            let count = pass.len();
            let ([pass, low, high], [every, first, last]) = (spread(pass), spread(span));
            eprintln!(
                "{name:>22}: pass {pass:.2} ms ({low:.2} to {high:.2}), every pass {every:.2} ms \
                 ({first:.2} to {last:.2}), {count} frames"
            );
        }
        eprintln!("load after {}", load().trim());
    }
}

/// Write a picture for a person to look at, where `ROT_SHAFTS_PROBE_DUMP`
/// names a folder.
fn save(name: &str, pixels: &[u8]) {
    let Some(folder) = std::env::var_os("ROT_SHAFTS_PROBE_DUMP") else {
        return;
    };
    let mut file = format!("P6\n{} {}\n255\n", SIZE[0], SIZE[1]).into_bytes();
    file.extend(pixels.chunks(4).flat_map(|pixel| &pixel[..3]));
    let path = std::path::Path::new(&folder).join(format!("{name}.ppm"));
    std::fs::write(path, file).unwrap();
}
