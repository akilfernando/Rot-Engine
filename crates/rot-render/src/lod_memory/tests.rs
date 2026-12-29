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
    cross_fade: bool,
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
            cross_fade: false,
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
        let levels: Vec<_> = levels
            .iter()
            .map(|(screen_height, geometry)| MeshLodLevel {
                screen_height: *screen_height,
                geometry: geometry.clone(),
            })
            .collect();
        self.levels = MeshLodRows::new(vec![
            Some(rot_scene::MeshLods {
                cross_fade: self.cross_fade,
                ..rot_scene::MeshLods::new(&levels)
            });
            self.scene.objects.len()
        ]);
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

/// The rows of the two levels while one of two groups fades: how many of
/// each shape arrive and how many leave, and the arriving cut.
fn fading(callback: &SceneCallback) -> Vec<(Option<Primitive>, bool, u32, u32)> {
    callback
        .groups
        .iter()
        .filter(|group| group.fade.is_shared())
        .map(|group| {
            let bits = group.instances[0].normal[0][3].to_bits();
            (
                group.primitive,
                group.fade.is_leaving(),
                bits & 127,
                bits >> 7 & 1,
            )
        })
        .collect()
}

const SPHERE: Option<Primitive> = Some(Primitive::Sphere);

fn cross_fading(switching: LodSwitching, ids: &[&str]) -> Rig {
    let mut rig = Rig::new(switching, ids);
    rig.cross_fade = true;
    rig.set_levels(&[(THRESHOLD, Geometry::Cube)]);
    rig
}

/// A fade draws both levels with one cut for 0.3 s of game time, then only
/// the new one, in the groups an object that never faded has.
#[test]
fn a_fade_draws_both_levels_for_its_time() {
    let mut rig = cross_fading(LodSwitching::Play, &["ball"]);
    assert_eq!(rig.at(0.22), BALL);
    let near = Vec3::Z * distance(0.221);
    let far = Vec3::Z * distance(0.178);
    assert_eq!(fading(&rig.draw(near)), []);
    // 0.3 s is 18 ticks: the first shows one tick of the change.
    for tick in 1..18 {
        let cut = (tick as f32 / 18.0 * 64.0).round() as u32;
        assert_eq!(
            fading(&rig.draw(far)),
            [(None, false, cut, 0), (SPHERE, true, cut, 1)],
            "tick {tick}"
        );
        // A frame drawn again, or a paused game, holds the fade.
        if tick == 9 {
            for _ in 0..3 {
                assert_eq!(fading(&rig.redraw(far)).len(), 2);
                assert_eq!(fading(&rig.redraw(far))[0].2, cut);
            }
        }
    }
    let after = rig.draw(far);
    assert_eq!(fading(&after), []);
    assert_eq!(shapes(&after), CUBE);

    let mut other = cross_fading(LodSwitching::Play, &["ball"]);
    let plain = other.redraw(far);
    let rows = |callback: &SceneCallback| -> Vec<u8> {
        callback
            .groups
            .iter()
            .flat_map(|group| bytemuck::cast_slice::<_, u8>(&group.instances).to_vec())
            .collect()
    };
    assert_eq!(rows(&after), rows(&plain), "nothing is left of the fade");
}

/// A fade that turns back keeps its cut and swaps its sides; a third level
/// waits for the end.
#[test]
fn a_fade_can_turn_back_and_a_third_level_waits() {
    let mut rig = cross_fading(LodSwitching::Play, &["ball"]);
    let near = Vec3::Z * distance(0.221);
    let far = Vec3::Z * distance(0.178);
    rig.draw(near);
    for _ in 0..6 {
        rig.draw(far);
    }
    assert_eq!(fading(&rig.redraw(far))[0].2, 21);
    // One tick later, on the way back: the ball arrives, with the pixels it
    // still had.
    assert_eq!(
        fading(&rig.draw(near)),
        [(SPHERE, false, 25, 1), (None, true, 25, 0)]
    );
    for _ in 0..6 {
        assert_eq!(fading(&rig.draw(near)).len(), 2);
    }
    assert_eq!(fading(&rig.draw(near)), []);
    assert_eq!(shapes(&rig.draw(near)), BALL);

    // Ball, cube, then a ball again as the third level.
    let ball = Geometry::Primitive {
        shape: Primitive::Sphere,
    };
    let mut rig = cross_fading(LodSwitching::Play, &["ball"]);
    rig.set_levels(&[(THRESHOLD, Geometry::Cube), (0.17, ball)]);
    rig.draw(near);
    rig.draw(far);
    let third = Vec3::Z * distance(0.15);
    for _ in 0..16 {
        let sides = fading(&rig.draw(third));
        let sides: Vec<_> = sides.iter().map(|row| (row.0, row.1)).collect();
        assert_eq!(sides, [(None, false), (SPHERE, true)]);
    }
    assert_eq!(
        fading(&rig.draw(third))
            .iter()
            .map(|row| (row.0, row.1))
            .collect::<Vec<_>>(),
        [(SPHERE, false), (None, true)],
        "the next fade starts when the first ends"
    );
}

/// Where a change cannot or should not fade it is made at once.
#[test]
fn a_change_that_cannot_fade_is_made_at_once() {
    let near = Vec3::Z * distance(0.221);
    let far = Vec3::Z * distance(0.178);
    let half_way = |switching| {
        let mut rig = cross_fading(switching, &["ball"]);
        rig.draw(near);
        rig.draw(far);
        rig
    };
    let whole = |callback: &SceneCallback, message: &str| {
        assert_eq!(fading(callback), [], "{message}");
        assert_eq!(shapes(callback), CUBE, "{message}");
    };
    for switching in [LodSwitching::Steady, LodSwitching::Plain] {
        let mut rig = half_way(switching);
        whole(&rig.redraw(far), "the Scene view and captures");
    }

    let mut rig = half_way(LodSwitching::Play);
    assert_eq!(fading(&rig.redraw(far)).len(), 2);
    rig.navigation.lod_switching = LodSwitching::Steady;
    whole(&rig.redraw(far), "Play stopped");

    let mut rig = half_way(LodSwitching::Play);
    rig.cross_fade = false;
    rig.set_levels(&[(THRESHOLD, Geometry::Cube)]);
    whole(&rig.draw(far), "the setting went off");

    let mut rig = half_way(LodSwitching::Play);
    rig.time += 5.0;
    whole(&rig.draw(far), "a long step");

    // Time stands still while a script moves the camera.
    let mut rig = cross_fading(LodSwitching::Play, &["ball"]);
    rig.draw(near);
    whole(&rig.redraw(far), "a paused game");

    let mut rig = half_way(LodSwitching::Play);
    rig.scene.materials.insert(
        "glass".into(),
        rot_scene::OpaqueMaterial {
            alpha_mode: rot_scene::AlphaMode::Blend,
            ..Default::default()
        },
    );
    rig.scene.objects[0].material = Some("glass".into());
    whole(&rig.draw(far), "blended");

    // Out of the view and back.
    let mut rig = half_way(LodSwitching::Play);
    rig.scene.objects[0].transform.translation[0] = 500.0;
    rig.draw(far);
    rig.scene.objects[0].transform.translation[0] = 0.0;
    whole(&rig.draw(far), "first sight again");

    // The renderer had no pipeline ready.
    let mut rig = half_way(LodSwitching::Play);
    let drawn = rig.draw(far);
    for group in &drawn.groups {
        if let crate::lod_fade::GroupFade::Arriving(refusal) = &group.fade {
            refusal.refuse();
        }
    }
    whole(&rig.draw(far), "refused");
}

/// With the setting on and nothing changing, a view draws exactly what it
/// draws with it off.
#[test]
fn the_setting_alone_changes_no_row() {
    let ids = ["a", "b", "c"];
    let mut rigs = [false, true].map(|cross_fade| {
        let mut rig = Rig::new(LodSwitching::Play, &ids);
        rig.cross_fade = cross_fade;
        rig.set_levels(&[(THRESHOLD, Geometry::Cube)]);
        for (object, z) in rig.scene.objects.iter_mut().zip([0.0, -4.0, 0.0]) {
            object.transform.translation[2] = z;
        }
        rig
    });
    let eye = Vec3::Z * distance(0.221);
    for _ in 0..3 {
        let [off, on] = rigs.each_mut().map(|rig| rig.draw(eye));
        assert_eq!(off.groups.len(), on.groups.len());
        for (off, on) in off.groups.iter().zip(&on.groups) {
            assert!(!on.fade.is_shared());
            assert_eq!((&off.key, off.primitive), (&on.key, on.primitive));
            assert_eq!(
                (off.range.clone(), off.visible_range.clone()),
                (on.range.clone(), on.visible_range.clone())
            );
            assert_eq!(
                bytemuck::cast_slice::<_, u8>(&off.instances),
                bytemuck::cast_slice::<_, u8>(&on.instances)
            );
        }
    }
}
