//! P5B-279: breakpoints on Visual Script actions. The marks in the dialog,
//! what it shows at a stop, stepping into Lua and back, and what marks do
//! when actions move or the file changes elsewhere.
use super::*;

const RUNNER: &str = r#"{
    "variables": [{ "name": "count", "value": 0 }, { "name": "aim", "value": [1, 2, 3] }],
    "events": [{ "on": "update", "actions": [
        { "do": "add", "var": "count", "value": 1 },
        { "do": "if", "condition": { "left": { "var": "count" }, "op": ">", "right": 0 },
          "then": [{ "do": "log", "message": "in" }] },
        { "do": "call_script_function", "function": "take_damage", "args": [10] },
        { "do": "log", "message": "end" }] }]
}"#;
const DOOR: &str = "local health = 100
return { functions = {
    take_damage = function(_, _, amount)
        health = health - amount
        return health
    end,
} }
";
const SOURCE: &str = "Assets/Runner.vscript";
const STATE: &str = ".rot-editor-debugger.json";

struct Dialog {
    rig: Rig,
    editor: ComponentWorkspace,
    dir: tempfile::TempDir,
}

impl Dialog {
    /// A project whose first object runs `Runner.vscript` and `Door.lua`.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(root.join(SOURCE), RUNNER).unwrap();
        std::fs::write(root.join("Assets/Door.lua"), DOOR).unwrap();
        let mut assets = rot_assets::AssetStore::open(root).unwrap();
        assets.import("runner", SOURCE).unwrap();
        assets.import("door", "Assets/Door.lua").unwrap();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner = scene.objects[0].id.clone();
        for id in ["runner", "door"] {
            scene.objects[0].components.push(ComponentInstance {
                id: format!("{id}-component"),
                enabled: true,
                kind: Component::Script {
                    binding: rot_scene::BehaviorBinding {
                        target: rot_scene::BindingTarget::Object(owner.clone()),
                        source_id: id.into(),
                        enabled: true,
                        properties: BTreeMap::new(),
                        state_defaults: BTreeMap::new(),
                        commands: BTreeMap::new(),
                    },
                    source_kind: Some(rot_scene::component_scene::ScriptSourceKind::Asset),
                    movement: Default::default(),
                },
            });
        }
        let path = root.join("runner.scene.json");
        scene.save_new(&path).unwrap();
        let rig = Rig {
            ctx: egui::Context::default(),
            time: 0.0,
        };
        crate::editor_theme::configure(&rig.ctx);
        let mut dialog = Self {
            rig,
            editor: open(&path),
            dir,
        };
        dialog.until(|editor| {
            editor.assets.as_ref().is_some_and(|assets| {
                ["runner", "door"]
                    .iter()
                    .all(|id| assets.ready_script(id).is_some())
            })
        });
        dialog
    }

    fn until(&mut self, done: impl Fn(&ComponentWorkspace) -> bool) {
        self.rig.until(&mut self.editor, done);
    }

    fn open_file(&mut self) {
        self.editor
            .begin_visual_script("runner".into(), SOURCE.into());
        assert!(self.editor.visual_script.is_some());
    }

    fn control(&self, name: &str) -> Option<egui::Rect> {
        let key = egui::Id::unique("visual-script-test").with(name);
        let id: egui::Id = self.rig.ctx.data(|data| data.get_temp(key))?;
        let drawn = self.rig.ctx.read_response(id)?;
        // A control scrolled out of view cannot be clicked.
        drawn
            .interact_rect
            .contains(drawn.rect.center())
            .then_some(drawn.rect)
    }

    /// Wait until a control is in view: the dialog may still be scrolling.
    fn drawn(&mut self, name: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.control(name).is_none() {
            assert!(Instant::now() < deadline, "{name} was not drawn");
            self.rig.frame(&mut self.editor, Vec::new());
        }
    }

    /// Click a control of the dialog once it has stopped moving.
    fn press(&mut self, name: &str) {
        let (mut before, mut still) = (None, 0);
        let deadline = Instant::now() + Duration::from_secs(10);
        let at = loop {
            self.rig.frame(&mut self.editor, Vec::new());
            let now = self.control(name);
            still = if now == before { still + 1 } else { 0 };
            if let Some(rect) = now.filter(|_| still == 3) {
                break rect.center();
            }
            assert!(Instant::now() < deadline, "{name} was not drawn");
            before = now;
        };
        self.click_at(at);
    }

    fn click_at(&mut self, at: egui::Pos2) {
        self.rig
            .frame(&mut self.editor, vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.rig.frame(
                &mut self.editor,
                vec![egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
        let away = egui::Event::PointerMoved(egui::pos2(2.0, 2.0));
        self.rig.frame(&mut self.editor, vec![away]);
    }

    /// Choose an entry of the open menu, which is drawn over everything.
    fn pick(&mut self, label: &str) {
        let shapes = self.rig.frame(&mut self.editor, Vec::new());
        let at = shapes
            .iter()
            .rev()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {label} drawn"));
        self.click_at(at);
    }

    /// Every text drawn in this frame.
    fn texts(&mut self) -> Vec<String> {
        fn collect(shape: &egui::epaint::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(text) => texts.push(text.galley.job.text.clone()),
                egui::epaint::Shape::Vec(shapes) => {
                    shapes.iter().for_each(|shape| collect(shape, texts));
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for shape in self.rig.frame(&mut self.editor, Vec::new()) {
            collect(&shape.shape, &mut texts);
        }
        texts
    }

    /// The saved marks: action and whether it is on.
    fn saved(&self) -> Vec<(String, bool)> {
        let Ok(bytes) = std::fs::read(self.dir.path().join(STATE)) else {
            return Vec::new();
        };
        let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        saved["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|mark| {
                assert_eq!(mark["source"], "runner");
                (
                    mark["action"].as_str().unwrap().to_owned(),
                    mark["enabled"].as_bool().unwrap(),
                )
            })
            .collect()
    }

    /// Wait for a stop other than `previous`, drawn by the dialog.
    fn stop(
        &mut self,
        previous: rot_behavior::debug::StopId,
    ) -> std::sync::Arc<rot_behavior::debug::StopSnapshot> {
        let stop = self.rig.next_stop(&mut self.editor, previous);
        self.rig.frame(&mut self.editor, Vec::new());
        assert!(self.editor.visual_script.is_some(), "the dialog shows it");
        stop
    }

    fn shows(&mut self, text: &str) {
        let texts = self.texts();
        assert!(texts.iter().any(|drawn| drawn == text), "{text}: {texts:?}");
    }
}

fn mark(action: &str) -> (String, bool) {
    (action.into(), true)
}

#[test]
fn a_stop_opens_the_dialog_on_its_action_and_steps_through_actions_and_lua() {
    let mut dialog = Dialog::new();
    dialog.open_file();
    dialog.press("events[0].actions[0]@");
    assert_eq!(dialog.saved(), [mark("events[0].actions[0]")]);
    dialog.press("cancel");
    assert!(dialog.editor.visual_script.is_none());

    // Play stops, and the dialog opens by itself with the script's values.
    dialog.editor.command(Action::Play);
    dialog.until(|editor| editor.runtime.debug_snapshot().is_some());
    let stop = dialog.editor.runtime.debug_snapshot().unwrap();
    dialog.until(|editor| editor.visual_script.is_some());
    dialog.drawn("stopped");
    dialog.shows("Stopped at On Update › Add to Variable");
    dialog.shows("count");
    dialog.shows("0");
    dialog.shows("1, 2, 3");
    dialog.shows("Delta Time");

    // Step goes to the next action, and into a branch.
    dialog.rig.key(&mut dialog.editor, egui::Key::F10, false);
    let branch = dialog.stop(stop.stop);
    dialog.shows("Stopped at On Update › If");
    dialog.shows("1");
    // The key works from a text field as well.
    dialog.press("variables[0].name");
    dialog.rig.key(&mut dialog.editor, egui::Key::F10, false);
    let inside = dialog.stop(branch.stop);
    dialog.shows("Stopped at On Update › If › Then › Log");
    dialog.press("Step");
    let call = dialog.stop(inside.stop);
    dialog.shows("Stopped at On Update › Call Script Function");

    // The generated Lua is one button away.
    dialog.press("show-lua");
    let line = call.line.unwrap();
    let texts = dialog.texts();
    assert!(
        texts.iter().any(|text| {
            text.trim_start().starts_with(&format!("{line}  ")) && text.contains("take_damage")
        }),
        "{line}: {texts:?}"
    );
    dialog.press("show-lua");

    // Step Into enters the Lua file and shows it at the line.
    dialog.rig.key(&mut dialog.editor, egui::Key::F11, false);
    let lua = dialog.stop(call.stop);
    assert_eq!(lua.line, Some(4));
    dialog.shows("Stopped at Assets/Door.lua:4");
    dialog.shows("4          health = health - amount");
    dialog.press("show-lua");
    // The calling action.
    dialog.drawn("stopped");
    dialog.press("Step Out");
    let out = dialog.stop(lua.stop);
    dialog.shows("Stopped at On Update › Call Script Function");

    // An AI client that resumes the stop clears it here too.
    let guards = json!({
        "expected_session_token": "scene",
        "expected_revision": dialog.editor.session.revision().to_string(),
    });
    let summary = dialog
        .editor
        .ai_command("scene", "script_debugger_inspect", &guards);
    let mut resume = guards.clone();
    resume["expected_run_id"] = summary["result"]["run_id"].clone();
    resume["expected_stop_id"] = summary["result"]["stop"]["stop_id"].clone();
    resume["mode"] = "continue".into();
    let accepted = dialog
        .editor
        .ai_command("scene", "script_debugger_resume", &resume);
    assert_eq!(accepted["result"]["accepted"], true, "{accepted}");
    let again = dialog.stop(out.stop);
    dialog.shows("Stopped at On Update › Add to Variable");

    // Without the mark the game runs on and the dialog a stop opened closes.
    dialog.press("events[0].actions[0]@");
    assert_eq!(dialog.saved(), []);
    dialog.press("Continue");
    dialog.until(|editor| {
        editor.visual_script.is_none() && editor.runtime.debug_snapshot().is_none()
    });
    assert!(dialog.editor.runtime.is_playing());
    let _ = again;
}

#[test]
fn closing_the_dialog_leaves_the_stop_and_ending_play_closes_it() {
    let mut dialog = Dialog::new();
    dialog.open_file();
    dialog.press("events[0].actions[3]@");
    dialog.press("cancel");
    dialog.editor.command(Action::Play);
    dialog.until(|editor| editor.visual_script.is_some());
    let stop = dialog.editor.runtime.debug_snapshot().unwrap();
    dialog.press("cancel");
    // The Script Debugger pane still has it, and the dialog stays closed.
    for _ in 0..3 {
        dialog.rig.frame(&mut dialog.editor, Vec::new());
    }
    assert!(dialog.editor.visual_script.is_none());
    let held = dialog.editor.runtime.debug_snapshot().unwrap();
    assert_eq!(held.stop, stop.stop);
    dialog.shows("Stopped at On Update › Log");
    // Its Continue reaches the next tick's stop, which opens the dialog.
    dialog.editor.command(Action::DebugContinue);
    dialog.stop(stop.stop);
    dialog.editor.command(Action::DebugStop);
    dialog.until(|editor| {
        editor.visual_script.is_none() && editor.runtime.debug_snapshot().is_none()
    });
    assert!(!dialog.editor.runtime.is_playing());
}

#[test]
fn a_dialog_with_changes_keeps_them_through_stops_and_after_play() {
    let mut dialog = Dialog::new();
    dialog.open_file();
    dialog.press("events[0].actions[0]@");
    dialog.press("cancel");
    dialog.editor.command(Action::Play);
    dialog.until(|editor| editor.visual_script.is_some());
    let stop = dialog.editor.runtime.debug_snapshot().unwrap();
    dialog.press("events[0].actions[1]:");
    dialog.pick("Remove");
    dialog.press("Continue");
    dialog.stop(stop.stop);
    dialog.shows("Stopped at On Update › Add to Variable");
    dialog.drawn("stopped");
    dialog.editor.command(Action::DebugStop);
    dialog.until(|editor| editor.runtime.debug_snapshot().is_none());
    // Longer than a dialog without changes would wait for another stop.
    let deadline = dialog.rig.time + 2.0;
    while dialog.rig.time < deadline {
        dialog.rig.frame(&mut dialog.editor, Vec::new());
    }
    assert!(dialog.editor.visual_script.is_some());
    let texts = dialog.texts();
    assert!(!texts.iter().any(|text| text == "If"), "{texts:?}");
}

#[test]
fn marks_follow_a_move_leave_with_their_action_and_drop_on_a_change_elsewhere() {
    let mut dialog = Dialog::new();
    dialog.open_file();
    for action in [0, 1, 3] {
        dialog.press(&format!("events[0].actions[{action}]@"));
    }
    assert_eq!(dialog.saved().len(), 3);
    // Move the first action down, and remove the last one.
    dialog.press("events[0].actions[0]:");
    dialog.pick("Move Down");
    dialog.press("events[0].actions[3]:");
    dialog.pick("Remove");
    // A new action's mark waits for Save.
    dialog.press("events[0].actions+");
    dialog.press("events[0].actions+set_enabled");
    dialog.press("events[0].actions[3]@");
    assert_eq!(dialog.saved().len(), 3);
    dialog.press("save");
    dialog.until(|editor| editor.visual_script.is_none());
    let mut saved = dialog.saved();
    saved.sort();
    assert_eq!(
        saved,
        [
            mark("events[0].actions[0]"),
            mark("events[0].actions[1]"),
            mark("events[0].actions[3]"),
        ]
    );
    let text = std::fs::read_to_string(dialog.dir.path().join(SOURCE)).unwrap();
    let ready = |text: &str| {
        let lua = rot_assets::visual_script::compile(text).unwrap();
        move |editor: &ComponentWorkspace| {
            editor
                .assets
                .as_ref()
                .and_then(|assets| assets.ready_script("runner"))
                .is_some_and(|(_, ready)| **ready == *lua)
        }
    };
    dialog.until(ready(&text));
    dialog.rig.frame(&mut dialog.editor, Vec::new());
    assert_eq!(dialog.saved().len(), 3, "reading the file back keeps them");
    // The If that moved up is where the game stops first.
    dialog.editor.command(Action::Play);
    dialog.until(|editor| editor.visual_script.is_some());
    dialog.shows("Stopped at On Update › If");
    dialog.editor.command(Action::DebugStop);
    dialog.until(|editor| editor.visual_script.is_none());

    // The same actions in another order, written by something else.
    std::fs::write(dialog.dir.path().join(SOURCE), RUNNER).unwrap();
    dialog.until(ready(RUNNER));
    dialog.until(|editor| editor.debugger.actions.is_empty());
    assert_eq!(dialog.saved(), []);
}

#[test]
fn saved_marks_come_back_after_a_restart() {
    let mut dialog = Dialog::new();
    dialog.open_file();
    dialog.press("events[0].actions[1].then[0]@");
    assert_eq!(dialog.saved(), [mark("events[0].actions[1].then[0]")]);
    let path = dialog.editor.path.clone();
    dialog.editor = open(&path);
    dialog.until(|editor| {
        editor
            .assets
            .as_ref()
            .is_some_and(|assets| assets.ready_script("runner").is_some())
    });
    dialog.editor.command(Action::Play);
    dialog.until(|editor| editor.visual_script.is_some());
    dialog.shows("Stopped at On Update › If › Then › Log");
}

#[test]
fn an_ai_client_marks_an_action_and_reads_the_stop_on_it() {
    let mut dialog = Dialog::new();
    let guards = json!({
        "expected_session_token": "scene",
        "expected_revision": dialog.editor.session.revision().to_string(),
    });
    let hash = dialog
        .editor
        .assets
        .as_ref()
        .unwrap()
        .asset_info("runner")
        .unwrap()
        .hash
        .clone()
        .unwrap();
    let mut set = guards.clone();
    set["operation"] = "set".into();
    set["asset_id"] = "runner".into();
    set["action"] = "events[0].actions[1].then[0]".into();
    set["enabled"] = true.into();
    set["expected_source_hash"] = "ab".repeat(32).into();
    let send = |editor: &mut ComponentWorkspace, args: &serde_json::Value| {
        editor.ai_command("scene", "script_debugger_breakpoint", args)
    };
    assert_eq!(
        send(&mut dialog.editor, &set)["error"]["code"],
        "stale_source_hash"
    );
    set["expected_source_hash"] = hash.into();
    let mut missing = set.clone();
    missing["action"] = "events[0].actions[9]".into();
    assert_eq!(
        send(&mut dialog.editor, &missing)["error"]["code"],
        "breakpoint_settings"
    );
    let mut both = set.clone();
    both["line"] = "3".into();
    assert_eq!(
        send(&mut dialog.editor, &both)["error"]["code"],
        "invalid_arguments"
    );
    assert_eq!(send(&mut dialog.editor, &set)["result"]["changed"], true);
    assert_eq!(dialog.saved(), [mark("events[0].actions[1].then[0]")]);

    let inspect = |editor: &mut ComponentWorkspace, args: &serde_json::Value| {
        editor.ai_command("scene", "script_debugger_inspect", args)["result"].clone()
    };
    let point = inspect(&mut dialog.editor, &guards)["breakpoints"][0].clone();
    assert_eq!(point["action"], "events[0].actions[1].then[0]");
    assert_eq!(point["action_title"], "On Update › If › Then › Log");
    assert_eq!(point["path"], SOURCE);

    dialog.editor.command(Action::Play);
    dialog.until(|editor| editor.runtime.debug_snapshot().is_some());
    let summary = inspect(&mut dialog.editor, &guards);
    assert_eq!(summary["stop"]["action"], "events[0].actions[1].then[0]");
    let mut pinned = guards.clone();
    pinned["expected_run_id"] = summary["run_id"].clone();
    pinned["expected_stop_id"] = summary["stop"]["stop_id"].clone();
    let page = inspect(&mut dialog.editor, &pinned);
    assert_eq!(page["action_title"], "On Update › If › Then › Log");
    assert_eq!(page["frames"][0]["action"], "events[0].actions[1].then[0]");

    let mut remove = guards.clone();
    remove["operation"] = "remove".into();
    remove["asset_id"] = "runner".into();
    remove["action"] = "events[0].actions[1].then[0]".into();
    assert_eq!(send(&mut dialog.editor, &remove)["result"]["changed"], true);
    assert_eq!(dialog.saved(), []);
}
