use super::*;
use crate::{camera_presentation::scene_packet, SceneCallback};
use rot_scene::{
    component_scene::{Geometry, MeshLodLevel},
    MeshLodRows, Object, Primitive, Scene,
};
use std::{collections::BTreeMap, time::Instant};

/// The Screen Height below which the balls below become cubes.
const THRESHOLD: f32 = 0.2;

/// How far away a ball of radius 0.5 covers `height` of a 90° view.
fn distance(height: f32) -> f32 {
    0.5 / height + 0.5
}

/// Balls that turn into cubes, drawn by a view that keeps drawing.
struct Rig {
    context: egui::Context,
    scene: Scene,
    levels: MeshLodRows,
    navigation: NavigationOptions,
    time: f32,
    camera: u64,
    place: Place,
}

impl Rig {
    fn new(switching: LodSwitching, ids: &[&str]) -> Self {
        let mut scene = Scene::empty("lod-memory");
        scene.objects = ids
            .iter()
            .map(|id| {
                let mut object = Object::cube(*id, None);
                object.primitive = Some(Primitive::Sphere);
                object
            })
            .collect();
        let mut rig = Self {
            context: egui::Context::default(),
            scene,
            levels: MeshLodRows::default(),
            navigation: NavigationOptions {
                view_key: ViewKey::Game,
                lod_switching: switching,
                ..Default::default()
            },
            time: 0.0,
            camera: 1,
            place: Place::Main,
        };
        rig.set_levels(&[(THRESHOLD, Geometry::Cube)]);
        rig
    }

    fn set_levels(&mut self, levels: &[(f32, Geometry)]) {
        let levels: Arc<[MeshLodLevel]> = levels
            .iter()
            .map(|(screen_height, geometry)| MeshLodLevel {
                screen_height: *screen_height,
                geometry: geometry.clone(),
            })
            .collect();
        self.levels = MeshLodRows::new(vec![Some(levels); self.scene.objects.len()]);
    }

    /// One frame from `eye` along -Z, one 60 Hz tick after the last.
    fn draw(&mut self, eye: Vec3) -> SceneCallback {
        self.time += MOTION_BLUR_TICK_SECONDS;
        self.redraw(eye)
    }

    /// One frame at the same game time.
    fn redraw(&mut self, eye: Vec3) -> SceneCallback {
        let mut callback = None;
        self.context
            .clone()
            .run_pass(egui::RawInput::default(), |context| {
                callback = Some(self.packet(context, eye));
            })
            .drop_without_applying_deltas();
        callback.unwrap()
    }

    fn packet(&self, context: &egui::Context, eye: Vec3) -> SceneCallback {
        let projection = Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1., 0.1, 1000.);
        let view = Mat4::look_to_rh(eye, Vec3::NEG_Z, Vec3::Y);
        scene_packet(
            DrawScene {
                lod_rows: Some(&self.levels),
                shader_time: self.time,
                camera_key: self.camera,
                lod_place: self.place,
                ..DrawScene::from(&self.scene)
            },
            &BTreeMap::new(),
            &BTreeMap::new(),
            &self.navigation,
            context,
            egui::vec2(64., 64.),
            (view, projection, projection),
            eye.extend(1.).to_array(),
            Instant::now(),
        )
    }

    /// The balls and cubes drawn when a ball at the origin covers `height`.
    fn at(&mut self, height: f32) -> [usize; 2] {
        let eye = Vec3::Z * distance(height);
        shapes(&self.draw(eye))
    }

    fn remembered(&self) -> usize {
        slots(&self.context)
            .lock()
            .unwrap()
            .iter()
            .map(|slot| slot.rows.len())
            .sum()
    }
}

fn shapes(callback: &SceneCallback) -> [usize; 2] {
    let count = |primitive| {
        callback
            .groups
            .iter()
            .filter(|group| group.primitive == primitive)
            .map(|group| group.visible_range.len())
            .sum()
    };
    [count(Some(Primitive::Sphere)), count(None)]
}

const BALL: [usize; 2] = [1, 0];
const CUBE: [usize; 2] = [0, 1];

/// A camera swaying across the threshold inside the margin changes nothing,
/// from either side; without a memory the same path flickers.
#[test]
fn a_level_holds_while_the_camera_sways_inside_the_margin() {
    let sway = [0.205, 0.195, 0.183, 0.197, 0.203, 0.184, 0.215, 0.196];
    for switching in [LodSwitching::Steady, LodSwitching::Play] {
        let mut rig = Rig::new(switching, &["ball"]);
        assert_eq!(rig.at(0.23), BALL);
        for height in sway {
            assert_eq!(rig.at(height), BALL, "{height} from the near side");
        }
        assert_eq!(rig.at(0.179), CUBE, "past the margin");
        for height in sway {
            assert_eq!(rig.at(height), CUBE, "{height} from the far side");
        }
        assert_eq!(rig.at(0.221), BALL, "past the margin again");
    }
    let mut rig = Rig::new(LodSwitching::Plain, &["ball"]);
    let shown = sway.map(|height| rig.at(height));
    assert!(shown.contains(&BALL) && shown.contains(&CUBE));
    assert_eq!(rig.remembered(), 0);
}

/// Two cameras at one spot show different levels when they came from
/// different sides, in split screen and in render textures.
#[test]
fn two_cameras_hold_different_levels() {
    for places in [
        [Place::Region(1), Place::Region(2)],
        [Place::Main, Place::Texture(1)],
    ] {
        let mut rig = Rig::new(LodSwitching::Play, &["ball"]);
        let mut both = |heights: [f32; 2]| {
            rig.time += MOTION_BLUR_TICK_SECONDS;
            let mut shown = [[0; 2]; 2];
            rig.context
                .clone()
                .run_pass(egui::RawInput::default(), |context| {
                    for index in 0..2 {
                        rig.place = places[index];
                        rig.camera = index as u64;
                        let eye = Vec3::Z * distance(heights[index]);
                        shown[index] = shapes(&rig.packet(context, eye));
                    }
                })
                .drop_without_applying_deltas();
            shown
        };
        assert_eq!(both([0.22, 0.18]), [BALL, CUBE], "each its own level");
        for _ in 0..3 {
            assert_eq!(both([0.2, 0.2]), [BALL, CUBE], "at the same spot");
        }
        assert_eq!(rig.remembered(), 2);
    }
}

/// Everything that makes the last frame a poor guide takes the level for the
/// height at once.
#[test]
fn a_cut_a_jump_or_a_new_bias_takes_the_right_level_at_once() {
    // Shows the ball, then the height that keeps it only by memory.
    let settled = || {
        let mut rig = Rig::new(LodSwitching::Play, &["ball"]);
        rig.at(0.22);
        assert_eq!(rig.at(0.19), BALL, "held by the margin");
        rig
    };
    let eye = Vec3::Z * distance(0.19);

    let mut rig = settled();
    rig.time = 0.0;
    assert_eq!(rig.at(0.19), CUBE, "Play started again");

    let mut rig = settled();
    rig.time += 1.0;
    assert_eq!(rig.at(0.19), CUBE, "a long step of game time");

    let mut rig = settled();
    rig.navigation.quality.lod_bias = rot_scene::quality::LodBias::new(1.01).unwrap();
    assert_eq!(rig.at(0.19), CUBE, "another quality");

    let mut rig = settled();
    rig.navigation.view_content_epoch += 1;
    assert_eq!(rig.at(0.19), CUBE, "other content");

    let mut rig = settled();
    rig.scene.id = "another-scene".into();
    assert_eq!(rig.at(0.19), CUBE, "another scene");

    let mut rig = settled();
    rig.set_levels(&[(THRESHOLD, Geometry::Cube), (0.01, Geometry::Cube)]);
    assert_eq!(rig.at(0.19), CUBE, "another set of levels");

    // The camera and the ball move together: only the eye's jump shows.
    let mut rig = settled();
    rig.scene.objects[0].transform.translation[0] = 40.0;
    assert_eq!(shapes(&rig.draw(eye + Vec3::X * 40.0)), CUBE, "teleport");

    // The ball jumps across the view at the same height on screen.
    let mut rig = settled();
    rig.scene.objects[0].transform.translation[0] = 1.5;
    assert_eq!(shapes(&rig.draw(eye)), CUBE, "the object jumped");

    // Another camera is a cut, unless it starts where the last one was.
    let mut rig = settled();
    rig.camera = 2;
    assert_eq!(shapes(&rig.draw(eye + Vec3::X * 0.5)), CUBE, "cut");
    let mut rig = settled();
    rig.camera = 2;
    assert_eq!(shapes(&rig.draw(eye + Vec3::X * 0.1)), BALL, "blend");

    // The view was not drawn for a pass.
    let mut rig = settled();
    rig.context
        .run_pass(egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();
    rig.context
        .run_pass(egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();
    assert_eq!(rig.at(0.19), CUBE, "first sight of the view");
}

/// A view remembers only what it drew last, so objects that leave it, are
/// hidden or destroyed come back at first sight, and the memory stays small.
#[test]
fn the_memory_holds_only_what_was_drawn_last() {
    let mut rig = Rig::new(LodSwitching::Play, &["a", "b", "c"]);
    let near = Vec3::Z * distance(0.22);
    let edge = Vec3::Z * distance(0.19);
    for (object, x) in rig.scene.objects.iter_mut().zip([0.0, 0.6, -0.6]) {
        object.transform.translation[0] = x;
    }
    rig.draw(near);
    assert_eq!(shapes(&rig.draw(edge)), [3, 0]);
    assert_eq!(rig.remembered(), 3);

    // The rows' order may change without mixing objects up.
    rig.scene.objects[1].transform.translation[2] = 0.3;
    rig.draw(near);
    rig.scene.objects.reverse();
    assert_eq!(shapes(&rig.draw(edge)), [3, 0]);
    rig.scene.objects.reverse();

    // "b" leaves the view for a frame.
    rig.scene.objects[1].transform.translation = [0.6, 0.0, 500.0];
    assert_eq!(shapes(&rig.draw(edge)), [2, 0]);
    assert_eq!(rig.remembered(), 2, "culled");
    rig.scene.objects[1].transform.translation = [0.6, 0.0, 0.0];
    assert_eq!(shapes(&rig.draw(edge)), [2, 1], "first sight again");

    rig.scene.objects.truncate(1);
    rig.draw(edge);
    assert_eq!(rig.remembered(), 1, "destroyed");

    // A split-screen camera that stops drawing leaves nothing behind.
    rig.place = Place::Region(7);
    rig.draw(edge);
    rig.draw(edge);
    let slots = slots(&rig.context);
    assert_eq!(slots.lock().unwrap().len(), 1);

    rig.levels = MeshLodRows::default();
    rig.draw(edge);
    rig.draw(edge);
    assert!(
        rig.remembered() <= 1,
        "a scene without levels asks for nothing"
    );
}

/// An object that casts from outside the view keeps its level too, so its
/// shadow does not flicker.
#[test]
fn an_off_screen_caster_keeps_its_level() {
    let mut rig = Rig::new(LodSwitching::Play, &["ball"]);
    let mut sun = rot_scene::Light::directional(None);
    if let rot_scene::LightKind::Directional { shadow } = &mut sun.kind {
        shadow.enabled = true;
    }
    rig.scene.lighting = rot_scene::Lighting::Authored {
        ambient: Default::default(),
        lights: BTreeMap::from([("sun".into(), sun)]),
    };
    rig.scene.objects[0].transform.translation[0] = 60.0;
    // The view's levels reach far beyond its edge.
    let casts = |callback: &SceneCallback| {
        assert_eq!(shapes(callback), [0, 0], "off screen");
        callback
            .groups
            .iter()
            .map(|group| (group.primitive, group.instances.len()))
            .collect::<Vec<_>>()
    };
    let ball = vec![(Some(Primitive::Sphere), 1)];
    let cube = vec![(None, 1)];
    let near = Vec3::Z * distance(0.22);
    let edge = Vec3::Z * distance(0.19);
    let far = Vec3::Z * distance(0.17);
    assert_eq!(casts(&rig.draw(near)), ball);
    assert_eq!(casts(&rig.draw(edge)), ball);
    assert_eq!(casts(&rig.draw(far)), cube);
    assert_eq!(casts(&rig.draw(edge)), cube);
}
