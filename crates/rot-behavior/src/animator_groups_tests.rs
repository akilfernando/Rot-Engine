//! Groups of states resolve to the flat machine Play has always run.
use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::AnimatorStateMachine;
use serde_json::{json, Value};
use std::collections::BTreeSet;

fn scene_with(machine: Value, script: Option<&str>) -> (ComponentScene, Engine) {
    let (mut scene, engine) = build_sm_scene(script, false);
    let next: AnimatorStateMachine = serde_json::from_value(machine).unwrap();
    let Component::Animator {
        state_machine: Some(machine),
        ..
    } = &mut scene.objects[0].components[0].kind
    else {
        unreachable!();
    };
    *machine = next;
    scene.validate().unwrap();
    (scene, engine)
}

fn when(op: &str, parameter: &str) -> Value {
    json!([{ "op": op, "parameter": parameter }])
}

/// Eight states on four clips. `transitions` and `groups` differ between
/// the grouped machine and its flat twin.
fn machine(transitions: Value, groups: Option<Value>) -> Value {
    let state = |name: &str, clip: &str, looping: bool, speed: f32| json!({"name": name, "clip": clip, "looping": looping, "speed": speed});
    let mut machine = json!({
        "entry_state": "Idle",
        "parameters": {
            "speed": {"type": "float", "default": 0.0},
            "armed": {"type": "bool", "default": false},
            "attack": {"type": "trigger"},
            "leap": {"type": "trigger"},
            "hurt": {"type": "trigger"}
        },
        "states": [
            state("Idle", "clip_idle", true, 1.0),
            state("Run", "clip_run", true, 1.3),
            state("Ready", "clip_idle", true, 0.7),
            state("Swing", "clip_attack", false, 1.0),
            state("Chop", "clip_dash", false, 0.6),
            state("Leap", "clip_run", false, 1.7),
            state("Slam", "clip_attack", false, 0.9),
            state("Hurt", "clip_dash", false, 1.1)
        ],
        "transitions": transitions
    });
    if let Some(groups) = groups {
        machine["groups"] = groups;
    }
    machine
}

/// Combat holds Ready, Swing, Chop and Air; Air holds Leap and Slam.
fn grouped() -> Value {
    machine(
        json!([
            {"from": "Combat", "to": "Idle", "duration": 0.2, "conditions": when("is_false", "armed")},
            {"from": "Idle", "to": "Combat", "duration": 0.15, "conditions": when("is_true", "armed")},
            {"from": "Run", "to": "Combat", "duration": 0.1, "conditions": when("is_true", "armed")},
            {"from": "Idle", "to": "Run", "duration": 0.25,
                "conditions": [{"op": "float_greater", "parameter": "speed", "value": 0.5}]},
            {"from": "Run", "to": "Idle", "duration": 0.3,
                "conditions": [{"op": "float_less", "parameter": "speed", "value": 0.5}]},
            {"from": "Combat", "to": "Air", "duration": 0.1, "conditions": when("triggered", "leap")},
            {"from": "Ready", "to": "Swing", "duration": 0.05, "conditions": when("triggered", "attack")},
            {"from": "Swing", "to": "Chop", "duration": 0.05, "conditions": when("triggered", "attack")},
            {"from": "Swing", "to": "Ready", "duration": 0.1, "has_exit_time": true, "exit_time": 0.9},
            {"from": "Chop", "to": "Combat", "duration": 0.1, "has_exit_time": true, "exit_time": 1.0},
            {"from": "Leap", "to": "Slam", "has_exit_time": true, "exit_time": 0.8},
            {"from": "Air", "to": "Ready", "duration": 0.2, "has_exit_time": true, "exit_time": 1.0},
            {"to": "Hurt", "duration": 0.05, "conditions": when("triggered", "hurt")},
            {"from": "Hurt", "to": "Idle", "duration": 0.2, "has_exit_time": true, "exit_time": 1.0}
        ]),
        Some(json!([
            {"name": "Combat", "entry": "Ready", "members": ["Ready", "Swing", "Chop", "Air"]},
            {"name": "Air", "entry": "Leap", "members": ["Leap", "Slam"], "position": [10.0, 20.0]}
        ])),
    )
}

/// The same machine as a creator writes it without groups: each state's own
/// transitions, then Air's, then Combat's, then Any State's.
fn flat_twin() -> Value {
    let disarm = |from: &str| json!({"from": from, "to": "Idle", "duration": 0.2, "conditions": when("is_false", "armed")});
    let leap = |from: &str| json!({"from": from, "to": "Leap", "duration": 0.1, "conditions": when("triggered", "leap")});
    let land = |from: &str| json!({"from": from, "to": "Ready", "duration": 0.2, "has_exit_time": true, "exit_time": 1.0});
    machine(
        json!([
            {"from": "Idle", "to": "Ready", "duration": 0.15, "conditions": when("is_true", "armed")},
            {"from": "Idle", "to": "Run", "duration": 0.25,
                "conditions": [{"op": "float_greater", "parameter": "speed", "value": 0.5}]},
            {"from": "Run", "to": "Ready", "duration": 0.1, "conditions": when("is_true", "armed")},
            {"from": "Run", "to": "Idle", "duration": 0.3,
                "conditions": [{"op": "float_less", "parameter": "speed", "value": 0.5}]},
            {"from": "Ready", "to": "Swing", "duration": 0.05, "conditions": when("triggered", "attack")},
            disarm("Ready"), leap("Ready"),
            {"from": "Swing", "to": "Chop", "duration": 0.05, "conditions": when("triggered", "attack")},
            {"from": "Swing", "to": "Ready", "duration": 0.1, "has_exit_time": true, "exit_time": 0.9},
            disarm("Swing"), leap("Swing"),
            {"from": "Chop", "to": "Ready", "duration": 0.1, "has_exit_time": true, "exit_time": 1.0},
            disarm("Chop"), leap("Chop"),
            {"from": "Leap", "to": "Slam", "has_exit_time": true, "exit_time": 0.8},
            land("Leap"), disarm("Leap"),
            land("Slam"), disarm("Slam"), leap("Slam"),
            {"to": "Hurt", "duration": 0.05, "conditions": when("triggered", "hurt")},
            {"from": "Hurt", "to": "Idle", "duration": 0.2, "has_exit_time": true, "exit_time": 1.0}
        ]),
        None,
    )
}

/// The same inputs for both machines, from a fixed sequence.
fn inputs(tick: u32, seed: &mut u32) -> LiveComponentPatch {
    let component_id = || "rig-anim".to_owned();
    let mut patch = LiveComponentPatch::default();
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let roll = *seed >> 24;
    if tick.is_multiple_of(45) {
        patch.animator_params.push(LiveAnimatorParamPatch::SetBool {
            component_id: component_id(),
            parameter: "armed".into(),
            value: !roll.is_multiple_of(4),
        });
        patch
            .animator_params
            .push(LiveAnimatorParamPatch::SetFloat {
                component_id: component_id(),
                parameter: "speed".into(),
                value: (roll % 8) as f32 / 7.0,
            });
    }
    for (chance, parameter) in [(40, "attack"), (52, "leap"), (56, "hurt")] {
        if roll < chance && roll >= chance - 12 {
            patch
                .animator_params
                .push(LiveAnimatorParamPatch::FireTrigger {
                    component_id: component_id(),
                    parameter: parameter.into(),
                });
            break;
        }
    }
    patch
}

type Tick = (Vec<u32>, AnimatorRuntimeSnapshot);

fn play(machine: Value) -> (Vec<Tick>, BTreeSet<String>) {
    let (scene, mut engine) = scene_with(machine, None);
    engine.limits.fixed_dt = 1.0 / 60.0;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seed = 7;
    let mut seen = BTreeSet::new();
    let ticks = (0..600)
        .map(|tick| {
            engine
                .apply_live_patch(&mut runtime, &inputs(tick, &mut seed))
                .unwrap();
            engine.step(&mut runtime).unwrap();
            let snapshot = runtime.animator_snapshots().remove(0);
            seen.insert(snapshot.current_state.clone());
            let pose = runtime
                .component_transforms()
                .unwrap()
                .iter()
                .flat_map(|t| [t.translation, t.rotation, t.scale].concat())
                .map(f32::to_bits)
                .collect();
            (pose, snapshot)
        })
        .collect();
    (ticks, seen)
}

#[test]
fn a_grouped_machine_poses_as_its_flat_twin_for_600_ticks() {
    let (grouped, seen) = play(grouped());
    let (flat, _) = play(flat_twin());
    assert_eq!(seen.len(), 8, "the run visits every state: {seen:?}");
    for (tick, (grouped, flat)) in grouped.iter().zip(&flat).enumerate() {
        assert_eq!(grouped, flat, "tick {tick}");
    }
    assert_eq!(grouped.len(), 600);
}

#[test]
fn lua_names_a_grouped_state_as_before_and_a_group_is_not_a_state() {
    let script = r#"
        local tick = 0
        return {
            on_update = function(t, p, dt, host)
                tick = tick + 1
                local anim = host.find("rig"):component("Animator")
                if tick == 1 then
                    anim:set_bool("armed", true)
                    anim:play("Slam", 0.25)
                    assert(anim.current_state == "Slam")
                    assert(anim:state_weight("Slam") == 0)
                    local ok, why = pcall(function() anim:play("Combat") end)
                    assert(not ok and string.find(tostring(why), "has no state", 1, true))
                end
                if tick == 2 then
                    assert(anim.state == "Slam")
                    anim:play("Idle")
                end
            end
        }"#;
    let (scene, mut engine) = scene_with(grouped(), Some(script));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Slam");
    engine.step(&mut runtime).unwrap();
    // Armed is set, so Idle enters Combat at its entry on the next tick.
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Ready");
}
