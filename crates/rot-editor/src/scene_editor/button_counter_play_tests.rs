//! P5B-217: the Button Counter sample through editor Play. Three presses
//! load Tally; the kept Marker carries its count of rises with `on_carry`
//! and logs it there, as the player does
//! (`button_counter_sample_counts_three_presses_opens_the_door_and_carries_the_count`).
use super::loading_screen_play_tests::{completed, copy_dir, runtime, shown, Rig};
use super::*;
use rot_scene::component_scene::ComponentSession;
use serde_json::{json, Value};

#[test]
fn editor_play_carries_the_markers_count_into_tally() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("button-counter-play-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/button-counter")
            .canonicalize()
            .unwrap(),
        project.path(),
    );
    let path = project.path().join("counter.scene.json");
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

    let reset = runtime(&mut editor, "behavior_runtime_reset", json!({}));
    rig.until(&mut editor, |editor| {
        completed(editor, &reset)
            && shown(editor) == Some(("button-counter".into(), 0))
            && editor.runtime.in_play_mode()
    });
    let press = |held: bool, pressed: bool, released: bool| json!({"press": {"type": "button", "held": held, "pressed": pressed, "released": released}});
    let mut frames: Vec<Option<Value>> = Vec::new();
    for _ in 0..3 {
        frames.push(Some(press(true, true, false)));
        frames.push(Some(press(false, false, true)));
        frames.extend(std::iter::repeat_n(None, 10));
    }
    frames.extend(std::iter::repeat_n(None, 150));
    for frame in frames {
        if shown(&editor).is_some_and(|(scene, _)| scene == "button-counter-tally") {
            break;
        }
        let state = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
        let tick = shown(&editor).unwrap().1;
        let mut args = json!({"expected_run_id": state["run_id"]});
        if let Some(frame) = frame {
            args["expected_tick"] = json!(tick.to_string());
            args["expected_map_identity"] = state["input"]["map_identity"].clone();
            args["expected_input_epoch"] = state["input"]["epoch"].clone();
            args["input_frame"] = frame;
        }
        let step = runtime(&mut editor, "behavior_runtime_step", args);
        rig.until(&mut editor, |editor| {
            completed(editor, &step)
                && shown(editor)
                    .is_some_and(|(scene, at)| at == tick + 1 || scene == "button-counter-tally")
        });
    }
    assert_eq!(
        shown(&editor).map(|(scene, _)| scene).as_deref(),
        Some("button-counter-tally")
    );
    let console: Vec<_> = editor
        .console
        .entries()
        .map(|entry| entry.text.clone())
        .collect();
    assert!(
        console
            .iter()
            .any(|line| line.ends_with("Marker kept at 2.00 after 3 rises")),
        "{console:?}"
    );
    assert!(
        !console
            .iter()
            .any(|line| line.contains("Scene load refused")),
        "{console:?}"
    );
    runtime(&mut editor, "behavior_runtime_stop", json!({}));
}
