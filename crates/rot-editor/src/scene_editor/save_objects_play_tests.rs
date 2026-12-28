//! P5B-225: the Save Objects sample through editor Play. Throw knocks the
//! stack over and leaves a Marker, Save keeps them under
//! `.rot-cache/play-saves`, and after Stop and a new Play, Load puts the
//! crates, the ball and the Marker back, as the player does
//! (`save_objects_sample_keeps_the_knocked_stack_and_marker_across_a_restart`).
use super::loading_screen_play_tests::{completed, copy_dir, runtime, shown, Rig};
use super::*;
use rot_scene::component_scene::ComponentSession;
use serde_json::{json, Value};

/// The tagged objects' names and positions in the displayed frame.
fn layout(editor: &ComponentWorkspace) -> Vec<(String, [f32; 3])> {
    let frame = editor.runtime.displayed_frame().unwrap();
    let scene = frame.component_scene.as_ref().unwrap();
    let transforms = frame.component_transforms.as_ref().unwrap();
    scene
        .objects
        .iter()
        .zip(transforms.iter())
        .filter(|(object, _)| object.tags.iter().any(|tag| tag == "level"))
        .map(|(object, transform)| (object.name.clone(), transform.translation))
        .collect()
}

fn same(a: &[(String, [f32; 3])], b: &[(String, [f32; 3])]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((name, at), (other, there))| {
            name == other && at.iter().zip(there).all(|(x, y)| (x - y).abs() < 0.02)
        })
}

/// Step one tick, pressing `action` in it when one is named.
fn step(rig: &mut Rig, editor: &mut ComponentWorkspace, action: Option<&str>) {
    let state = runtime(editor, "behavior_runtime_inspect", json!({}));
    let tick = shown(editor).unwrap().1;
    let mut args = json!({"expected_run_id": state["run_id"]});
    if let Some(action) = action {
        args["expected_tick"] = json!(tick.to_string());
        args["expected_map_identity"] = state["input"]["map_identity"].clone();
        args["expected_input_epoch"] = state["input"]["epoch"].clone();
        args["input_frame"] =
            json!({action: {"type": "button", "held": true, "pressed": true, "released": false}});
    }
    let queued = runtime(editor, "behavior_runtime_step", args);
    rig.until(editor, |editor| {
        completed(editor, &queued) && shown(editor).is_some_and(|(_, at)| at == tick + 1)
    });
}

/// Start a new Play and wait for its first frame.
fn play(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    let reset = runtime(editor, "behavior_runtime_reset", json!({}));
    rig.until(editor, |editor| {
        completed(editor, &reset)
            && shown(editor) == Some(("save-objects".into(), 0))
            && editor.runtime.in_play_mode()
    });
}

fn console(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .map(|entry| entry.text.clone())
        .collect()
}

#[test]
fn editor_play_restores_the_save_objects_crates_after_a_restart() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("save-objects-play-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/save-objects")
            .canonicalize()
            .unwrap(),
        project.path(),
    );
    let path = project.path().join("crates.scene.json");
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

    play(&mut rig, &mut editor);
    step(&mut rig, &mut editor, None);
    let stacked = layout(&editor);
    assert_eq!(stacked.len(), 7, "{stacked:?}");
    step(&mut rig, &mut editor, Some("throw"));
    for _ in 0..300 {
        step(&mut rig, &mut editor, None);
    }
    let top = layout(&editor)
        .into_iter()
        .find(|(name, _)| name == "Crate 6")
        .unwrap()
        .1;
    assert!(top[1] < 1.5, "the top crate fell: {top:?}");
    step(&mut rig, &mut editor, Some("save"));
    let saved = layout(&editor);
    assert_eq!(saved.len(), 8, "{saved:?}");
    assert!(
        console(&editor)
            .iter()
            .any(|line| line.ends_with("Saved 8 objects")),
        "{:?}",
        console(&editor)
    );
    runtime(&mut editor, "behavior_runtime_stop", json!({}));
    // Stop waits for the writer; its receipt says the files are there.
    rig.until(&mut editor, |editor| editor.runtime.play_save_data_idle());
    let saves = project.path().join(".rot-cache/play-saves/default.json");
    let written: Value = serde_json::from_slice(&std::fs::read(&saves).unwrap()).unwrap();
    assert_eq!(
        written["data"]["crates"]["format"], "rot-objects",
        "{written}"
    );

    // A new Play starts with the stack up; Load puts the save back.
    play(&mut rig, &mut editor);
    step(&mut rig, &mut editor, None);
    assert!(same(&layout(&editor), &stacked), "{:?}", layout(&editor));
    step(&mut rig, &mut editor, Some("load"));
    // Both layouts are read one physics step after the state was saved or
    // put back.
    assert!(
        same(&layout(&editor), &saved),
        "{:?}\n{saved:?}",
        layout(&editor)
    );
    step(&mut rig, &mut editor, None);
    assert!(
        console(&editor)
            .iter()
            .any(|line| line.ends_with("Ball loaded with 1 throws")),
        "{:?}",
        console(&editor)
    );
    runtime(&mut editor, "behavior_runtime_stop", json!({}));
}
