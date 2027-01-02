use super::*;
use crate::scene_editor::play_checks::suite::{self, tests::Project};
use rot_scene::component_scene::{ComponentSession, ObjectNode};
use std::{fs, time::Duration};

const PANEL: &str = "model-18eb37ac6676856a-0-node-0";
const RUN: &str = "Run on Current Scene";

/// An open project whose scene is edited and saved between runs. The Play
/// Checks dialog, with its results, stays the same throughout.
pub(in crate::scene_editor::play_checks) struct Bench {
    pub(in crate::scene_editor::play_checks) editor: ComponentWorkspace,
    ctx: egui::Context,
    pub(in crate::scene_editor::play_checks) size: egui::Vec2,
    pub(in crate::scene_editor::play_checks) path: PathBuf,
}

impl Bench {
    pub(in crate::scene_editor::play_checks) fn open(path: PathBuf) -> Self {
        let session = ComponentSession::open(&path).unwrap();
        let mut bench = Self {
            editor: ComponentWorkspace::new(path.clone(), session),
            ctx: egui::Context::default(),
            size: egui::vec2(1280., 800.),
            path,
        };
        bench.load_assets();
        bench
    }

    fn load_assets(&mut self) {
        while self.editor.assets_loading() {
            self.editor.poll_runtime(&self.ctx);
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// Show `session` in place of the open scene.
    pub(in crate::scene_editor::play_checks) fn show(
        &mut self,
        path: PathBuf,
        session: ComponentSession,
    ) {
        let host = std::mem::take(&mut self.editor.play_checks);
        self.editor = ComponentWorkspace::new(path.clone(), session);
        self.editor.play_checks = host;
        self.path = path;
        self.load_assets();
    }

    pub(in crate::scene_editor::play_checks) fn edited(
        &self,
        id: &str,
        edit: impl FnOnce(&mut ObjectNode),
    ) -> ComponentSession {
        let mut session = ComponentSession::open(&self.path).unwrap();
        let mut object = session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == id)
            .unwrap()
            .clone();
        edit(&mut object);
        session.put_object(session.revision(), object).unwrap();
        session
    }

    pub(in crate::scene_editor::play_checks) fn save_edit(
        &mut self,
        id: &str,
        edit: impl FnOnce(&mut ObjectNode),
    ) {
        let mut session = self.edited(id, edit);
        session.save(&self.path).unwrap();
        self.show(self.path.clone(), session);
    }

    pub(in crate::scene_editor::play_checks) fn sidecar(&self) -> Vec<u8> {
        fs::read(check::sidecar_path(&self.path)).unwrap()
    }

    fn start(&mut self, action: DialogAction) {
        let mut host = std::mem::take(&mut self.editor.play_checks);
        host.dialog_action(&self.ctx, Some(&self.path), action, |needs_assets| {
            self.editor.check_snapshot(needs_assets)
        });
        self.editor.play_checks = host;
    }

    fn finish(&mut self) -> Value {
        while self.editor.play_checks.active.is_some() {
            self.editor.play_checks.poll();
            thread::sleep(Duration::from_millis(2));
        }
        self.editor.play_checks.receipts.back().cloned().unwrap()
    }

    pub(in crate::scene_editor::play_checks) fn run(&mut self, action: DialogAction) -> Value {
        self.start(action);
        assert!(
            self.editor.play_checks.active.is_some(),
            "{:?}",
            self.editor.play_checks.latest_run
        );
        self.finish()
    }

    pub(in crate::scene_editor::play_checks) fn frame(
        &mut self,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            focused: true,
            events,
            ..Default::default()
        };
        let mut output = self
            .ctx
            .run_ui(input, |ui| self.editor.component_play_checks_ui(ui.ctx()));
        output.textures_delta.clear();
        output
    }

    /// What the open dialog shows once it has laid itself out.
    pub(in crate::scene_editor::play_checks) fn labels(&mut self) -> Vec<String> {
        self.editor.play_checks.open = true;
        for _ in 0..3 {
            self.frame(Vec::new());
        }
        self.frame(Vec::new())
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect()
    }

    pub(in crate::scene_editor::play_checks) fn shows(&mut self, text: &str) -> bool {
        self.labels().iter().any(|label| label == text)
    }

    /// Whether this text is drawn whole, inside the window and its own area.
    pub(in crate::scene_editor::play_checks) fn fits(&mut self, text: &str) -> bool {
        self.labels();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, self.size);
        let shapes = self.frame(Vec::new()).shapes;
        shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::Text(drawn) if drawn.galley.job.text == text => {
                let rect = egui::Rect::from_min_size(drawn.pos, drawn.galley.size());
                !drawn.galley.elided && shape.clip_rect.intersect(screen).contains_rect(rect)
            }
            _ => false,
        })
    }

    /// Tab to the named button and press Enter. False if Tab never gets there.
    pub(in crate::scene_editor::play_checks) fn press_by_keyboard(&mut self, name: &str) -> bool {
        let key = |key, pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        self.labels();
        for _ in 0..40 {
            let output = self.frame(vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)]);
            let reached = output.platform_output.events.iter().any(|event| {
                matches!(event, egui::output::OutputEvent::FocusGained(info)
                    if info.label.as_deref() == Some(name))
            });
            if reached {
                self.frame(vec![
                    key(egui::Key::Enter, true),
                    key(egui::Key::Enter, false),
                ]);
                return true;
            }
        }
        false
    }
}

fn rot_yard() -> (tempfile::TempDir, Bench) {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-yard");
    let scratch = suite::tests::scratch();
    let project = scratch.path().join("Rot Yard");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    let bench = Bench::open(project.join("lift.scene.json"));
    (scratch, bench)
}

fn dim_beacon(object: &mut ObjectNode) {
    for component in &mut object.components {
        if let Component::Light { intensity, .. } = &mut component.kind {
            *intensity += 0.5;
            return;
        }
    }
    panic!("the beacon has a light");
}

fn rename(object: &mut ObjectNode) {
    object.name.push_str(" edited");
}

fn room(lua: Option<&str>) -> (Project, Bench) {
    let project = Project::new();
    project.scene("room", lua);
    project.check("room", 12, 12.);
    let bench = Bench::open(project.root.join("room.scene.json"));
    (project, bench)
}

fn first_object(bench: &Bench) -> String {
    bench.editor.play_check_workspace().0.scene().objects[0]
        .id
        .clone()
}

#[test]
fn a_light_edit_can_be_tried_on_the_current_scene_and_a_moved_object_fails() {
    let (_scratch, mut bench) = rot_yard();
    let saved = bench.sidecar();
    let fresh = bench.run(DialogAction::Run);
    assert_eq!(fresh["report"]["status"], "passed", "{fresh}");
    assert_eq!(fresh.get("current_scene"), None);
    assert!(!bench.shows(RUN));

    bench.save_edit("gate-beacon", dim_beacon);
    let stale = bench.run(DialogAction::Run);
    assert_eq!(stale["report"]["status"], "stale", "{stale}");
    assert_eq!(stale["can_run_current_scene"], true);
    assert_eq!(stale["scene_file"], "lift.scene.json");
    assert_eq!(stale.get("current_scene"), None);

    assert!(bench.press_by_keyboard(RUN));
    let trial = bench.finish();
    assert_eq!(trial["report"]["status"], "passed", "{trial}");
    assert_eq!(trial["current_scene"], true);
    assert_eq!(trial["scene_file"], "lift.scene.json");
    let case = PlayCheck::decode(&saved).unwrap();
    let results = trial["report"]["results"].as_array().unwrap();
    assert_eq!(results.len(), case.expectations.len());
    for (result, expected) in results.iter().zip(&case.expectations) {
        assert_eq!(result["expectation"], json!(expected));
    }
    assert_eq!(trial["report"]["completed_tick"], case.frames.len());
    for text in [
        "Passed",
        Text::PlayChecksCurrentSceneOnly.plain(),
        Text::PlayChecksRefreshSaved.plain(),
        RUN,
    ] {
        assert!(bench.shows(text), "missing {text}");
    }
    assert_eq!(bench.sidecar(), saved);

    // A pass on the current scene leaves the saved check out of date.
    let strict = bench.run(DialogAction::Run);
    assert_eq!(strict["report"]["status"], "stale", "{strict}");

    bench.save_edit(PANEL, |panel| panel.transform.translation[1] += 1.0);
    bench.run(DialogAction::Run);
    let failed = bench.run(DialogAction::RunCurrentScene);
    assert_eq!(failed["report"]["status"], "assertion_failed", "{failed}");
    assert_eq!(failed["current_scene"], true);
    let labels = bench.labels();
    for prefix in ["Assertion failed", "Expected  (3, 1.2", "Actual  (3, 2.2"] {
        assert!(
            labels.iter().any(|label| label.starts_with(prefix)),
            "missing {prefix}: {labels:?}"
        );
    }
    assert_eq!(bench.sidecar(), saved);

    // After another edit the same result runs again, without a strict run.
    bench.save_edit(PANEL, |panel| panel.transform.translation[1] -= 1.0);
    assert!(bench.press_by_keyboard(RUN));
    assert_eq!(bench.finish()["report"]["status"], "passed");
    assert_eq!(bench.sidecar(), saved);
}

#[test]
fn a_dirty_scene_or_a_check_that_is_current_is_not_tried() {
    let (_project, mut bench) = room(None);
    let saved = bench.sidecar();
    let id = first_object(&bench);
    bench.run(DialogAction::Run);
    let current = bench.run(DialogAction::RunCurrentScene);
    assert_eq!(current["state"], "failed", "{current}");
    assert_eq!(
        current["diagnostic"],
        Text::PlayChecksAlreadyCurrent.plain()
    );
    assert!(bench.shows(Text::PlayChecksCurrentSceneFailed.plain()));

    bench.save_edit(&id, rename);
    bench.run(DialogAction::Run);
    let unsaved = bench.edited(&id, rename);
    bench.show(bench.path.clone(), unsaved);
    let receipts = bench.editor.play_checks.receipts.len();
    assert!(bench.shows(RUN));
    assert!(!bench.press_by_keyboard(RUN), "the button is off");
    bench.start(DialogAction::RunCurrentScene);
    assert!(bench.editor.play_checks.active.is_none());
    assert!(matches!(
        &bench.editor.play_checks.latest_run,
        Some(Err(error)) if error.contains("Save the scene")
    ));
    assert_eq!(bench.editor.play_checks.receipts.len(), receipts);
    assert_eq!(bench.sidecar(), saved);
}

#[test]
fn changed_inputs_and_resources_are_recounted_when_the_run_starts() {
    let lua = "return {on_update = function(o) return o end}";
    let (project, mut bench) = room(Some(lua));
    let saved = bench.sidecar();
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    let offered = bench.run(DialogAction::Run);
    assert_eq!(offered["can_run_current_scene"], true, "{offered}");

    // The result offers a run; the input map changes before it starts.
    let actions: rot_scene::input::ActionMap = serde_json::from_value(json!({
        "jump": {"kind": {"type": "button", "keys": ["space"]}}
    }))
    .unwrap();
    rot_scene::input::write_project_actions(&project.root, &actions).unwrap();
    let refused = bench.run(DialogAction::RunCurrentScene);
    assert_eq!(refused["report"]["status"], "stale", "{refused}");
    assert_eq!(refused["current_scene"], true);
    assert!(refused["report"]["diagnostic"]
        .as_str()
        .unwrap()
        .contains("scene/source, input map"));
    assert!(!bench.shows(Text::PlayChecksCurrentSceneOnly.plain()));
    assert!(bench.shows(Text::PlayChecksCurrentSceneFailed.plain()));
    assert!(!bench.shows(RUN));
    let strict = bench.run(DialogAction::Run);
    assert_eq!(strict["report"]["status"], "stale");
    assert_eq!(strict.get("can_run_current_scene"), None, "{strict}");
    rot_scene::input::write_project_actions(&project.root, &Default::default()).unwrap();

    bench.run(DialogAction::Run);
    fs::write(project.root.join("Assets/room.lua"), format!("{lua} -- 2")).unwrap();
    let session = ComponentSession::open(&bench.path).unwrap();
    bench.show(bench.path.clone(), session);
    let refused = bench.run(DialogAction::RunCurrentScene);
    assert_eq!(refused["report"]["status"], "stale", "{refused}");
    assert!(refused["report"]["diagnostic"]
        .as_str()
        .unwrap()
        .contains("resources"));
    assert_eq!(bench.sidecar(), saved);
}

#[test]
fn a_check_that_loads_another_scene_is_not_tried() {
    let (_project, mut bench) = room(None);
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    let mut case = PlayCheck::decode(&bench.sidecar()).unwrap();
    case.scene_load = Some(check::ExpectedSceneLoad {
        file: "next.scene.json".into(),
        scene_id: "next".into(),
        identity: case.identity.clone(),
        build_scenes_sha256: "a".repeat(64),
    });
    let routed = case.encode().unwrap();
    fs::write(check::sidecar_path(&bench.path), &routed).unwrap();
    let strict = bench.run(DialogAction::Run);
    assert_eq!(strict["report"]["status"], "stale", "{strict}");
    assert_eq!(strict.get("can_run_current_scene"), None);
    assert!(!bench.shows(RUN));
    let refused = bench.run(DialogAction::RunCurrentScene);
    assert_eq!(refused["state"], "failed", "{refused}");
    assert_eq!(refused["diagnostic"], Text::PlayChecksOneSceneOnly.plain());
    assert_eq!(bench.sidecar(), routed);
}

#[test]
fn another_scene_neither_shows_nor_starts_this_scenes_trial() {
    let (project, mut bench) = room(None);
    project.scene("hall", None);
    let (room, hall) = (bench.path.clone(), project.root.join("hall.scene.json"));
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    bench.run(DialogAction::Run);

    // The scene changes while the run is under way.
    bench.start(DialogAction::RunCurrentScene);
    bench.show(hall.clone(), ComponentSession::open(&hall).unwrap());
    let trial = bench.finish();
    assert_eq!(trial["report"]["status"], "passed", "{trial}");
    assert_eq!(trial["scene_file"], "room.scene.json");
    assert!(!bench.shows("Passed"));
    assert!(!bench.shows(RUN));
    bench.start(DialogAction::RunCurrentScene);
    assert!(bench.editor.play_checks.active.is_none());
    assert_eq!(
        bench.editor.play_checks.latest_run,
        Some(Err(Text::PlayChecksOtherScene.plain().into()))
    );

    bench.show(room.clone(), ComponentSession::open(&room).unwrap());
    bench.run(DialogAction::Run);
    bench.run(DialogAction::RunCurrentScene);
    assert!(bench.shows("Passed"));
}

#[test]
fn a_cancelled_trial_says_so_and_an_outside_edit_stops_it() {
    let (_project, mut bench) = room(None);
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    let cancelled = execute(
        bench.editor.check_snapshot(true).unwrap(),
        Work::RunCurrentScene,
        Arc::new(AtomicBool::new(true)),
    );
    assert!(matches!(
        cancelled,
        Ok(Completion::Refused {
            status: "cancelled",
            ..
        })
    ));

    let snapshot = bench.editor.check_snapshot(true).unwrap();
    let mut outside = bench.edited(&id, rename);
    outside.save(&bench.path).unwrap();
    assert!(matches!(
        execute(snapshot, Work::RunCurrentScene, Arc::default()),
        Ok(Completion::Refused {
            status: "stale",
            ..
        })
    ));
}

#[test]
fn run_all_still_fails_a_scene_whose_trial_passed() {
    let (project, mut bench) = room(None);
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    bench.run(DialogAction::Run);
    let trial = bench.run(DialogAction::RunCurrentScene);
    assert_eq!(trial["report"]["status"], "passed", "{trial}");
    let suite = suite::run_project(
        &project.root,
        None,
        Some(project.folder.path()),
        &Arc::default(),
        |_| {},
    )
    .unwrap();
    assert_eq!(suite.scenes[0].status, suite::Outcome::Stale);
}

/// The guards an app read from the open scene, with these changes.
fn app_arguments(bench: &Bench, changes: Value) -> Value {
    let (session, store) = bench.editor.play_check_workspace();
    let mut arguments = json!({
        "expected_session_token": "token",
        "expected_revision": session.revision().to_string(),
        "expected_asset_revision": asset_revision(store).to_string(),
    });
    for (name, value) in changes.as_object().unwrap() {
        arguments[name] = value.clone();
    }
    arguments
}

fn app_start(bench: &mut Bench, changes: Value) -> Value {
    let arguments = app_arguments(bench, changes);
    bench
        .editor
        .ai_command("token", "play_check_start", &arguments)
}

/// The app's answer to its start, and what inspect says at the end.
fn app_run(bench: &mut Bench, changes: Value) -> (Value, Value) {
    let started = app_start(bench, changes);
    assert_eq!(started["ok"], true, "{started}");
    bench.finish();
    let inspected = bench.editor.ai_command(
        "token",
        "play_check_inspect",
        &json!({"operation_id": started["result"]["operation_id"], "details": true}),
    );
    assert_eq!(inspected["ok"], true, "{inspected}");
    (started["result"].clone(), inspected["result"].clone())
}

#[test]
fn an_app_tries_a_check_on_the_current_scene_only_when_it_asks() {
    let (project, mut bench) = room(None);
    let saved = bench.sidecar();
    let id = first_object(&bench);
    bench.save_edit(&id, rename);

    for changes in [json!({}), json!({"current_scene": false})] {
        let (started, strict) = app_run(&mut bench, changes);
        assert_eq!(started.get("current_scene"), None, "{started}");
        assert_eq!(strict["report"]["status"], "stale", "{strict}");
        assert_eq!(strict["can_run_current_scene"], true);
    }
    let (started, trial) = app_run(&mut bench, json!({"current_scene": true}));
    for receipt in [&started, &trial] {
        assert_eq!(receipt["current_scene"], true, "{receipt}");
        assert_eq!(receipt["scene_file"], "room.scene.json");
    }
    assert_eq!(trial["report"]["status"], "passed", "{trial}");
    assert_eq!(trial["report"]["results"][0]["passed"], true);
    assert!(bench.shows(Text::PlayChecksCurrentSceneOnly.plain()));

    // A check that fails names what it expected and found.
    let mut case = PlayCheck::decode(&saved).unwrap();
    case.expectations[0].comparison = Comparison::Equals {
        expected: StateValue::Number(11.),
        tolerance: None,
    };
    let failing = case.encode().unwrap();
    fs::write(check::sidecar_path(&bench.path), &failing).unwrap();
    let (_, failed) = app_run(&mut bench, json!({"current_scene": true}));
    assert_eq!(failed["report"]["status"], "assertion_failed", "{failed}");
    let row = &failed["report"]["results"][0];
    assert_eq!(row["expectation"]["comparison"]["expected"]["value"], 11.);
    assert_eq!(row["actual"]["value"], 12.);

    // More than the scene changed.
    let actions: rot_scene::input::ActionMap = serde_json::from_value(json!({
        "jump": {"kind": {"type": "button", "keys": ["space"]}}
    }))
    .unwrap();
    rot_scene::input::write_project_actions(&project.root, &actions).unwrap();
    let (_, refused) = app_run(&mut bench, json!({"current_scene": true}));
    assert_eq!(refused["report"]["status"], "stale", "{refused}");
    assert_eq!(refused["current_scene"], true);
    assert_eq!(bench.sidecar(), failing);
}

#[test]
fn an_app_with_old_guards_starts_no_run_on_the_current_scene() {
    let (_project, mut bench) = room(None);
    let saved = bench.sidecar();
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    for (changes, code) in [
        (json!({"expected_session_token": "old"}), "stale_session"),
        (json!({"expected_revision": "99"}), "stale_revision"),
        (
            json!({"expected_asset_revision": "99"}),
            "stale_asset_revision",
        ),
        (json!({"current_scene": "true"}), "invalid_arguments"),
        (json!({"current_scene": null}), "invalid_arguments"),
    ] {
        let mut arguments = json!({"current_scene": true});
        for (name, value) in changes.as_object().unwrap() {
            arguments[name] = value.clone();
        }
        let refused = app_start(&mut bench, arguments);
        assert_eq!(refused["error"]["code"], code, "{refused}");
    }
    let unsaved = bench.edited(&id, rename);
    bench.show(bench.path.clone(), unsaved);
    let refused = app_start(&mut bench, json!({"current_scene": true}));
    assert_eq!(
        refused["error"]["code"], "play_check_unavailable",
        "{refused}"
    );
    assert!(bench.editor.play_checks.active.is_none());
    assert!(bench.editor.play_checks.receipts.is_empty());
    assert_eq!(bench.sidecar(), saved);
}

/// The sizes of a half-width editor, also at UI scale 1.5.
pub(in crate::scene_editor::play_checks) const SMALL: [egui::Vec2; 2] =
    [egui::vec2(960., 1080.), egui::vec2(640., 720.)];

#[test]
fn the_offer_and_the_result_fit_a_small_window() {
    let (_project, mut bench) = room(None);
    let id = first_object(&bench);
    bench.save_edit(&id, rename);
    bench.run(DialogAction::Run);
    for size in SMALL {
        bench.size = size;
        assert!(bench.fits(RUN), "{size}");
    }
    bench.run(DialogAction::RunCurrentScene);
    for size in SMALL {
        bench.size = size;
        for text in [RUN, Text::PlayChecksCurrentSceneOnly.plain()] {
            assert!(bench.fits(text), "{text} at {size}");
        }
    }
}
