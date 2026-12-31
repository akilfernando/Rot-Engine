use super::super::Host;
use super::*;
use rot_behavior::play_check::{CheckIdentity, PlayCheck};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ScriptSourceKind,
};
use rot_scene::{input::ActionFrame, BehaviorBinding, BindingTarget, Session, StateValue};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// A scratch folder under `target/tmp`, removed when dropped.
pub(crate) fn scratch() -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    tempfile::Builder::new()
        .prefix("play-check-suite-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap()
}

/// A test project: scenes are added with `scene`, checks with `check`.
pub(crate) struct Project {
    pub folder: tempfile::TempDir,
    pub root: PathBuf,
}

impl Project {
    pub(crate) fn new() -> Self {
        let folder = scratch();
        let root = folder.path().join("Game");
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        Self { folder, root }
    }

    /// Save a scene of three cubes. With `lua`, the cube `center` runs that
    /// script from `Assets/<name>.lua`.
    pub(crate) fn scene(&self, name: &str, lua: Option<&str>) {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(rot_scene::Scene::demo()).unwrap()).unwrap();
        if let Some(lua) = lua {
            let script = self.root.join("Assets").join(format!("{name}.lua"));
            std::fs::write(&script, lua).unwrap();
            let (store, _) = rot_assets::AssetStore::open_project(&self.root).unwrap();
            let source = format!("Assets/{name}.lua");
            let id = store
                .infos()
                .find(|info| info.source == source)
                .unwrap()
                .id
                .clone();
            let owner = scene.objects[1].id.clone();
            scene.objects[1].components.push(ComponentInstance {
                id: format!("{name}-script"),
                enabled: true,
                kind: Component::Script {
                    source_kind: Some(ScriptSourceKind::Asset),
                    movement: Default::default(),
                    binding: BehaviorBinding {
                        target: BindingTarget::Object(owner),
                        source_id: id,
                        enabled: true,
                        properties: Default::default(),
                        commands: Default::default(),
                        state_defaults: Default::default(),
                    },
                },
            });
        }
        scene
            .save_new(self.root.join(format!("{name}.scene.json")))
            .unwrap();
    }

    fn identity(&self, name: &str) -> CheckIdentity {
        let path = self.root.join(format!("{name}.scene.json"));
        let (store, _) = rot_assets::AssetStore::open_project(&self.root).unwrap();
        let session = ComponentSession::open(&path).unwrap();
        let snapshot = Snapshot {
            saved: session.saved_pin().unwrap(),
            path,
            assets: Some(Arc::new(store.play_snapshot())),
            project: ProjectDirectory::capture(&self.root),
        };
        match execute(snapshot, Work::Capture, Arc::default()).unwrap() {
            Completion::Captured(identity) => identity,
            _ => panic!("expected a captured identity"),
        }
    }

    /// Save a check that runs `ticks` empty frames and expects that tick.
    pub(crate) fn check(&self, name: &str, ticks: usize, expected_tick: f64) {
        let case = PlayCheck {
            scene_load: None,
            format: check::FORMAT.into(),
            version: check::VERSION,
            name: format!("{name} check"),
            identity: self.identity(name),
            frames: vec![ActionFrame::default(); ticks],
            expectations: vec![Expectation {
                select: Selection::Tick,
                comparison: Comparison::Equals {
                    expected: StateValue::Number(expected_tick),
                    tolerance: None,
                },
            }],
        };
        let path = check::sidecar_path(&self.root.join(format!("{name}.scene.json")));
        std::fs::write(path, case.encode().unwrap()).unwrap();
    }

    /// Every file under the project with its bytes and modification time.
    pub(crate) fn files(&self) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
        fn walk(dir: &Path, files: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let meta = entry.metadata().unwrap();
                if meta.is_dir() {
                    walk(&entry.path(), files);
                } else {
                    let bytes = std::fs::read(entry.path()).unwrap();
                    files.insert(entry.path(), (bytes, meta.modified().unwrap()));
                }
            }
        }
        let mut files = BTreeMap::new();
        walk(&self.root, &mut files);
        files
    }

    pub(crate) fn run(&self, only: Option<&str>) -> Suite {
        run_project(
            &self.root,
            only,
            Some(self.folder.path()),
            &Arc::default(),
            |_| {},
        )
        .unwrap()
    }
}

/// Three scenes: one passing check, one failing expectation, one without.
pub(crate) fn three_scenes() -> Project {
    let project = Project::new();
    for name in ["a-pass", "b-fail", "c-none"] {
        project.scene(name, None);
    }
    project.check("a-pass", 3, 3.0);
    project.check("b-fail", 3, 5.0);
    project
}

fn statuses(suite: &Suite) -> Vec<(&str, Outcome)> {
    suite
        .scenes
        .iter()
        .map(|scene| (scene.scene.as_str(), scene.status))
        .collect()
}

#[test]
fn run_all_reports_pass_failure_and_no_check_without_touching_the_project() {
    let project = three_scenes();
    let before = project.files();
    let mut seen = Vec::new();
    let suite = run_project(
        &project.root,
        None,
        Some(project.folder.path()),
        &Arc::default(),
        |step| match step {
            Progress::Started { index, total, name } => {
                seen.push(format!("{} of {total} {name}", index + 1))
            }
            Progress::Finished(status) => seen.push(status.label().into()),
        },
    )
    .unwrap();
    assert_eq!(
        statuses(&suite),
        [
            ("a-pass.scene.json", Outcome::Passed),
            ("b-fail.scene.json", Outcome::Failed),
            ("c-none.scene.json", Outcome::NoCheck),
        ]
    );
    assert_eq!(
        seen,
        [
            "1 of 3 a-pass.scene.json",
            "Passed",
            "2 of 3 b-fail.scene.json",
            "Failed",
            "3 of 3 c-none.scene.json",
            "No check",
        ]
    );
    let failed = &suite.scenes[1];
    assert_eq!(
        failed.failures,
        [Failure {
            assertion: 1,
            selection: "Completed Tick".into(),
            expected: "5".into(),
            actual: "3".into(),
            tick: Some(3),
            world_position: None,
        }]
    );
    assert_eq!(failed.check.as_deref(), Some("b-fail check"));
    assert_eq!(failed.completed_tick, Some(3));
    assert!(suite.failed() && !suite.cancelled);
    assert_eq!(
        suite.text(),
        "Passed        a-pass.scene.json · a-pass check\n\
         Failed        b-fail.scene.json · b-fail check · \
         Assertion 1 · Completed Tick: expected 5, actual 3, tick 3\n\
         No check      c-none.scene.json\n\
         1 passed, 1 failed, 1 without a check\n"
    );
    assert_eq!(project.files(), before, "a run must not change the project");
    // The scratch copy is gone.
    let left: Vec<_> = std::fs::read_dir(project.folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["Game"]);

    let only = project.run(Some("a-pass.scene.json"));
    assert_eq!(statuses(&only), [("a-pass.scene.json", Outcome::Passed)]);
    assert!(!only.failed());
    let missing = run_project(
        &project.root,
        Some("z.scene.json"),
        None,
        &Arc::default(),
        |_| {},
    )
    .unwrap_err();
    assert_eq!(missing.exit, EXIT_UNREADABLE);
}

/// The dry run could not tune a jump from a failed check: it named the
/// object but gave no tick and no position. Here `right` sits at local
/// (2, 0, 0) under `left`, which is raised to (0, 1, 0).
#[test]
fn a_failed_object_assertion_reports_its_tick_and_world_position() {
    let project = Project::new();
    let mut scene =
        ComponentScene::from_legacy(&Session::new(rot_scene::Scene::demo()).unwrap()).unwrap();
    let left = scene.objects[0].id.clone();
    let right = scene.objects[2].id.clone();
    scene.objects[0].transform.translation = [0.0, 1.0, 0.0];
    scene.objects[2].parent = Some(left);
    scene
        .save_new(project.root.join("jump.scene.json"))
        .unwrap();
    let case = PlayCheck {
        scene_load: None,
        format: check::FORMAT.into(),
        version: check::VERSION,
        name: "jump check".into(),
        identity: project.identity("jump"),
        frames: vec![ActionFrame::default(); 3],
        expectations: vec![
            Expectation {
                select: Selection::ObjectEnabled {
                    object_id: right.clone(),
                },
                comparison: Comparison::Equals {
                    expected: StateValue::Bool(false),
                    tolerance: None,
                },
            },
            Expectation {
                select: Selection::Tick,
                comparison: Comparison::Equals {
                    expected: StateValue::Number(3.0),
                    tolerance: None,
                },
            },
        ],
    };
    let sidecar = check::sidecar_path(&project.root.join("jump.scene.json"));
    std::fs::write(sidecar, case.encode().unwrap()).unwrap();
    let suite = project.run(None);
    let scene = &suite.scenes[0];
    assert_eq!(scene.status, Outcome::Failed);
    let json = serde_json::to_value(scene).unwrap();
    assert_eq!(
        json["failures"],
        serde_json::json!([{
            "assertion": 1, "selection": format!("Object Enabled {right}"),
            "expected": "false", "actual": "true",
            "tick": 3, "world_position": [2.0, 1.0, 0.0]
        }])
    );
    let results = &json["report"]["results"];
    assert_eq!(results[0]["tick"], 3);
    assert_eq!(
        results[0]["world_position"],
        serde_json::json!([2.0, 1.0, 0.0])
    );
    // A passing assertion reads as it did before.
    let mut keys: Vec<_> = results[1].as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "actual",
            "actual_truncated",
            "expectation",
            "index",
            "passed"
        ]
    );
    assert!(
        suite.text().contains(&format!(
            "Assertion 1 · Object Enabled {right}: expected false, actual true, \
             tick 3, world position (2, 1, 0)\n"
        )),
        "{}",
        suite.text()
    );
}

#[test]
fn a_filtered_scene_load_check_copies_its_destination_and_detects_a_saved_edit() {
    let project = Project::new();
    project.scene(
        "start",
        Some(r#"return { on_update = function(_, _, _, host) host.load_scene("other.scene.json") end }"#),
    );
    project.scene("other", None);
    let start = project.root.join("start.scene.json");
    let other = project.root.join("other.scene.json");
    let mut other_document: Value =
        serde_json::from_slice(&std::fs::read(&other).unwrap()).unwrap();
    other_document["scene"]["id"] = json!("other-room");
    std::fs::write(&other, serde_json::to_vec(&other_document).unwrap()).unwrap();
    let session = ComponentSession::open(&start).unwrap();
    let directory = ProjectDirectory::capture(&project.root).unwrap();
    directory
        .edit_build_scenes(vec![
            ("start.scene.json".into(), session.scene().id.clone()),
            ("other.scene.json".into(), "other-room".into()),
        ])
        .unwrap();
    let (store, _) = rot_assets::AssetStore::open_project(&project.root).unwrap();
    let before_capture = project.files();
    let completion = execute(
        Snapshot {
            saved: session.saved_pin().unwrap(),
            path: start.clone(),
            assets: Some(Arc::new(store.play_snapshot())),
            project: Ok(directory),
        },
        Work::CaptureSceneLoad {
            file: "other.scene.json".into(),
            previous_scene_id: None,
        },
        Arc::default(),
    )
    .unwrap();
    let Completion::CapturedSceneLoad(identity, scene_load) = completion else {
        panic!("expected a captured destination");
    };
    assert_eq!(project.files(), before_capture);
    let case = PlayCheck {
        format: check::FORMAT.into(),
        version: check::VERSION,
        name: "Reach other room".into(),
        identity,
        scene_load: Some(scene_load),
        frames: vec![ActionFrame::default()],
        expectations: Vec::new(),
    };
    std::fs::write(check::sidecar_path(&start), case.encode().unwrap()).unwrap();
    assert!(!check::sidecar_path(&other).exists());
    let before_run = project.files();
    let suite = project.run(Some("start.scene.json"));
    assert_eq!(statuses(&suite), [("start.scene.json", Outcome::Passed)]);
    let load = suite.scenes[0]
        .report
        .as_ref()
        .unwrap()
        .scene_load
        .as_ref()
        .unwrap();
    assert_eq!(load.actual.file, "other.scene.json");
    assert_eq!(load.actual.scene_id, "other-room");
    assert_eq!(load.transition_frame, Some(1));
    assert_eq!(project.files(), before_run);

    other_document["scene"]["objects"][0]["name"] = json!("Edited in the other room");
    std::fs::write(&other, serde_json::to_vec(&other_document).unwrap()).unwrap();
    let suite = project.run(Some("start.scene.json"));
    assert_eq!(statuses(&suite), [("start.scene.json", Outcome::Stale)]);
    assert!(suite.scenes[0]
        .diagnostic
        .as_deref()
        .unwrap()
        .contains("Destination other.scene.json changed"));
    assert!(suite.scenes[0].report.is_none());
}

#[test]
fn stale_checks_and_script_errors_fail_with_their_reason() {
    let project = Project::new();
    for name in ["a-pass", "b-fail", "c-none", "d-stale"] {
        project.scene(name, None);
    }
    // Adding a Lua asset changes every scene's resources, so it comes first.
    project.scene(
        "e-error",
        Some("return {on_update = function(o, p, dt, h)\n  local x = 1\n  error(\"boom\")\nend}\n"),
    );
    project.check("a-pass", 3, 3.0);
    project.check("b-fail", 3, 5.0);
    project.check("d-stale", 2, 2.0);
    project.check("e-error", 2, 2.0);
    // Change the saved scene after the check was captured.
    let path = project.root.join("d-stale.scene.json");
    let mut scene = ComponentScene::open(&path).unwrap();
    scene.objects[0].transform.translation = [9.0, 0.0, 0.0];
    std::fs::remove_file(&path).unwrap();
    scene.save_new(&path).unwrap();
    let before = project.files();

    let suite = project.run(None);
    let stale = &suite.scenes[3];
    assert_eq!(stale.status, Outcome::Stale);
    assert!(
        stale.diagnostic.as_deref().unwrap().contains("scene"),
        "{stale:?}"
    );
    let error = &suite.scenes[4];
    assert_eq!(error.status, Outcome::ScriptError, "{error:?}");
    let script = error.script.as_ref().unwrap();
    assert_eq!(script.file, "Assets/e-error.lua");
    assert_eq!(script.line, Some(3));
    assert!(script.asset.is_some());
    assert!(
        error.line().contains("Assets/e-error.lua:3"),
        "{}",
        error.line()
    );
    assert!(error.line().contains("boom"), "{}", error.line());
    assert_eq!(
        suite.summary(),
        "1 passed, 3 failed, 1 without a check",
        "stale counts as a failure"
    );

    let entries = suite.console_entries();
    assert_eq!(entries.len(), 4);
    assert!(entries[..3]
        .iter()
        .all(|entry| entry.level == crate::console::Level::Error));
    let located = entries[2].location.as_ref().unwrap();
    assert_eq!(
        (located.path.as_str(), located.line),
        ("Assets/e-error.lua", 3)
    );
    assert_eq!(
        entries[3].text,
        "Play Checks: 1 passed, 3 failed, 1 without a check"
    );
    assert_eq!(project.files(), before, "a run must not change the project");

    let json = suite.json();
    assert_eq!(json["summary"]["failed"], 3);
    assert_eq!(json["scenes"][4]["status"], "script_error");
    assert_eq!(json["scenes"][4]["script"]["file"], "Assets/e-error.lua");
    assert_eq!(json["scenes"][4]["report"]["status"], "script_error");
    assert_eq!(json["scenes"][2]["status"], "no_check");
    assert!(json["scenes"][2].get("report").is_none());

    let diagnostic = stale.diagnostic.as_deref().unwrap().to_owned();
    let ctx = egui::Context::default();
    let mut host = Host::default();
    host.open(None);
    host.showing_suite = true;
    host.suite.finish(Ok(suite));
    paint(&ctx, &mut host);
    paint(&ctx, &mut host);
    let texts = paint(&ctx, &mut host);
    assert!(texts.iter().any(|text| text == &diagnostic), "{texts:?}");
    assert!(texts
        .iter()
        .any(|text| text == Text::PlayChecksRefreshSaved.plain()));
}

#[test]
fn cancel_stops_inside_a_running_check_and_between_scenes() {
    let project = Project::new();
    project.scene(
        "a-spin",
        Some(
            "return {on_update = function(o, p, dt, h)\n  local x = 0\n  \
             for i = 1, 300000 do x = x + i end\n  return o\nend}\n",
        ),
    );
    project.check("a-spin", check::MAX_FRAMES, check::MAX_FRAMES as f64);
    project.scene("b-pass", None);
    project.check("b-pass", 1, 1.0);
    let cancel: Arc<AtomicBool> = Arc::default();
    let started = Instant::now();
    let suite = run_project(
        &project.root,
        None,
        Some(project.folder.path()),
        &cancel,
        |step| {
            if let Progress::Started { index: 0, .. } = step {
                let cancel = cancel.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(200));
                    cancel.store(true, Ordering::Release);
                });
            }
        },
    )
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "cancel must not wait for the deadline"
    );
    assert!(suite.cancelled);
    assert_eq!(
        statuses(&suite),
        [("a-spin.scene.json", Outcome::Cancelled)]
    );
    assert!(!suite.failed());
    assert_eq!(
        suite.summary(),
        "0 passed, 0 failed, 0 without a check · cancelled after 0 of 2 scenes"
    );

    // Cancelled between scenes: the first finishes, the second never starts.
    let cancel: Arc<AtomicBool> = Arc::default();
    let suite = run_project(
        &project.root,
        Some("b-pass.scene.json"),
        Some(project.folder.path()),
        &cancel,
        |step| {
            if let Progress::Finished(_) = step {
                cancel.store(true, Ordering::Release);
            }
        },
    )
    .unwrap();
    assert_eq!(statuses(&suite), [("b-pass.scene.json", Outcome::Passed)]);
    assert!(!suite.cancelled, "nothing was left to cancel");
    let three = three_scenes();
    let cancel: Arc<AtomicBool> = Arc::default();
    let suite = run_project(
        &three.root,
        None,
        Some(three.folder.path()),
        &cancel,
        |step| {
            if let Progress::Finished(_) = step {
                cancel.store(true, Ordering::Release);
            }
        },
    )
    .unwrap();
    assert!(suite.cancelled);
    assert_eq!(statuses(&suite), [("a-pass.scene.json", Outcome::Passed)]);
}

#[test]
fn project_without_checks_needs_no_scratch_copy() {
    let project = Project::new();
    project.scene("title", None);
    let suite = project.run(None);
    assert_eq!(statuses(&suite), [("title.scene.json", Outcome::NoCheck)]);
    assert!(!suite.failed());
    let error = run_project(
        &project.root.join("missing"),
        None,
        None,
        &Arc::default(),
        |_| {},
    )
    .unwrap_err();
    assert_eq!(error.exit, EXIT_UNREADABLE);
}

fn paint(ctx: &egui::Context, host: &mut Host) -> Vec<String> {
    let texts = paint_with(ctx, host, Vec::new());
    texts.into_iter().map(|(text, _)| text).collect()
}

/// Paint one frame with these events: each text and its middle.
fn paint_with(
    ctx: &egui::Context,
    host: &mut Host,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960., 900.),
            )),
            events,
            ..Default::default()
        },
        |_| {
            host.show(ctx, None, &Default::default(), |_| {
                panic!("Run All prepares its own snapshot")
            })
        },
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((
                text.galley.job.text.clone(),
                text.visual_bounding_rect().center(),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn dialog_lists_the_tests_after_the_scenes() {
    let project = Project::new();
    project.scene("hall", None);
    std::fs::create_dir(project.root.join("Tests")).unwrap();
    std::fs::write(
        project.root.join("Tests/hall.lua"),
        "return { scene = 'hall.scene.json', tests = {\nWaits = function(t)\nprint('here')\nt:wait_ticks(3)\nt:expect_equal(t:tick(), 4)\nend } }",
    )
    .unwrap();
    let ctx = egui::Context::default();
    let mut host = Host::default();
    host.open(None);
    host.showing_suite = true;
    host.suite.finish(Ok(project.run(None)));
    let mut texts = Vec::new();
    for _ in 0..3 {
        texts = paint(&ctx, &mut host);
    }
    let at = |wanted: &str| {
        let found = texts.iter().position(|text| text == wanted);
        found.unwrap_or_else(|| panic!("{wanted}: {texts:?}"))
    };
    assert!(at("hall.scene.json") < at("Waits"));
    assert!(at("Waits") < at("Tests/hall.lua:5"));
    assert!(at("Tests/hall.lua:5") < at("tick 3 · expected 4, got 3"));
    at("here");

    // A click on the place asks the editor to open it.
    let shown = paint_with(&ctx, &mut host, Vec::new());
    let (_, middle) = shown
        .iter()
        .find(|(text, _)| text == "Tests/hall.lua:5")
        .unwrap();
    let button = |pressed| egui::Event::PointerButton {
        pos: *middle,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    paint_with(&ctx, &mut host, vec![egui::Event::PointerMoved(*middle)]);
    paint_with(&ctx, &mut host, vec![button(true)]);
    paint_with(&ctx, &mut host, vec![button(false)]);
    let clicked = host.open_source.take().expect("the click opens the file");
    assert_eq!((clicked.path.as_str(), clicked.line), ("Tests/hall.lua", 5));
}

#[test]
fn dialog_lists_one_row_per_scene_and_notes_unsaved_changes() {
    let project = three_scenes();
    let ctx = egui::Context::default();
    let mut host = Host::default();
    host.open(None);
    host.scene_dirty = true;
    host.run_all_project = Some(Ok(project.root.clone()));
    host.run_all_requested = true;
    let mut texts = paint(&ctx, &mut host);
    assert!(host.suite.busy());
    for _ in 0..3 {
        texts = paint(&ctx, &mut host);
    }
    assert!(
        texts.iter().any(|text| text == "Preparing Play Checks…"),
        "{texts:?}"
    );
    assert!(texts.iter().any(|text| text == "Cancel Operation"));
    host.suite.progress = (1, 3);
    texts = paint(&ctx, &mut host);
    assert!(
        texts
            .iter()
            .any(|text| text == "Running Play Checks · 2 of 3"),
        "{texts:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while host.suite.busy() {
        assert!(Instant::now() < deadline, "Run All did not finish");
        std::thread::sleep(Duration::from_millis(5));
        host.poll();
    }
    for _ in 0..3 {
        texts = paint(&ctx, &mut host);
    }
    for expected in [
        "Unsaved changes in the open scene are not tested.",
        "1 passed, 1 failed, 1 without a check",
        "Passed",
        "a-pass.scene.json",
        "b-fail.scene.json",
        "Assertion 1 · Completed Tick · Fail",
        "Expected  5",
        "Actual  3",
        "Run All",
        "Run Saved Check",
    ] {
        assert!(
            texts.iter().any(|text| text == expected),
            "{expected}: {texts:?}"
        );
    }
    let entries = host.suite.take_console_entries();
    assert_eq!(entries.len(), 2);
    assert!(entries[0]
        .text
        .starts_with("Failed: b-fail.scene.json · b-fail check · Assertion 1"));
    assert!(host.suite.take_console_entries().is_empty(), "logged once");

    host.scene_dirty = false;
    host.run_all_project = Some(Err(Text::PlayChecksNoProject.plain().into()));
    host.dialog_action(&ctx, None, super::super::DialogAction::RunAll, |_| {
        Err("unused".into())
    });
    let texts = paint(&ctx, &mut host);
    assert!(!texts
        .iter()
        .any(|text| text == "Unsaved changes in the open scene are not tested."));
    assert!(texts
        .iter()
        .any(|text| text == "Open a project to run all of its Play Checks."));
}

#[test]
fn sample_opened_in_the_editor_runs_from_its_accepted_catalog() {
    // Opening a project writes `.rot-assets.json`, `.rot-cache` and the
    // accepted model generations in `.rot-models`; the copy needs all three.
    let folder = scratch();
    let root = folder.path().join("Canopy Crossing");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    crate::scene_editor::copy_canopy_sample(&sample, &root).unwrap();
    drop(rot_assets::AssetStore::open_project(&root).unwrap());
    assert!(root.join(".rot-models").is_dir());
    let suite = run_project(&root, None, Some(folder.path()), &Arc::default(), |_| {}).unwrap();
    let level = suite
        .scenes
        .iter()
        .find(|scene| scene.scene == "level-1.scene.json")
        .unwrap();
    assert_eq!(level.status, Outcome::Passed, "{level:?}");
}

#[test]
fn a_cancel_during_the_copy_of_the_checks_destinations_leaves_out_the_rest() {
    let project = Project::new();
    let names = ["a", "b", "x", "y"];
    for name in names {
        project.scene(name, None);
        let path = project.root.join(format!("{name}.scene.json"));
        let mut scene: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        scene["scene"]["id"] = json!(name);
        std::fs::write(&path, serde_json::to_vec(&scene).unwrap()).unwrap();
    }
    let listed = names.map(|name| (format!("{name}.scene.json"), name.to_owned()));
    let directory = ProjectDirectory::capture(&project.root).unwrap();
    directory.edit_build_scenes(listed.to_vec()).unwrap();
    // The check of a goes to x, the one of b to y.
    for (scene, destination) in [("a", "x"), ("b", "y")] {
        project.check(scene, 1, 1.0);
        let path = check::sidecar_path(&project.root.join(format!("{scene}.scene.json")));
        let mut case = PlayCheck::decode(&std::fs::read(&path).unwrap()).unwrap();
        case.scene_load = Some(check::ExpectedSceneLoad {
            file: format!("{destination}.scene.json"),
            scene_id: destination.into(),
            identity: project.identity(destination),
            build_scenes_sha256: check::build_scene_list_sha256(&listed),
        });
        std::fs::write(path, case.encode().unwrap()).unwrap();
    }
    let checked = ["a.scene.json".to_owned(), "b.scene.json".to_owned()];
    let fill = |name: &str, cancel: bool| {
        let target = project.folder.path().join(name);
        std::fs::create_dir(&target).unwrap();
        let (x, y) = (target.join("x.scene.json"), target.join("y.scene.json"));
        let cancelled = || cancel && x.exists();
        let checked = checked.iter().collect();
        let filled = fill_scratch(&directory, &target, &checked, &Plan::default(), &cancelled);
        (filled.unwrap(), x.exists(), y.exists())
    };
    assert_eq!(fill("whole", false), (true, true, true));
    assert_eq!(fill("part", true), (false, true, false));
}
