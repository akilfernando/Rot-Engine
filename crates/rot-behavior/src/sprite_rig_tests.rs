//! Sprites with a 2D rig in Play: clips, the Animator, Two Bone IK and
//! scripts bend them, a script's flip mirrors them and a destroyed bone
//! leaves the picture whole.
use super::*;
use glam::{DVec3, Mat4, Vec3};
use rot_assets::rig2d::{Rig2d, RigBone, RigSettings};
use rot_scene::animation_clip::{AnimationClip, AnimationPlayer};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::sprite::SpriteRenderer;
use rot_scene::timeline::TimelineKey;
use rot_scene::{sprite_rig, BindingTarget};
use serde_json::json;

const WAVE: &str = "clip-wave";

/// A strip 40 by 10 pixels: an upper arm, a forearm and a hand.
fn arm() -> Rig2d {
    let bone = |name: &str, parent: Option<&str>, from: f32, to: f32| RigBone {
        name: name.into(),
        parent: parent.map(str::to_owned),
        from: [from, 5.0],
        to: [to, 5.0],
        order: 0,
    };
    Rig2d {
        picture: [40, 10],
        rect: [0, 0, 40, 10],
        settings: RigSettings::default(),
        bones: vec![
            bone("upper", None, 0.0, 20.0),
            bone("fore", Some("upper"), 20.0, 36.0),
            bone("hand", Some("fore"), 36.0, 40.0),
        ],
        outline: Vec::new(),
        points: vec![[0.0, 0.0], [40.0, 0.0], [40.0, 10.0], [0.0, 10.0]],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        weights: vec![vec![(0, 1.0)]; 4],
    }
}

fn node(id: &str, parent: Option<&str>, at: [f32; 3], parts: Vec<Component>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        transform: Transform {
            translation: at,
            ..Transform::default()
        },
        enabled: true,
        components: (parts.into_iter().enumerate())
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

/// The arm on `hero` at (2, 0, 0), four units long, its shoulder at (0, 0).
fn scene() -> ComponentScene {
    let rig = arm();
    let sprite = SpriteRenderer {
        size: [4.0, 1.0],
        rig: Some("rig".into()),
        ..SpriteRenderer::default()
    };
    let skin = Component::Skin {
        joints: rig.bones.iter().map(|bone| bone.name.clone()).collect(),
        inverse_bind_matrices: sprite_rig::inverse_binds(&sprite, &rig),
    };
    let rests = sprite_rig::rest_transforms(&sprite, &rig);
    let mut objects = vec![node(
        "hero",
        None,
        [2.0, 0.0, 0.0],
        vec![Component::SpriteRenderer(sprite), skin],
    )];
    for (bone, rest) in rig.bones.iter().zip(rests) {
        let parent = bone.parent.as_deref().unwrap_or("hero");
        let mut object = node(&bone.name, Some(parent), [0.0; 3], Vec::new());
        object.transform = rest;
        objects.push(object);
    }
    objects.push(node("target", None, [1.5, 2.0, 0.6], Vec::new()));
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "rigged", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

fn part(scene: &mut ComponentScene, owner: &str, kind: Component) {
    let object = (scene.objects.iter_mut())
        .find(|object| object.id == owner)
        .unwrap();
    let id = format!("{owner}-{}", object.components.len());
    object.components.push(ComponentInstance {
        id,
        enabled: true,
        kind,
    });
}

fn script(scene: &mut ComponentScene, owner: &str, text: &str) {
    scene.script_files.insert(
        "driver".into(),
        ScriptFile {
            asset_id: "driver".into(),
            path: "Assets/driver.lua".into(),
            text: text.into(),
        },
    );
    part(
        scene,
        owner,
        Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: "driver".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    );
}

fn play(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let turn = |angle: f64| {
        let (sin, cos) = (angle / 2.0).sin_cos();
        [0.0, 0.0, sin, cos]
    };
    let wave = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Hips/Fore", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [turn(0.0), turn(1.5)]}
        ]
    }))
    .unwrap();
    engine.set_clips([(WAVE.to_owned(), Arc::new(Clip::decode(&wave).unwrap()))].into());
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

/// The three bones' matrices as the renderer gets them.
fn skins(runtime: &Runtime) -> Vec<Mat4> {
    let frame = runtime.draw_frame();
    let draw = frame.hierarchy().unwrap();
    let (base, count) = draw.skin_range(0);
    draw.skin_matrices()[base as usize..(base + count) as usize].to_vec()
}

/// Where the picture's right edge goes with a bone, the arm at rest ending
/// at (4, 0).
fn tip(runtime: &Runtime, bone: usize) -> Vec3 {
    skins(runtime)[bone].transform_point3(Vec3::new(5.0, 0.0, 0.0))
}

#[track_caller]
fn near(found: Vec3, expected: [f64; 2]) {
    let expected = DVec3::new(expected[0], expected[1], 0.0).as_vec3();
    assert!((found - expected).length() < 2e-3, "{found} {expected}");
}

#[test]
fn an_animation_player_on_a_bone_bends_the_picture() {
    let mut scene = scene();
    let key = |time: f32, turn: f32| TimelineKey {
        rotation: [0.0, 0.0, turn],
        ..TimelineKey::at(time, &Transform::default())
    };
    scene.animation_clips.insert(
        "clip-bend".into(),
        AnimationClip {
            duration: 1.0,
            keys: vec![key(0.0, 0.0), key(1.0, 1.2)],
            ..AnimationClip::default()
        },
    );
    part(
        &mut scene,
        "fore",
        Component::AnimationPlayer(AnimationPlayer {
            clip: "clip-bend".into(),
            ..AnimationPlayer::default()
        }),
    );
    let (mut engine, mut runtime) = play(&scene);
    near(tip(&runtime, 1), [4.0, 0.0]);
    for _ in 0..31 {
        engine.step(&mut runtime).unwrap();
    }
    // Half way: 0.6 radians about the elbow at (2, 0); the shoulder stays.
    near(
        tip(&runtime, 1),
        [2.0 + 2.0 * 0.6_f64.cos(), 2.0 * 0.6_f64.sin()],
    );
    near(tip(&runtime, 0), [4.0, 0.0]);
}

#[test]
fn the_animator_moves_bones_by_their_objects() {
    let mut scene = scene();
    let animator = serde_json::from_value(json!({"type": "animator",
        "binding": {"clip": WAVE, "looping": true, "targets": {"Hips/Fore": "fore"}}}))
    .unwrap();
    part(&mut scene, "hero", animator);
    let (mut engine, mut runtime) = play(&scene);
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let turned = tip(&runtime, 1) - Vec3::new(2.0, 0.0, 0.0);
    let angle = f64::from(turned.y).atan2(f64::from(turned.x));
    assert!((angle - 0.75).abs() < 0.04, "{angle}");
    assert!(turned.z.abs() < 1e-5);
}

#[test]
fn two_bone_ik_keeps_the_arm_in_its_picture_s_plane() {
    let mut scene = scene();
    let ik = serde_json::from_value(json!({"type": "two_bone_ik", "target": "target"})).unwrap();
    part(&mut scene, "hand", ik);
    let (mut engine, mut runtime) = play(&scene);
    for _ in 0..3 {
        // The target is off the picture's plane; the hand is where it is
        // over it, and nothing turns out of the plane.
        let world = runtime.world_matrices().unwrap();
        let hand = world[3].w_axis.truncate();
        assert!((hand - DVec3::new(1.5, 2.0, 0.0)).length() < 1e-3, "{hand}");
        for skin in skins(&runtime) {
            assert!((skin.transform_vector3(Vec3::Y) - Vec3::Z).length() < 1e-5);
            for x in [-5.0, 5.0] {
                assert!(skin.transform_point3(Vec3::new(x, 0.0, 5.0)).z.abs() < 1e-4);
            }
        }
        engine.step(&mut runtime).unwrap();
    }
}

#[test]
fn a_script_flips_the_bent_picture_and_the_bones_stay() {
    let mut scene = scene();
    scene.objects[2].transform.rotation[2] = 1.0;
    script(
        &mut scene,
        "hero",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            local sprite = host.self:component("SpriteRenderer")
            if ticks == 2 then sprite:set_flip(true, false) end
            if ticks == 4 then sprite:set_flip(false, false) end
        end }"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    let rest = skins(&runtime);
    let bones = runtime.world_matrices().unwrap()[1..4].to_vec();
    for tick in 1..=5 {
        engine.step(&mut runtime).unwrap();
        let flipped = (2..4).contains(&tick);
        for (before, now) in rest.iter().zip(skins(&runtime)) {
            for corner in [Vec3::new(5.0, 0.0, 5.0), Vec3::new(-5.0, 0.0, 2.0)] {
                let mut expected = before.transform_point3(corner);
                if flipped {
                    // About the hero's own X, which is at 2.
                    expected.x = 4.0 - expected.x;
                }
                let found = now.transform_point3(corner);
                assert!((found - expected).length() < 1e-4, "tick {tick}: {found}");
            }
        }
        assert_eq!(runtime.world_matrices().unwrap()[1..4], bones);
    }
}

#[test]
fn a_bone_destroyed_in_play_leaves_the_picture_whole() {
    let mut scene = scene();
    scene.objects[1].transform.rotation[2] = 0.5;
    scene.objects[2].transform.rotation[2] = 0.5;
    script(
        &mut scene,
        "target",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            if ticks == 2 then host.destroy(assert(host.find("fore"))) end
            if ticks == 4 then host.destroy(assert(host.find("upper"))) end
        end }"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    let upper = skins(&runtime)[0];
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    // The forearm and the hand on it move as the upper arm does.
    assert_eq!(runtime.component_scene().unwrap().objects.len(), 3);
    for skin in skins(&runtime) {
        assert!(skin.abs_diff_eq(upper, 1e-5));
    }
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    // Without a bone the picture lies as it was drawn.
    assert_eq!(runtime.component_scene().unwrap().objects.len(), 2);
    assert_eq!(skins(&runtime).len(), 3);
    near(tip(&runtime, 0), [4.0, 0.0]);
    near(tip(&runtime, 2), [4.0, 0.0]);
}
