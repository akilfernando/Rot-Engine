//! Typed commands: a handler gets its words at the start of the next tick,
//! `help` lists the commands, an unknown or refused line gives a message,
//! and a recorded run replays a command at the same tick with the same result.
use super::*;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::input::{ActionFrame, ActionValue, COMMANDS_ID};
use rot_scene::BindingTarget;
use serde_json::json;

const MOVER: &str = r#"
local speed = 0
return {
    on_start = function(_, _, host)
        host.commands.add("speed", "Set how fast the mover goes", function(words, h)
            speed = tonumber(words[1]) or 0
            h.log("speed " .. tostring(speed) .. " from " .. #words .. " words")
        end)
        host.commands.add("echo", "", function(words)
            host.log(table.concat(words, "|"))
        end)
    end,
    on_update = function(t, _, dt)
        t.translation[1] = t.translation[1] + speed * dt
    end,
}
"#;

fn scene() -> ComponentScene {
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "commands", "objects": [
            {"id": "mover", "name": "mover", "enabled": true, "parent": null,
             "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]},
             "components": []}]}});
    let mut scene =
        ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap();
    scene.script_files.insert(
        "mover".into(),
        ScriptFile {
            asset_id: "mover".into(),
            path: "Assets/mover.lua".into(),
            text: MOVER.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "mover-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("mover".into()),
                source_id: "mover".into(),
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

fn typed(lines: &[&str]) -> ActionFrame {
    let mut frame = ActionFrame::default();
    frame.0.insert(
        COMMANDS_ID.into(),
        ActionValue::Commands {
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        },
    );
    frame
}

/// Run `frames`, one a tick, and return the mover's X and every log.
fn run(frames: &[ActionFrame], enabled: bool) -> (f32, Vec<ScriptLog>) {
    let mut engine = Engine::new(Limits {
        fixed_dt: 1.0 / 60.0,
        ..Limits::default()
    })
    .unwrap();
    engine.set_commands_enabled(enabled);
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    let mut logs = Vec::new();
    for frame in frames {
        engine.step_with_input(&mut runtime, frame).unwrap();
        logs.extend(runtime.script_logs().iter().cloned());
    }
    (
        runtime.component_transforms().unwrap()[0].translation[0],
        logs,
    )
}

fn messages(logs: &[ScriptLog]) -> Vec<&str> {
    logs.iter().map(|log| log.message.as_str()).collect()
}

#[test]
fn a_typed_command_runs_its_handler_with_the_words_at_the_next_tick() {
    let mut frames = vec![ActionFrame::default(); 4];
    frames[1] = typed(&["speed 6", "echo  a   b c", "help", "warp 3"]);
    let (x, logs) = run(&frames, true);
    let messages = messages(&logs);
    assert_eq!(
        messages,
        [
            "speed 6 from 1 words",
            "a|b|c",
            "echo",
            "speed: Set how fast the mover goes",
            "Unknown command \"warp\". Type help to list commands.",
        ]
    );
    assert_eq!(logs[4].level, ScriptLogLevel::Warning);
    // The handler ran before the tick's update: three ticks at speed 6.
    assert!((x - 6.0 * 3.0 / 60.0).abs() < 1e-5, "{x}");
}

#[test]
fn a_runtime_with_commands_off_refuses_each_line_and_runs_no_handler() {
    let frames = [typed(&["speed 6"]), ActionFrame::default()];
    let (x, logs) = run(&frames, false);
    assert_eq!(x, 0.0);
    assert_eq!(
        messages(&logs),
        ["Commands run only in a Development Build; \"speed\" was not run."]
    );
    assert_eq!(logs[0].level, ScriptLogLevel::Warning);
}

#[test]
fn a_recorded_run_replays_its_commands_at_the_same_tick_with_the_same_result() {
    let mut frames = vec![ActionFrame::default(); 20];
    frames[3] = typed(&["speed 2"]);
    frames[11] = typed(&["speed -1"]);
    // The frames as a recording keeps them, through JSON and back.
    let recorded: Vec<ActionFrame> =
        serde_json::from_value(serde_json::to_value(&frames).unwrap()).unwrap();
    let first = run(&frames, true);
    let replay = run(&recorded, true);
    assert_eq!(first.0, replay.0);
    assert_eq!(messages(&first.1), messages(&replay.1));
    let expected = (2.0 * 8.0 - 9.0) / 60.0;
    assert!((first.0 - expected).abs() < 1e-5, "{}", first.0);
    // The same command a tick later ends elsewhere.
    let mut later = frames.clone();
    later.swap(3, 4);
    assert_ne!(run(&later, true).0, first.0);
}

#[test]
fn help_in_a_scene_without_scripts_says_none_are_added() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_commands_enabled(true);
    let mut scene = scene();
    scene.objects[0].components.clear();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine
        .step_with_input(&mut runtime, &typed(&["help", "speed 1"]))
        .unwrap();
    assert_eq!(
        messages(runtime.script_logs()),
        [
            "No commands are added. Scripts add them with host.commands.add.",
            "Unknown command \"speed\". Type help to list commands.",
        ]
    );
}

#[test]
fn a_new_engine_takes_no_commands_until_its_host_turns_them_on() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene(), 0).unwrap();
    engine
        .step_with_input(&mut runtime, &typed(&["speed 6"]))
        .unwrap();
    assert_eq!(
        messages(runtime.script_logs()),
        ["Commands run only in a Development Build; \"speed\" was not run."]
    );
}
