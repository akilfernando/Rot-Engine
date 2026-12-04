//! Two Bone IK in Play: a three-bone arm reaches its target at Play start
//! and every tick, follows a target a script moved in the same tick, sits
//! on top of an Animator clip and root motion, commits only with its tick,
//! and is protected from scripts.
use super::*;
use glam::DVec3;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::BindingTarget;
use serde_json::{json, Value};

const SWING: &str = "clip-swing";

fn object(id: &str, parent: Option<&str>, translation: [f32; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

/// Walker (Animator) > rig > upper (0, 1.5, 0) > fore (0.3 along X) > hand (0.3 along X),
/// with the hand reaching for `lever` and an elbow hint behind the arm.
fn scene(ik: Value, walker: Value) -> ComponentScene {
    let mut ik_component = json!({"id": "hand-ik", "enabled": true, "type": "two_bone_ik",
        "target": "lever", "pole": "elbow-hint"});
    for (key, value) in ik.as_object().unwrap() {
        ik_component[key] = value.clone();
    }
    let objects = vec![
        object("walker", None, [0.0; 3], walker),
        object("rig", Some("walker"), [0.0; 3], json!([])),
        object("upper", Some("rig"), [0.0, 1.5, 0.0], json!([])),
        object("fore", Some("upper"), [0.3, 0.0, 0.0], json!([])),
        object("hand", Some("fore"), [0.3, 0.0, 0.0], json!([ik_component])),
        object("lever", None, [0.35, 1.2, 0.25], json!([])),
        object("elbow-hint", None, [0.3, 1.5, -1.0], json!([])),
    ];
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "two-bone-ik", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

/// A one-second clip that swings the upper arm about Z and the forearm about Y.
fn swing_clip() -> Arc<Clip> {
    let turn = |axis: [f64; 3], angle: f64| {
        let (sin, cos) = (angle / 2.0).sin_cos();
        [axis[0] * sin, axis[1] * sin, axis[2] * sin, cos]
    };
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig/Upper", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0],
             "values": [turn([0.0, 0.0, 1.0], -0.6), turn([0.0, 0.0, 1.0], 0.4), turn([0.0, 0.0, 1.0], -0.6)]},
            {"node": "Rig/Upper/Fore", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [turn([0.0, 1.0, 0.0], 0.3), turn([0.0, 1.0, 0.0], 1.2)]},
            {"node": "Rig", "property": "translation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [[0.0, 0.0, 0.0], [0.0, 0.0, 0.2]]}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

fn animator(root_motion: bool) -> Value {
    let mut animator = json!({"id": "rig-animator", "enabled": true, "type": "animator",
        "binding": {"clip": SWING, "looping": true,
            "targets": {"Rig": "rig", "Rig/Upper": "upper", "Rig/Upper/Fore": "fore"}}});
    if root_motion {
        animator["root_motion"] = json!({"node": "Rig", "target": "walker"});
    }
    json!([animator])
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips([(SWING.to_owned(), swing_clip())].into());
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

/// The committed world position, checked against the staged-pose walk.
fn position(runtime: &Runtime, id: &str) -> DVec3 {
    let world = runtime.component_world.as_ref().unwrap();
    let row = index(runtime, id);
    let committed = world.world_matrices[row].w_axis.truncate();
    let walked =
        super::two_bone_ik::staged_world(&world.local_transforms, &world.hierarchy.parents, row)
            .0
            .w_axis
            .truncate();
    assert!(
        (committed - walked).length() < 1e-9,
        "{committed} vs {walked}"
    );
    committed
}

fn pose<'a>(runtime: &'a Runtime, id: &str) -> &'a Transform {
    &runtime.component_transforms().unwrap()[index(runtime, id)]
}

fn reaches(runtime: &Runtime, what: &str) {
    let gap = (position(runtime, "hand") - position(runtime, "lever")).length();
    assert!(gap < 1e-3, "{what}: the hand is {gap} m from the lever");
}

fn with_script(mut scene: ComponentScene, owner: &str, text: &str) -> ComponentScene {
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
fn a_static_world_reaches_the_target_at_play_start_and_on_every_tick() {
    let mut engine = engine();
    let mut runtime = engine
        .reset_component(&scene(json!({}), json!([])), 0)
        .unwrap();
    assert!(!runtime.component_world.as_ref().unwrap().is_static());
    reaches(&runtime, "Play start");
    let bones = ["upper", "fore", "hand"].map(|id| pose(&runtime, id).clone());
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
        reaches(&runtime, "a still tick");
    }
    // Nothing moved, so the solve repeats to the same bits.
    for (id, before) in ["upper", "fore", "hand"].iter().zip(&bones) {
        assert_eq!(pose(&runtime, id), before, "{id}");
    }
    // The elbow bends toward the hint behind the arm (-Z).
    let elbow = position(&runtime, "fore");
    let line = position(&runtime, "lever") - position(&runtime, "upper");
    let off = elbow - position(&runtime, "upper");
    assert!((off - line * off.dot(line) / line.length_squared()).z < -0.05);

    // A lever moved by hand in Play is followed at once, and a lever out of
    // reach straightens the arm toward it.
    for (spot, reachable) in [([0.1, 1.6, 0.4], true), ([2.0, 1.5, 0.0], false)] {
        let mut patch = LiveComponentPatch::default();
        patch.transforms.insert(
            "lever".into(),
            Transform {
                translation: spot,
                ..Transform::default()
            },
        );
        engine.apply_live_patch(&mut runtime, &patch).unwrap();
        if reachable {
            reaches(&runtime, "live edit");
        } else {
            let reach = (position(&runtime, "hand") - position(&runtime, "upper")).length();
            assert!(
                (reach - 0.6).abs() < 1e-4,
                "straight, not stretched: {reach}"
            );
            let aim = (position(&runtime, "hand") - position(&runtime, "upper")).normalize();
            assert!(aim.dot(DVec3::X) > 0.999, "{aim}");
        }
    }
}

#[test]
fn the_hand_follows_a_lever_a_script_moved_in_the_same_tick() {
    let moving = with_script(
        scene(json!({}), json!([])),
        "lever",
        r#"local t = 0
        return { on_update = function(_, _, dt, host)
            t = t + dt
            host.self:set_transform({translation={0.3 + 0.1 * math.cos(t * 3), 1.3 + 0.15 * math.sin(t * 3), 0.25}, rotation={0,0,0}, scale={1,1,1}})
        end }"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&moving, 0).unwrap();
    let mut last = position(&runtime, "lever");
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        let lever = position(&runtime, "lever");
        assert!((lever - last).length() > 1e-4, "the lever moves each tick");
        last = lever;
        reaches(&runtime, "same tick as the script");
    }
}

#[test]
fn it_composes_with_an_animator_clip_and_weight_zero_is_the_clip_exactly() {
    let mut engine = engine();
    let mut solved = engine
        .reset_component(&scene(json!({}), animator(false)), 0)
        .unwrap();
    let mut idle = engine
        .reset_component(&scene(json!({"weight": 0.0}), animator(false)), 0)
        .unwrap();
    let mut plain = scene(json!({}), animator(false));
    plain.objects[4].components.clear();
    let mut clip_only = engine.reset_component(&plain, 0).unwrap();
    for tick in 0..90 {
        engine.step(&mut solved).unwrap();
        engine.step(&mut idle).unwrap();
        engine.step(&mut clip_only).unwrap();
        reaches(&solved, &format!("tick {tick}"));
        for id in ["rig", "upper", "fore", "hand"] {
            assert_eq!(pose(&idle, id), pose(&clip_only, id), "{id} at tick {tick}");
        }
        // The clip's own motion still moves the rig under the solve.
        assert_eq!(pose(&solved, "rig"), pose(&clip_only, "rig"));
    }
    assert!(pose(&solved, "upper") != pose(&clip_only, "upper"));
}

#[test]
fn it_composes_with_root_motion() {
    let mut engine = engine();
    let mut runtime = engine
        .reset_component(&scene(json!({}), animator(true)), 0)
        .unwrap();
    for tick in 0..120 {
        engine.step(&mut runtime).unwrap();
        reaches(&runtime, &format!("tick {tick}"));
    }
    // Root motion carried the walker 0.4 m in two loops; the rig stayed put.
    assert!((pose(&runtime, "walker").translation[2] - 0.4).abs() < 1e-3);
    assert!(pose(&runtime, "rig").translation[2].abs() < 1e-6);
}

#[test]
fn a_rejected_tick_changes_nothing_and_reset_restores() {
    let failing = with_script(
        scene(json!({}), json!([])),
        "lever",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            host.self:set_transform({translation={0.2, 1.2 + ticks * 0.01, 0.3}, rotation={0,0,0}, scale={1,1,1}})
            if ticks == 11 then error("abort tick") end
        end }"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&failing, 0).unwrap();
    let start = ["upper", "fore", "hand"].map(|id| pose(&runtime, id).clone());
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    reaches(&runtime, "before the error");
    let before = ["upper", "fore", "hand", "lever"].map(|id| pose(&runtime, id).clone());
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("abort tick"), "{error:?}");
    for (id, pose_before) in ["upper", "fore", "hand", "lever"].iter().zip(&before) {
        assert_eq!(pose(&runtime, id), pose_before, "{id}");
    }

    let again = engine.reset_component(&failing, 0).unwrap();
    for (id, at_start) in ["upper", "fore", "hand"].iter().zip(&start) {
        assert_eq!(pose(&again, id), at_start, "{id}");
    }
}

#[test]
fn scripts_set_the_weight_read_the_target_and_cannot_move_the_bones() {
    let weighing = with_script(
        scene(json!({}), animator(false)),
        "walker",
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            local ik = host.find("hand"):component("TwoBoneIk")
            assert(ik.target.id == "lever")
            if ticks == 1 then
                assert(ik.weight == 1)
                ik.weight = 0
                assert(ik.weight == 0)
            end
            assert(ik.weight == 0)
        end }"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&weighing, 0).unwrap();
    let mut plain = scene(json!({}), animator(false));
    plain.objects[4].components.clear();
    let mut clip_only = engine.reset_component(&plain, 0).unwrap();
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
        engine.step(&mut clip_only).unwrap();
        assert_eq!(pose(&runtime, "upper"), pose(&clip_only, "upper"));
    }

    for bone in ["upper", "fore", "hand"] {
        let writing = with_script(
            scene(json!({}), json!([])),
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
            error.message.contains("Two Bone IK bends this Transform"),
            "{bone}: {error:?}"
        );
    }
    // The weight is checked.
    let bad = with_script(
        scene(json!({}), json!([])),
        "walker",
        r#"return { on_update = function(_, _, _, host)
            host.find("hand"):component("TwoBoneIk").weight = 2
        end }"#,
    );
    let mut runtime = engine.reset_component(&bad, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("between 0 and 1"), "{error:?}");
}

/// 200 arms, each with an Animator and a Two Bone IK reaching for its own
/// lever; the median and p99 of 600 fixed ticks in milliseconds.
fn bench_arms(ik: bool) -> (f64, f64) {
    let mut objects = Vec::new();
    for index in 0..200_u16 {
        let id = |name: &str| format!("{name}-{index:03}");
        let animator = json!([{"id": id("animator"), "enabled": true, "type": "animator",
            "binding": {"clip": SWING, "looping": true,
                "targets": {"Rig": id("rig"), "Rig/Upper": id("upper"), "Rig/Upper/Fore": id("fore")}}}]);
        let rig = json!([]);
        let hand = if ik {
            json!([{"id": id("ik"), "enabled": true, "type": "two_bone_ik",
                "target": id("lever"), "pole": id("hint")}])
        } else {
            json!([])
        };
        let (x, z) = (f32::from(index % 20) * 2.0, f32::from(index / 20) * 2.0);
        objects.push(object(&id("walker"), None, [x, 0.0, z], animator));
        objects.push(object(&id("rig"), Some(&id("walker")), [0.0; 3], rig));
        objects.push(object(
            &id("upper"),
            Some(&id("rig")),
            [0.0, 1.5, 0.0],
            json!([]),
        ));
        objects.push(object(
            &id("fore"),
            Some(&id("upper")),
            [0.3, 0.0, 0.0],
            json!([]),
        ));
        objects.push(object(
            &id("hand"),
            Some(&id("fore")),
            [0.3, 0.0, 0.0],
            hand,
        ));
        objects.push(object(
            &id("lever"),
            Some(&id("walker")),
            [0.35, 1.2, 0.25],
            json!([]),
        ));
        objects.push(object(
            &id("hint"),
            Some(&id("walker")),
            [0.3, 1.5, -1.0],
            json!([]),
        ));
    }
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "two-bone-ik-bench", "objects": objects}});
    let scene = ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    if ik {
        let gap = (position(&runtime, "hand-199") - position(&runtime, "lever-199")).length();
        assert!(gap < 1e-3, "{gap}");
    }
    samples.sort_by(f64::total_cmp);
    (
        samples[samples.len() / 2],
        samples[samples.len() * 99 / 100],
    )
}

#[test]
#[ignore = "release performance benchmark: 200 Two Bone IK chains over 200 Animators"]
fn bench_200_two_bone_ik_chains() {
    let (median, p99) = bench_arms(true);
    let (base_median, base_p99) = bench_arms(false);
    println!(
        "two bone ik bench: 200 Animators with IK, tick median {median:.3} ms, p99 {p99:.3} ms; \
         without IK median {base_median:.3} ms, p99 {base_p99:.3} ms"
    );
}
