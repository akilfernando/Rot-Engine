//! P5B-185: the Loading Screen sample through editor Play. The Play worker
//! counts one load stage per tick, holds the ready Level while the script
//! asked to wait, switches on the Continue action, and Stop returns to the
//! authored loading scene.
use super::*;
use rot_scene::component_scene::ComponentSession;
use serde_json::{json, Value};

pub(super) fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

pub(super) struct Rig {
    pub(super) ctx: egui::Context,
    pub(super) time: f64,
}

impl Rig {
    pub(super) fn frame(&mut self, editor: &mut ComponentWorkspace) {
        self.time += 1.0 / 60.0;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(self.time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    }

    pub(super) fn until(
        &mut self,
        editor: &mut ComponentWorkspace,
        ready: impl Fn(&mut ComponentWorkspace) -> bool,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            self.frame(editor);
            if ready(editor) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                editor.runtime.status
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

pub(super) fn runtime(editor: &mut ComponentWorkspace, op: &str, mut args: Value) -> Value {
    if op != "behavior_runtime_inspect" {
        args["expected_session_token"] = json!("scene");
        args["expected_revision"] = json!(editor.session.revision().to_string());
    }
    // Every other operation names the run it acts on.
    if op != "behavior_runtime_reset"
        && op != "behavior_runtime_inspect"
        && args.get("expected_run_id").is_none()
    {
        let state = runtime(editor, "behavior_runtime_inspect", json!({}));
        args["expected_run_id"] = state["run_id"].clone();
    }
    let reply = editor.ai_command("scene", op, &args);
    assert_eq!(reply["ok"], true, "{op}: {reply}");
    reply["result"].clone()
}

// The frame and the worker acknowledgement arrive independently. Match the
// receipt before sending the next command, even when its frame is visible.
pub(super) fn completed(editor: &mut ComponentWorkspace, queued: &Value) -> bool {
    let id = queued["operation_id"].as_str().unwrap();
    let status = runtime(
        editor,
        "behavior_runtime_inspect",
        json!({"operation_id": id}),
    );
    let receipt = &status["operation"];
    assert_eq!(receipt["operation_id"], id, "{receipt}");
    match receipt["state"].as_str() {
        Some("pending") => false,
        Some("completed") => true,
        _ => panic!("Operation did not complete: {receipt}"),
    }
}

/// The displayed scene's ID and tick.
pub(super) fn shown(editor: &ComponentWorkspace) -> Option<(String, u64)> {
    let frame = editor.runtime.displayed_frame()?;
    Some((frame.scene.id.clone(), frame.tick))
}

/// A Canvas override the displayed frame shows.
fn ui_text(editor: &ComponentWorkspace, component: &str) -> Option<String> {
    let frame = editor.runtime.displayed_frame()?;
    let ui = frame.draw_frame.as_ref()?.ui()?;
    ui.overrides
        .get(component)?
        .text
        .as_deref()
        .map(str::to_owned)
}

fn bar_fill(editor: &ComponentWorkspace) -> Option<f32> {
    let frame = editor.runtime.displayed_frame()?;
    frame
        .draw_frame
        .as_ref()?
        .ui()?
        .overrides
        .get("bar-ui_image")?
        .fill
}

#[test]
fn editor_play_counts_the_loading_screen_and_switches_on_continue() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("loading-screen-play-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/loading-screen"),
        project.path(),
    );
    let path = project.path().join("loading.scene.json");
    let saved = std::fs::read(&path).unwrap();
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
    let revision = editor.session.revision();

    // An agent's Reset starts paused at tick 0 with the load asked for in
    // on_start; each Step is one tick.
    let reset = runtime(&mut editor, "behavior_runtime_reset", json!({}));
    rig.until(&mut editor, |editor| {
        completed(editor, &reset)
            && shown(editor) == Some(("loading-screen".into(), 0))
            && editor.runtime.in_play_mode()
    });
    let mut statuses = Vec::new();
    for tick in 1..=10u64 {
        let step = runtime(&mut editor, "behavior_runtime_step", json!({}));
        rig.until(&mut editor, |editor| {
            completed(editor, &step) && shown(editor).is_some_and(|(_, at)| at == tick)
        });
        assert_eq!(shown(&editor).unwrap().0, "loading-screen", "tick {tick}");
        statuses.push((
            ui_text(&editor, "status-ui_text").unwrap(),
            bar_fill(&editor).unwrap(),
        ));
    }
    let texts: Vec<_> = statuses.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(
        texts,
        [
            "Loading 17%",
            "Loading 33%",
            "Loading 50%",
            "Loading 67%",
            "Loading 83%",
            "Ready",
            "Ready",
            "Ready",
            "Ready",
            "Ready",
        ]
    );
    assert_eq!(statuses[5].1, 1.0, "the bar is full when ready");
    assert!((statuses[0].1 - 1.0 / 6.0).abs() < 1e-6);
    // Ready since tick 6 and still held at tick 10: activate = false waits.

    // Continue, supplied as input to tick 11, switches to the Level.
    let state = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
    assert_eq!(state["input"]["status"], "available", "{state}");
    let step = runtime(
        &mut editor,
        "behavior_runtime_step",
        json!({
            "expected_run_id": state["run_id"],
            "expected_tick": "10",
            "expected_map_identity": state["input"]["map_identity"],
            "expected_input_epoch": state["input"]["epoch"],
            "input_frame": {"continue": {"type": "button", "held": true, "pressed": true, "released": false}},
        }),
    );
    rig.until(&mut editor, |editor| {
        completed(editor, &step)
            && shown(editor).is_some_and(|(scene, _)| scene == "loading-screen-level")
    });
    assert_eq!(shown(&editor), Some(("loading-screen-level".into(), 0)));
    assert_eq!(
        ui_text(&editor, "message-ui_text").as_deref(),
        Some("Loaded after 11 ticks")
    );
    let console: Vec<_> = editor
        .console
        .entries()
        .map(|entry| entry.text.clone())
        .collect();
    assert!(
        console
            .iter()
            .any(|line| line.ends_with("Loaded after 11 ticks")),
        "{console:?}"
    );

    // The Level, loaded by host.load_scene, runs with the project's Input
    // Actions: the same map identity, and Continue is still admitted
    // (P5B-194).
    let level = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
    assert_eq!(level["input"]["status"], "available", "{level}");
    assert_eq!(
        level["input"]["map_identity"], state["input"]["map_identity"],
        "{level}"
    );
    let step = runtime(
        &mut editor,
        "behavior_runtime_step",
        json!({
            "expected_run_id": level["run_id"],
            "expected_tick": "0",
            "expected_map_identity": level["input"]["map_identity"],
            "expected_input_epoch": level["input"]["epoch"],
            "input_frame": {"continue": {"type": "button", "held": true, "pressed": true, "released": false}},
        }),
    );
    rig.until(&mut editor, |editor| {
        completed(editor, &step) && shown(editor) == Some(("loading-screen-level".into(), 1))
    });

    let state = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
    runtime(
        &mut editor,
        "behavior_runtime_stop",
        json!({"expected_run_id": state["run_id"]}),
    );
    rig.until(&mut editor, |editor| !editor.runtime.in_play_mode());
    assert_eq!(editor.session.scene().id, "loading-screen");
    assert_eq!(editor.session.revision(), revision, "Play changed nothing");
    assert_eq!(std::fs::read(&path).unwrap(), saved);
}
