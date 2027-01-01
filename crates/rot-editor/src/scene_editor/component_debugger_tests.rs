//! P5B-219: Step Into and Step Out from the keys, the buttons and MCP, and
//! watches that follow the picked frame and survive a restart.
use super::*;
use rot_behavior::debug::StopReason;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::json;
use std::time::{Duration, Instant};

pub(super) const LIFT: &str = "local function rise(level)
    local next = level + 1
    return next
end
return {
on_update = function(t, p, dt, host)
    local height = 2
    local raised = rise(height * 5)
    t.translation[2] = raised
end}
";

pub(super) struct Rig {
    pub(super) ctx: egui::Context,
    pub(super) time: f64,
}

impl Rig {
    pub(super) fn frame(
        &mut self,
        editor: &mut ComponentWorkspace,
        events: Vec<egui::Event>,
    ) -> Vec<egui::epaint::ClippedShape> {
        self.time += 0.1;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    fn until(
        &mut self,
        editor: &mut ComponentWorkspace,
        done: impl Fn(&ComponentWorkspace) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(editor) {
            assert!(Instant::now() < deadline, "{}", editor.runtime.status);
            self.frame(editor, Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait for a stop other than `previous`.
    fn next_stop(
        &mut self,
        editor: &mut ComponentWorkspace,
        previous: rot_behavior::debug::StopId,
    ) -> std::sync::Arc<rot_behavior::debug::StopSnapshot> {
        self.until(editor, |editor| {
            editor
                .runtime
                .debug_snapshot()
                .is_some_and(|stop| stop.stop != previous)
        });
        editor.runtime.debug_snapshot().unwrap()
    }

    pub(super) fn key(&mut self, editor: &mut ComponentWorkspace, key: egui::Key, shift: bool) {
        let modifiers = egui::Modifiers {
            shift,
            ..Default::default()
        };
        self.frame(
            editor,
            vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
        );
        self.frame(
            editor,
            vec![egui::Event::ModifiersChanged(Default::default())],
        );
    }

    /// Click the control whose text is exactly `label`.
    pub(super) fn click(&mut self, editor: &mut ComponentWorkspace, label: &str) {
        let shapes = self.frame(editor, Vec::new());
        let at = shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {label} control drawn"));
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(editor, vec![egui::Event::PointerMoved(at), button(true)]);
        self.frame(editor, vec![button(false)]);
    }
}

pub(super) fn project(root: &std::path::Path) -> std::path::PathBuf {
    std::fs::create_dir(root.join("Assets")).unwrap();
    std::fs::write(root.join("Assets/Lift.lua"), LIFT).unwrap();
    let mut assets = rot_assets::AssetStore::open(root).unwrap();
    assets.import("lift", "Assets/Lift.lua").unwrap();
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let owner = scene.objects[0].id.clone();
    scene.objects[0].components.push(ComponentInstance {
        id: "lift-component".into(),
        enabled: true,
        kind: Component::Script {
            binding: rot_scene::BehaviorBinding {
                target: rot_scene::BindingTarget::Object(owner),
                source_id: "lift".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: Some(rot_scene::component_scene::ScriptSourceKind::Asset),
            movement: Default::default(),
        },
    });
    let path = root.join("lift.scene.json");
    scene.save_new(&path).unwrap();
    // The newer settings form: breakpoints and watches.
    std::fs::write(
        root.join(".rot-editor-debugger.json"),
        serde_json::to_vec(&json!({
            "breakpoints": [{"source": "lift", "line": 8, "enabled": true}],
            "watches": ["height", "level"],
        }))
        .unwrap(),
    )
    .unwrap();
    path
}

pub(super) fn open(path: &std::path::Path) -> ComponentWorkspace {
    ComponentWorkspace::new(path.to_path_buf(), ComponentSession::open(path).unwrap())
}

#[test]
fn the_debugger_keys_are_free_and_listed_with_the_shortcuts() {
    let prefs = crate::workspace::Preferences::default();
    let binding = |action| {
        prefs
            .bindings
            .iter()
            .find(|binding| binding.action == action)
            .unwrap()
    };
    let into = binding(Action::DebugStepInto);
    assert_eq!((into.key, into.shift), (Some(egui::Key::F11), false));
    let out = binding(Action::DebugStepOut);
    assert_eq!((out.key, out.shift), (Some(egui::Key::F11), true));
    // No other shortcut uses F11, with or without a modifier.
    for binding in &prefs.bindings {
        if binding.key == Some(egui::Key::F11) {
            assert!(
                matches!(binding.action, Action::DebugStepInto | Action::DebugStepOut),
                "{:?}",
                binding.action
            );
        }
    }
    // The Keyboard Shortcuts page lists every action with its label.
    for action in [Action::DebugStepInto, Action::DebugStepOut] {
        assert!(Action::ALL.contains(&action));
        assert!(!action.label().is_empty());
    }
}

#[test]
fn step_into_and_out_by_key_button_and_mcp_with_watches_that_follow_the_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = project(dir.path());
    let mut editor = open(&path);
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    rig.until(&mut editor, |editor| {
        editor
            .assets
            .as_ref()
            .is_some_and(|assets| assets.ready_script("lift").is_some())
    });
    rig.frame(&mut editor, Vec::new());
    assert_eq!(editor.debugger.watches, ["height", "level"]);
    editor.command(Action::ScriptDebugger);
    editor.command(Action::Play);
    rig.until(&mut editor, |editor| {
        editor.runtime.debug_snapshot().is_some()
    });
    let stop = editor.runtime.debug_snapshot().unwrap();
    assert_eq!(stop.line, Some(8));
    assert_eq!(editor.watch_text(Some(&stop), "height"), "2");
    assert_eq!(editor.watch_text(Some(&stop), "level"), "not found");

    // F11 steps into rise.
    rig.key(&mut editor, egui::Key::F11, false);
    let into = rig.next_stop(&mut editor, stop.stop);
    assert_eq!((into.line, into.reason), (Some(2), StopReason::StepInto));
    // The list follows the frame picked in Call Stack.
    assert_eq!(editor.debugger.frame, 0);
    assert_eq!(editor.watch_text(Some(&into), "level"), "10");
    assert_eq!(editor.watch_text(Some(&into), "height"), "not found");
    editor.debugger.frame = 1;
    assert_eq!(editor.watch_text(Some(&into), "level"), "not found");
    assert_eq!(editor.watch_text(Some(&into), "height"), "2");

    // Shift+F11 steps out to the line of the call.
    rig.key(&mut editor, egui::Key::F11, true);
    let out = rig.next_stop(&mut editor, into.stop);
    assert_eq!((out.line, out.reason), (Some(8), StopReason::StepOut));
    assert_eq!(editor.debugger.frame, 0, "a new stop picks its own frame");

    // Step Out stopped after rise returned, so Step Into from here would
    // reach line 9. Continue to the next tick's breakpoint instead.
    rig.click(&mut editor, "Continue");
    let again = rig.next_stop(&mut editor, out.stop);
    assert_eq!(
        (again.line, again.reason),
        (Some(8), StopReason::Breakpoint)
    );
    // The buttons do the same.
    rig.click(&mut editor, "Step Into");
    let into = rig.next_stop(&mut editor, again.stop);
    assert_eq!((into.line, into.reason), (Some(2), StopReason::StepInto));
    rig.click(&mut editor, "Step Out");
    let out = rig.next_stop(&mut editor, into.stop);
    assert_eq!((out.line, out.reason), (Some(8), StopReason::StepOut));

    // MCP: set the list, read values at the pinned stop, step into and out.
    let guards = |editor: &ComponentWorkspace| json!({"expected_session_token":"scene","expected_revision":editor.session.revision().to_string()});
    let mut args = guards(&editor);
    args["operation"] = "watches".into();
    args["watches"] = json!(["level", "height", "missing.path"]);
    let set = editor.ai_command("scene", "script_debugger_breakpoint", &args);
    assert_eq!(set["result"]["changed"], true, "{set}");
    let summary = editor.ai_command("scene", "script_debugger_inspect", &guards(&editor));
    assert_eq!(
        summary["result"]["watches"],
        json!(["level", "height", "missing.path"])
    );
    let mut pinned = guards(&editor);
    pinned["expected_run_id"] = summary["result"]["run_id"].clone();
    pinned["expected_stop_id"] = summary["result"]["stop"]["stop_id"].clone();
    // Continue to the next tick's breakpoint, before the call to rise.
    let mut resume = pinned.clone();
    resume["mode"] = "continue".into();
    let accepted = editor.ai_command("scene", "script_debugger_resume", &resume);
    assert_eq!(accepted["result"]["accepted"], true, "{accepted}");
    let out = rig.next_stop(&mut editor, out.stop);
    assert_eq!((out.line, out.reason), (Some(8), StopReason::Breakpoint));
    pinned["expected_stop_id"] = out.stop.get().to_string().into();
    let page = editor.ai_command("scene", "script_debugger_inspect", &pinned);
    let watches = &page["result"]["watches"];
    assert_eq!(watches[0]["state"], "not_found", "{page}");
    assert_eq!(watches[1]["state"], "value");
    assert_eq!(watches[1]["value"], json!({"kind":"integer","value":"2"}));
    assert_eq!(watches[2]["state"], "not_found");
    let mut resume = pinned.clone();
    resume["mode"] = "step_into".into();
    let accepted = editor.ai_command("scene", "script_debugger_resume", &resume);
    assert_eq!(accepted["result"]["accepted"], true, "{accepted}");
    let into = rig.next_stop(&mut editor, out.stop);
    assert_eq!((into.line, into.reason), (Some(2), StopReason::StepInto));
    resume["expected_stop_id"] = into.stop.get().to_string().into();
    resume["mode"] = "step_out".into();
    let accepted = editor.ai_command("scene", "script_debugger_resume", &resume);
    assert_eq!(accepted["result"]["accepted"], true, "{accepted}");
    let out = rig.next_stop(&mut editor, into.stop);
    assert_eq!(out.reason, StopReason::StepOut);
    // A stale stop is refused for both new modes.
    for mode in ["step_into", "step_out"] {
        resume["mode"] = mode.into();
        assert_eq!(
            editor.ai_command("scene", "script_debugger_resume", &resume)["error"]["code"],
            "stale_stop"
        );
    }
    // Code is never a watch.
    args["watches"] = json!(["height + 1"]);
    assert_eq!(
        editor.ai_command("scene", "script_debugger_breakpoint", &args)["error"]["code"],
        "invalid_arguments"
    );
    editor.command(Action::DebugStop);
    rig.until(&mut editor, |editor| {
        editor.runtime.debug_snapshot().is_none()
    });
    drop(editor);

    // The list survives a restart of the editor.
    let mut reopened = open(&path);
    rig.frame(&mut reopened, Vec::new());
    assert_eq!(
        reopened.debugger.watches,
        ["level", "height", "missing.path"]
    );
    let saved: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.path().join(".rot-editor-debugger.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["breakpoints"][0]["line"], 8);
}

#[test]
fn watches_are_added_edited_and_removed_within_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = project(dir.path());
    let mut editor = open(&path);
    editor.poll_debugger();
    assert_eq!(editor.add_watch(" self.target.name "), Ok(true));
    assert_eq!(
        editor.add_watch("self.target.name"),
        Err(Text::DebuggerWatchDuplicate.plain().into())
    );
    assert_eq!(
        editor.add_watch("f()"),
        Err(Text::DebuggerWatchInvalid.plain().into())
    );
    let mut edited = editor.debugger.watches.clone();
    edited[0] = "speed".into();
    assert_eq!(editor.set_watches(edited), Ok(true));
    assert_eq!(editor.debugger.watches[0], "speed");
    let full: Vec<String> = (0..MAX_WATCHES).map(|i| format!("w{i}")).collect();
    assert_eq!(editor.set_watches(full.clone()), Ok(true));
    assert_eq!(
        editor.add_watch("one_more"),
        Err(Text::DebuggerWatchLimit.plain().into())
    );
    assert_eq!(editor.set_watches(Vec::new()), Ok(true));
    // Adding from a local's row uses the local's path.
    assert_eq!(editor.add_watch("level"), Ok(true));
    let mut reopened = open(&path);
    reopened.poll_debugger();
    assert_eq!(reopened.debugger.watches, ["level"]);
    assert_eq!(reopened.debugger.points.len(), 1);
}

#[path = "component_debugger_action_tests.rs"]
mod actions;
