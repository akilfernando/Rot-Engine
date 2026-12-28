//! Look At in Play: a head on a neck turns onto its target within the
//! limits at its speed, shares the turn with the neck, keeps a nodding clip
//! visible, never flips behind, shows the clip exactly with no target or
//! weight 0, is protected from scripts, and comes back exactly from a save.
use super::*;
use glam::{DQuat, DVec3};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::BindingTarget;
use rot_support::save_data::SaveStore;
use serde_json::{json, Value};

const NOD: &str = "clip-nod";
const TICK_DEGREES: f64 = 240.0 / 60.0;

fn object(id: &str, parent: Option<&str>, translation: [f64; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

/// walker > neck (0, 1.5, 0) > head (0.2 up, Look At), and two balls.
pub(super) fn scene(look: Value, walker: Value, ball: [f64; 3]) -> ComponentScene {
    let mut component = json!({"id": "head-look", "enabled": true, "type": "look_at",
        "target": "ball"});
    for (key, value) in look.as_object().unwrap() {
        component[key] = value.clone();
    }
    let objects = vec![
        object("walker", None, [0.0; 3], walker),
        object("neck", Some("walker"), [0.0, 1.5, 0.0], json!([])),
        object("head", Some("neck"), [0.0, 0.2, 0.0], json!([component])),
        object("ball", None, ball, json!([])),
        object("ball-2", None, [-1.0, 1.7, 2.0], json!([])),
    ];
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "look-at", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

/// A one-second clip that nods the head about X, down and up.
fn nod_clip() -> Arc<Clip> {
    let turn = |angle: f64| {
        let (sin, cos) = (angle / 2.0).sin_cos();
        [sin, 0.0, 0.0, cos]
    };
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Neck/Head", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0], "values": [turn(-0.3), turn(0.3), turn(-0.3)]}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

fn nodding() -> Value {
    json!([{"id": "nod-animator", "enabled": true, "type": "animator",
        "binding": {"clip": NOD, "looping": true, "targets": {"Neck/Head": "head"}}}])
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips([(NOD.to_owned(), nod_clip())].into());
    engine
}

fn index(runtime: &Runtime, id: &str) -> usize {
    runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap()
}

fn world(runtime: &Runtime, id: &str) -> (DVec3, DQuat) {
    let world = runtime.component_world.as_ref().unwrap();
    let (matrix, rotation) = super::two_bone_ik::staged_world(
        &world.local_transforms,
        &world.hierarchy.parents,
        index(runtime, id),
    );
    (matrix.w_axis.truncate(), rotation)
}

pub(super) fn facing(runtime: &Runtime) -> DVec3 {
    world(runtime, "head").1 * DVec3::Z
}

/// Radians between the head's forward axis and the line to `ball`.
fn off_target(runtime: &Runtime, ball: &str) -> f64 {
    let to = world(runtime, ball).0 - world(runtime, "head").0;
    facing(runtime).angle_between(to)
}

/// Left-right and up-down of a world direction, in degrees.
fn heading(direction: DVec3) -> (f64, f64) {
    (
        direction.x.atan2(direction.z).to_degrees(),
        direction
            .y
            .atan2(direction.x.hypot(direction.z))
            .to_degrees(),
    )
}

pub(super) fn pose<'a>(runtime: &'a Runtime, id: &str) -> &'a Transform {
    &runtime.component_transforms().unwrap()[index(runtime, id)]
}

pub(super) fn with_script(mut scene: ComponentScene, owner: &str, text: &str) -> ComponentScene {
    scene.script_files.insert(
        "driver".into(),
        ScriptFile {
            asset_id: "driver".into(),
            path: "Assets/driver.lua".into(),
            text: text.into(),
        },
    );
    let object = scene
        .objects
        .iter_mut()
        .find(|object| object.id == owner)
        .unwrap();
    object.components.push(ComponentInstance {
        id: "driver-script".into(),
        enabled: true,
        kind: Component::Script {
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
    });
    scene
}

#[test]
fn the_head_turns_onto_a_target_inside_the_limits_no_faster_than_its_speed() {
    let mut engine = engine();
    let mut runtime = engine
        .reset_component(&scene(json!({}), json!([]), [1.0, 2.0, 2.0]), 0)
        .unwrap();
    assert!(!runtime.component_world.as_ref().unwrap().is_static());
    // Play starts from the animated pose.
    assert!(facing(&runtime).angle_between(DVec3::Z) < 1e-9);
    let mut last = facing(&runtime);
    let mut ticks = 0;
    while off_target(&runtime, "ball") > 1e-5 {
        engine.step(&mut runtime).unwrap();
        let turned = last.angle_between(facing(&runtime)).to_degrees();
        assert!(
            turned <= TICK_DEGREES + 1e-6,
            "tick {ticks}: {turned} degrees"
        );
        last = facing(&runtime);
        ticks += 1;
        assert!(ticks < 60, "{} rad off", off_target(&runtime, "ball"));
    }
    // About 27 degrees at 4 a tick: more than six ticks.
    assert!(ticks >= 7, "{ticks}");
    let settled = pose(&runtime, "head").clone();
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(
            pose(&runtime, "head"),
            &settled,
            "a still target keeps the same bits"
        );
    }
}

#[test]
fn past_the_limits_the_head_holds_at_the_limit() {
    let mut engine = engine();
    for (ball, wanted) in [
        ([-5.0, 1.7, 0.5], (-70.0, 0.0)),
        ([0.0, 9.0, 1.0], (0.0, 40.0)),
        ([0.0, -9.0, 1.0], (0.0, -40.0)),
    ] {
        let mut runtime = engine
            .reset_component(&scene(json!({}), json!([]), ball), 0)
            .unwrap();
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        let (left_right, up_down) = heading(facing(&runtime));
        assert!(
            (left_right - wanted.0).abs() < 1e-3 && (up_down - wanted.1).abs() < 1e-3,
            "{ball:?}: {left_right} {up_down}"
        );
    }
}

#[test]
fn a_nodding_clip_still_shows_on_target_and_at_the_limit() {
    let mut engine = engine();
    let instant = json!({"speed": 100000.0});
    let mut on = engine
        .reset_component(&scene(instant.clone(), nodding(), [0.6, 1.9, 2.0]), 0)
        .unwrap();
    let mut far = engine
        .reset_component(&scene(instant, nodding(), [-6.0, 1.7, 0.3]), 0)
        .unwrap();
    let mut plain = scene(json!({}), nodding(), [0.0; 3]);
    plain.objects[2]
        .components
        .retain(|c| !matches!(c.kind, Component::LookAt(_)));
    let mut clip = engine.reset_component(&plain, 0).unwrap();
    let mut seen = Vec::new();
    for tick in 0..60 {
        for runtime in [&mut on, &mut far, &mut clip] {
            engine.step(runtime).unwrap();
        }
        assert!(off_target(&on, "ball") < 1e-5, "tick {tick}");
        // Beyond the limit the head stays turned 70 degrees left of the
        // clip's pose, measured in the clip's own frame, so the nod moves it.
        let frame = world(&clip, "head").1;
        let (left_right, _) = heading(frame.inverse() * facing(&far));
        assert!(
            (left_right + 70.0).abs() < 1e-3,
            "tick {tick}: {left_right}"
        );
        seen.push(facing(&far));
    }
    let spread = seen
        .iter()
        .map(|facing| facing.angle_between(seen[0]))
        .fold(0.0, f64::max);
    assert!(spread > 0.1, "the nod shows: {spread}");
}

#[test]
fn the_neck_takes_its_share_of_the_turn() {
    let mut engine = engine();
    let look = json!({"speed": 100000.0, "parent_share": 0.4});
    // At head height, so the neck turns about the line through the head.
    let mut runtime = engine
        .reset_component(&scene(look, json!([]), [1.5, 1.7, 2.0]), 0)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(off_target(&runtime, "ball") < 1e-5);
    let whole = 1.5f64.atan2(2.0);
    let neck = world(&runtime, "neck").1;
    assert!((neck.angle_between(DQuat::IDENTITY) - 0.4 * whole).abs() < 1e-5);
    let head = super::two_bone_ik::rotation_of(pose(&runtime, "head"));
    assert!((head.angle_between(DQuat::IDENTITY) - 0.6 * whole).abs() < 1e-5);
}

#[test]
fn no_target_or_weight_zero_shows_the_clip_exactly() {
    let mut engine = engine();
    let ball = [0.6, 1.9, 2.0];
    let mut weightless = engine
        .reset_component(&scene(json!({"weight": 0.0}), nodding(), ball), 0)
        .unwrap();
    let mut aimless = engine
        .reset_component(&scene(json!({"target": null}), nodding(), ball), 0)
        .unwrap();
    // A script clears the target after the head has turned.
    let cleared = with_script(
        scene(json!({}), nodding(), ball),
        "walker",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            if ticks == 20 then host.find("head"):component("LookAt").target = nil end
        end }"#,
    );
    let mut cleared = engine.reset_component(&cleared, 0).unwrap();
    let mut plain = scene(json!({}), nodding(), ball);
    plain.objects[2].components.clear();
    let mut clip = engine.reset_component(&plain, 0).unwrap();
    let mut back = None;
    for tick in 0..90 {
        for runtime in [&mut weightless, &mut aimless, &mut cleared, &mut clip] {
            engine.step(runtime).unwrap();
        }
        for id in ["neck", "head"] {
            assert_eq!(pose(&weightless, id), pose(&clip, id), "{id} at {tick}");
            assert_eq!(pose(&aimless, id), pose(&clip, id), "{id} at {tick}");
        }
        if tick == 18 {
            assert!(pose(&cleared, "head") != pose(&clip, "head"));
        }
        if back.is_none() && tick > 20 && pose(&cleared, "head") == pose(&clip, "head") {
            back = Some(tick);
        }
    }
    // It went back at its speed, then shows the clip to the bit.
    let back = back.expect("back on the clip");
    assert!(back > 21, "{back}");
    assert_eq!(pose(&cleared, "head"), pose(&clip, "head"));
}

#[test]
fn a_target_behind_the_head_does_not_flip_sides() {
    let swinging = with_script(
        scene(json!({}), json!([]), [-5.0, 1.7, 0.5]),
        "ball",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            if ticks > 40 then
                local across = (ticks % 2 == 0) and 0.001 or -0.001
                host.self:set_transform({translation={across, 1.7, -3}, rotation={0,0,0}, scale={1,1,1}})
            end
        end }"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&swinging, 0).unwrap();
    for tick in 0..100 {
        engine.step(&mut runtime).unwrap();
        if tick >= 30 {
            let (left_right, _) = heading(facing(&runtime));
            assert!(
                (left_right + 70.0).abs() < 1e-3,
                "tick {tick}: {left_right}"
            );
        }
    }
}

#[test]
fn a_target_at_the_head_holds_the_last_turn() {
    let mut engine = engine();
    let mut runtime = engine
        .reset_component(&scene(json!({}), json!([]), [1.0, 1.7, 2.0]), 0)
        .unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let turned = facing(&runtime);
    let mut patch = LiveComponentPatch::default();
    patch.transforms.insert(
        "ball".into(),
        Transform {
            translation: [0.0, 1.7, 0.0],
            ..Transform::default()
        },
    );
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    for tick in 0..10 {
        engine.step(&mut runtime).unwrap();
        let moved = facing(&runtime).angle_between(turned);
        assert!(
            moved < 1e-9,
            "tick {tick}: {moved} {:?}",
            world(&runtime, "ball").0
        );
    }
}

#[test]
fn scripts_set_the_weight_and_target_and_cannot_move_the_head_or_neck() {
    let steering = with_script(
        scene(json!({"speed": 100000.0}), json!([]), [1.0, 1.7, 2.0]),
        "walker",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            local look = host.find("head"):component("LookAt")
            if ticks == 1 then
                assert(look.target.id == "ball")
                assert(look.weight == 1)
                look.target = "ball-2"
                look.weight = 0.5
                assert(look.target.id == "ball-2" and look.weight == 0.5)
            end
            assert(look.target.id == "ball-2" and look.weight == 0.5)
        end }"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&steering, 0).unwrap();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    // Half of the way toward the second ball, at (-1, 1.7, 2).
    let (left_right, _) = heading(facing(&runtime));
    let half = (-1.0f64).atan2(2.0).to_degrees() / 2.0;
    assert!((left_right - half).abs() < 1e-3, "{left_right} vs {half}");

    for (bone, share) in [("head", 0.0), ("neck", 0.5)] {
        let writing = with_script(
            scene(json!({"parent_share": share}), json!([]), [1.0, 1.7, 2.0]),
            "walker",
            &format!(
                r#"return {{ on_update = function(_, _, _, host)
                    host.find("{bone}"):set_transform({{translation={{0,2,0}},rotation={{0,0,0}},scale={{1,1,1}}}})
                end }}"#
            ),
        );
        let mut runtime = engine.reset_component(&writing, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(
            error.message.contains("Look At turns this Transform"),
            "{bone}: {error:?}"
        );
    }
    for (value, message) in [
        ("look.weight = 2", "between 0 and 1"),
        ("look.target = host.find('head')", "cannot be the bone"),
        ("look.target = 'nowhere'", "not in this scene"),
        ("look.target = 3", "an Object, an object ID or nil"),
    ] {
        let bad = with_script(
            scene(json!({}), json!([]), [1.0, 1.7, 2.0]),
            "walker",
            &format!(
                r#"return {{ on_update = function(_, _, _, host)
                    local look = host.find("head"):component("LookAt")
                    {value}
                end }}"#
            ),
        );
        let mut runtime = engine.reset_component(&bad, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{value}: {error:?}");
    }
}

fn saving_game(scene: &ComponentScene, store: &SaveStore) -> (Engine, Runtime) {
    let mut engine = engine();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

/// Saved mid-turn with a script's target and weight, changed, and
/// restored: the head carries on exactly as it did after the save.
#[test]
fn a_save_keeps_the_turn_target_and_weight_and_a_restore_carries_on_exactly() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Looks").unwrap();
    let game = with_script(
        scene(json!({"speed": 60.0}), json!([]), [3.0, 1.7, 1.0]),
        "walker",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            local look = host.find("head"):component("LookAt")
            if ticks == 2 then look.target = "ball-2"; look.weight = 0.8 end
            if ticks == 10 then host.save.objects("pose", { host.self }) end
            if ticks == 20 then look.target = nil; look.weight = 0.3 end
            if ticks == 24 then assert(host.save.restore("pose")) end
        end }"#,
    );
    let (mut engine, mut runtime) = saving_game(&game, &store);
    let mut heads = Vec::new();
    for _ in 0..36 {
        engine.step(&mut runtime).unwrap();
        heads.push(pose(&runtime, "head").clone());
    }
    // Ticks 10..19 turned toward the second ball; 24.. turn the same way.
    for offset in 0..10 {
        assert_eq!(
            heads[23 + offset],
            heads[9 + offset],
            "tick {}",
            24 + offset
        );
    }
    assert!(heads[9] != heads[14], "still turning when saved");
    assert!(runtime.flush_saves().is_empty());
    let saved = &store.load("default").unwrap().data["pose"]["objects"][0]["look_at"]["head-look"];
    assert_eq!(saved["target"], json!("ball-2"));
    assert!(
        (saved["weight"].as_f64().unwrap() - 0.8).abs() < 1e-6,
        "{saved}"
    );
    assert!(saved["aim"][0].as_f64().unwrap() < 0.0, "{saved}");
}
