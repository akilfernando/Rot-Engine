//! P5B-254: typed commands in editor Play, on the Debug Draw sample. A line
//! from the Console's command line and one in an MCP step's input frame
//! both run at the start of the next tick, and the replies reach the Console.
use super::loading_screen_play_tests::{completed, copy_dir, runtime, shown, Rig};
use super::*;
use rot_scene::component_scene::ComponentSession;
use serde_json::json;

fn console(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .map(|entry| entry.text.clone())
        .collect()
}

#[test]
fn editor_play_runs_a_typed_command_from_the_console_and_from_an_mcp_step() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("debug-draw-commands-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/debug-draw")
            .canonicalize()
            .unwrap(),
        project.path(),
    );
    let path = project.path().join("scanner.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
        project.path().join("editor.json"),
    ));
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    rig.until(&mut editor, |editor| !editor.assets_loading());
    // Outside Play there is nothing to run a command.
    assert!(editor.runtime.type_command("zone").is_err());

    let reset = runtime(&mut editor, "behavior_runtime_reset", json!({}));
    rig.until(&mut editor, |editor| {
        completed(editor, &reset) && shown(editor).is_some() && editor.runtime.in_play_mode()
    });
    let step =
        |editor: &mut ComponentWorkspace, rig: &mut Rig, frame: Option<serde_json::Value>| {
            let state = runtime(editor, "behavior_runtime_inspect", json!({}));
            let tick = shown(editor).unwrap().1;
            let mut args = json!({"expected_run_id": state["run_id"]});
            if let Some(frame) = frame {
                args["expected_tick"] = json!(tick.to_string());
                args["expected_map_identity"] = state["input"]["map_identity"].clone();
                args["expected_input_epoch"] = state["input"]["epoch"].clone();
                args["input_frame"] = frame;
            }
            let step = runtime(editor, "behavior_runtime_step", args);
            rig.until(editor, |editor| {
                completed(editor, &step) && shown(editor).is_some_and(|(_, at)| at == tick + 1)
            });
        };
    step(&mut editor, &mut rig, None);

    // The Console's command line: queued, then run by the next tick.
    editor.runtime.type_command("zone").unwrap();
    step(&mut editor, &mut rig, None);
    rig.until(&mut editor, |editor| {
        console(editor)
            .iter()
            .any(|line| line.contains("The box holds Far Crate"))
    });

    // An MCP step carries the lines in its input frame.
    step(
        &mut editor,
        &mut rig,
        Some(json!({"$commands": {"type": "commands", "lines": ["range 4", "help", "warp"]}})),
    );
    rig.until(&mut editor, |editor| {
        console(editor)
            .iter()
            .any(|line| line == "Unknown command \"warp\". Type help to list commands.")
    });
    let lines = console(&editor);
    for expected in [
        "Ray reaches 4.0 m",
        "range: Set how far the ray reaches in metres",
        "zone: List what the corner box holds",
    ] {
        assert!(
            lines.iter().any(|line| line.ends_with(expected)),
            "{expected}: {lines:?}"
        );
    }
    let state = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
    assert_eq!(
        state["last_committed_input"]["frame"]["$commands"]["lines"],
        json!(["range 4", "help", "warp"])
    );
    runtime(&mut editor, "behavior_runtime_stop", json!({}));
    rig.until(&mut editor, |editor| !editor.runtime.in_play_mode());
    assert!(editor.runtime.type_command("zone").is_err());
}
