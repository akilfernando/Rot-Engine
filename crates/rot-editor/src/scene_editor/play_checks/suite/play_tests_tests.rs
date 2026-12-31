//! Play tests in Run All and `rot-editor --test`.
use super::super::tests::Project;
use super::super::{run_project, Outcome, Progress, Suite};
use super::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

/// The cube `center` goes up 0.1 a tick while "up" is held, to 1.
const LIFT: &str = r#"return {on_update = function(transform, _, _, host)
    if host.button("up").held and transform.translation[2] < 0.95 then
        transform.translation[2] = transform.translation[2] + 0.1
    end
end}"#;

/// Two scenes in Scenes in Build: "lift", and "end" with the ID "last".
fn project() -> Project {
    let project = Project::new();
    project.scene("lift", Some(LIFT));
    project.scene("end", None);
    let path = project.root.join("end.scene.json");
    edit(&path, |scene| scene["scene"]["id"] = json!("last"));
    let lift: Value =
        serde_json::from_slice(&std::fs::read(project.root.join("lift.scene.json")).unwrap())
            .unwrap();
    ProjectDirectory::capture(&project.root)
        .unwrap()
        .edit_build_scenes(vec![
            (
                "lift.scene.json".into(),
                lift["scene"]["id"].as_str().unwrap().into(),
            ),
            ("end.scene.json".into(), "last".into()),
        ])
        .unwrap();
    edit(&project.root.join(".rot-project.json"), |settings| {
        settings["actions"] = json!({"up": {"kind": {"type": "button", "keys": ["w"]}}});
        settings["variables"] = json!([{"name": "floors", "type": "number", "default": 2}]);
    });
    std::fs::create_dir(project.root.join("Tests")).unwrap();
    project
}

fn edit(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    change(&mut value);
    std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

fn write(project: &Project, file: &str, text: &str) {
    std::fs::write(project.root.join("Tests").join(file), text).unwrap();
}

/// Tests that start in `scene`, each `["name"] = function(t) ... end,`.
fn file(scene: &str, tests: &str) -> String {
    format!("return {{ scene = \"{scene}.scene.json\", tests = {{\n{tests}\n}} }}")
}

fn rows(suite: &Suite) -> Vec<(&str, Option<&str>, Outcome)> {
    suite
        .tests
        .iter()
        .map(|test| (test.file.as_str(), test.test.as_deref(), test.status))
        .collect()
}

const PASSES: &str = r#"["Goes up"] = function(t)
    t:press("up")
    t:wait_until(function() return t:object("center").position[2] > 0.9 end, 1)
end,"#;

#[test]
fn every_test_has_a_row_after_the_checks_and_a_bad_file_stops_no_other() {
    let project = project();
    project.check("end", 2, 2.0);
    write(&project, "a-broken.lua", "return {\n  scene = = 1\n}");
    write(
        &project,
        "b-lift.lua",
        &file(
            "lift",
            &format!(
                "{PASSES}\n[\"Stops at 1\"] = function(t)\nprint(\"holding\")\nt:press(\"up\")\nt:wait_ticks(20)\nt:expect_near(t:object(\"center\").position[2], 3, 0.01, \"height\")\nend,\n[\"Not one\"] = 5,"
            ),
        ),
    );
    write(&project, "c-empty.lua", &file("lift", ""));
    write(
        &project,
        "d-lost.lua",
        &file("attic", "[\"Is there\"] = function(t) end,"),
    );
    // Neither is a test file.
    write(&project, "notes.txt", "return 1");
    std::fs::create_dir(project.root.join("Tests/more.lua")).unwrap();
    let before = project.files();
    let suite = project.run(None);
    assert_eq!(project.files(), before, "a run must not change the project");
    assert_eq!(
        rows(&suite),
        [
            ("Tests/a-broken.lua", None, Outcome::ScriptError),
            ("Tests/b-lift.lua", None, Outcome::Failed),
            ("Tests/b-lift.lua", Some("Goes up"), Outcome::Passed),
            ("Tests/b-lift.lua", Some("Stops at 1"), Outcome::Failed),
            ("Tests/c-empty.lua", None, Outcome::Failed),
            ("Tests/d-lost.lua", Some("Is there"), Outcome::Failed),
        ],
        "{}",
        suite.text()
    );
    assert_eq!(suite.tests[0].line, Some(2));
    let failed = &suite.tests[3];
    assert_eq!((failed.tick, failed.line), (Some(20), Some(10)));
    let text = suite.text();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines[0], "Passed        end.scene.json · end check");
    assert_eq!(lines[1], "No check      lift.scene.json");
    assert!(lines[2].starts_with("Script error  Tests/a-broken.lua:2 · "));
    assert!(lines[3].contains("\"Not one\" needs a function"), "{text}");
    assert_eq!(lines[4], "Passed        Tests/b-lift.lua · Goes up");
    assert!(
        lines[5].starts_with("Failed        Tests/b-lift.lua:10 · Stops at 1 · tick 20 · height: "),
        "{text}"
    );
    assert!(lines[5].contains("expected 3"), "{text}");
    assert_eq!(lines[6], "              holding");
    assert!(lines[7].contains("This file has no tests."), "{text}");
    assert!(
        lines[8].contains("no scene named attic.scene.json"),
        "{text}"
    );
    assert_eq!(lines[9], "2 passed, 5 failed, 1 without a check");
    assert!(suite.failed());

    let json = suite.json();
    assert_eq!(
        json["summary"],
        json!({"scenes": 2, "passed": 1, "failed": 0, "no_check": 1,
            "tests": {"passed": 1, "failed": 5}})
    );
    assert_eq!(
        json["tests"][2],
        json!({"file": "Tests/b-lift.lua", "test": "Goes up", "scene": "lift.scene.json",
            "status": "passed", "tick": suite.tests[2].tick})
    );
    assert_eq!(json["tests"][3]["expected"], "3 within 0.01");
    assert_eq!(json["tests"][3]["output"], json!(["holding"]));

    let entries = suite.console_entries();
    let texts: Vec<_> = entries.iter().map(|entry| entry.text.as_str()).collect();
    assert_eq!(texts.len(), 7, "{texts:?}");
    assert_eq!(texts[2], "Tests/b-lift.lua · Stops at 1: holding");
    assert!(texts[3].starts_with("Failed: Tests/b-lift.lua:10 · Stops at 1"));
    let place = |index: usize| {
        let location = entries[index].location.as_ref().unwrap();
        format!("{}:{}", location.path, location.line)
    };
    assert_eq!(place(0), "Tests/a-broken.lua:2");
    assert_eq!(place(3), "Tests/b-lift.lua:10");
    assert_eq!(place(4), "Tests/c-empty.lua:1");
}

#[test]
fn an_error_in_the_game_names_its_script_and_line_in_whichever_scene() {
    let project = project();
    std::fs::write(
        project.root.join("Assets/lift.lua"),
        r#"return {on_update = function(_, _, _, host)
    if host.frame() == 3 then host.load_scene("end") end
end}"#,
    )
    .unwrap();
    // The scene "end" runs a script that fails in its second tick.
    project.scene(
        "fails",
        Some("return {on_update = function(_, _, _, host)\n  if host.frame() == 2 then\n    error(\"no cable\") end\nend}"),
    );
    let fails = project.root.join("fails.scene.json");
    let end = project.root.join("end.scene.json");
    std::fs::rename(fails, &end).unwrap();
    edit(&end, |scene| scene["scene"]["id"] = json!("last"));
    write(
        &project,
        "cable.lua",
        &file(
            "lift",
            "[\"Holds\"] = function(t)\nt:wait_ticks(4)\nt:expect_equal(t:scene(), \"end.scene.json\")\nt:wait_ticks(9)\nend,",
        ),
    );
    let suite = project.run(None);
    let test = &suite.tests[0];
    assert_eq!(test.status, Outcome::ScriptError, "{test:?}");
    assert_eq!((test.tick, test.line), (Some(4), Some(5)));
    let script = test.script.as_ref().unwrap();
    assert_eq!(
        (script.file.as_str(), script.line),
        ("Assets/fails.lua", Some(3))
    );
    let message = test.message.as_deref().unwrap();
    assert!(message.contains("Assets/fails.lua:3"), "{message}");
    assert!(!message.contains("file-lua"), "{message}");
    // The Console opens the script that failed.
    let entries = suite.console_entries();
    let location = entries[0].location.as_ref().unwrap();
    assert_eq!(
        (location.path.as_str(), location.line),
        ("Assets/fails.lua", 3)
    );
    assert!(location.asset.is_some());
}

#[test]
fn a_test_plays_with_the_projects_scenes_variables_and_languages() {
    let project = project();
    std::fs::write(
        project.root.join("Assets/lift.lua"),
        r#"return {on_update = function(_, _, _, host)
    if host.frame() == 2 then
        host.vars.set("floors", host.vars.get("floors") + #host.locale.text("bell"))
        host.load_scene("end")
    end
end}"#,
    )
    .unwrap();
    std::fs::write(project.root.join("strings.csv"), "key,en\nbell,Ding\n").unwrap();
    let test = "[\"Arrives\"] = function(t)\nt:wait_ticks(2)\nt:expect_equal(t:scene(), \"end.scene.json\")\nt:expect_equal(t:variable(\"floors\"), 6)\nend,";
    write(&project, "a.lua", &file("lift", test));
    let suite = project.run(None);
    assert_eq!(suite.tests[0].status, Outcome::Passed, "{:?}", suite.tests);

    // A listed scene that is gone fails the test that goes there, by name.
    std::fs::remove_file(project.root.join("end.scene.json")).unwrap();
    write(&project, "b.lua", &file("lift", PASSES));
    let suite = project.run(None);
    let message = suite.tests[0].message.as_deref().unwrap();
    assert!(
        message.starts_with("Couldn't load end.scene.json. "),
        "{message}"
    );
    assert_eq!(suite.tests.len(), 2);
}

#[test]
fn a_run_uses_the_default_configurations_scenes() {
    let project = project();
    std::fs::write(
        project.root.join("Assets/lift.lua"),
        "return {on_update = function(_, _, _, host) host.load_scene(\"end\") end}",
    )
    .unwrap();
    edit(&project.root.join(".rot-project.json"), |settings| {
        settings["configurations"] = json!({"chosen": "Demo", "list": [{"name": "Demo",
            "scenes": [{"file": "lift.scene.json", "scene_id": "demo"}]}]});
    });
    let test = "[\"Leaves\"] = function(t)\nt:wait_ticks(1)\nt:expect_equal(t:scene(), \"end.scene.json\")\nend,";
    write(&project, "a.lua", &file("lift", test));
    let suite = project.run(None);
    assert_eq!(suite.tests[0].status, Outcome::Passed, "{:?}", suite.tests);
}

#[test]
fn one_scene_runs_its_own_tests_and_warns_of_files_it_cannot_place() {
    let project = project();
    write(&project, "broken.lua", "return 5");
    write(
        &project,
        "end.lua",
        &file("end", "[\"Rests\"] = function(t) end,"),
    );
    write(&project, "lift.lua", &file("lift", PASSES));
    let suite = project.run(Some("end.scene.json"));
    assert_eq!(
        rows(&suite),
        [("Tests/end.lua", Some("Rests"), Outcome::Passed)]
    );
    assert!(!suite.failed());
    assert_eq!(suite.warnings.len(), 1, "{:?}", suite.warnings);
    assert!(suite.warnings[0].starts_with("Tests/broken.lua"));
}

#[test]
fn cancel_ends_a_test_within_a_tick_and_starts_no_other() {
    let project = project();
    let waits = "[\"A\"] = function(t) end,\n[\"B\"] = function(t) t:wait(500) end,\n[\"C\"] = function(t) end,";
    write(&project, "waits.lua", &file("lift", waits));
    let cancel: Arc<AtomicBool> = Arc::default();
    let mut seen = Vec::new();
    let scratch: PathBuf = project.folder.path().into();
    let suite = run_project(
        &project.root,
        None,
        Some(&scratch),
        &cancel,
        |step| match step {
            Progress::Started { index, total, name } => {
                seen.push(format!("{} of {total} {name}", index + 1));
                if name.ends_with("· B") {
                    cancel.store(true, Ordering::Release);
                }
            }
            Progress::Finished(status) => seen.push(status.label().into()),
        },
    )
    .unwrap();
    assert_eq!(
        seen[4..],
        [
            "3 of 5 Tests/waits.lua · A",
            "Passed",
            "4 of 5 Tests/waits.lua · B",
            "Cancelled"
        ]
    );
    assert_eq!(suite.tests[1].tick, Some(0));
    assert!(suite.cancelled && !suite.failed());
    assert_eq!(
        suite.summary(),
        "1 passed, 0 failed, 2 without a check · cancelled after 3 of 5 scenes and tests"
    );
}

#[test]
fn an_error_in_a_kept_script_opens_the_file_it_came_from() {
    let project = project();
    std::fs::write(
        project.root.join("Assets/lift.lua"),
        r#"return {
  on_start = function(_, _, host) host.keep(host.self) end,
  on_update = function(_, _, _, host)
    if host.frame() ~= 2 then return end
    if host.globals.left then
      error("no cable") end
    host.globals.left = true
    host.load_scene("end")
  end}"#,
    )
    .unwrap();
    // The other scene has a script of its own under the same prepared ID.
    project.scene("rests", Some("return {on_start = function() end}"));
    let end = project.root.join("end.scene.json");
    std::fs::rename(project.root.join("rests.scene.json"), &end).unwrap();
    edit(&end, |scene| scene["scene"]["id"] = json!("last"));
    write(
        &project,
        "a.lua",
        &file("lift", "[\"Holds\"] = function(t) t:wait_ticks(9) end,"),
    );
    let suite = project.run(None);
    let test = &suite.tests[0];
    assert_eq!(test.status, Outcome::ScriptError, "{test:?}");
    let script = test.script.as_ref().unwrap();
    assert_eq!(
        (script.file.as_str(), script.line),
        ("Assets/lift.lua", Some(6)),
        "{test:?}"
    );
    let message = test.message.as_deref().unwrap();
    assert!(message.contains("Assets/lift.lua:6"), "{message}");
    assert!(!message.contains("file-lua"), "{message}");
    let entries = suite.console_entries();
    let location = entries[0].location.as_ref().unwrap();
    assert_eq!(location.path, "Assets/lift.lua");
    assert!(location.asset.is_some());
}

#[test]
fn a_damaged_language_table_is_one_warning_and_the_tests_go_on() {
    for name in ["strings.csv", "localized-assets.csv"] {
        let project = project();
        std::fs::write(project.root.join(name), "nothing,of,use\n\"").unwrap();
        write(&project, "a.lua", &file("lift", PASSES));
        write(&project, "b.lua", &file("lift", PASSES));
        let suite = project.run(None);
        assert!(!suite.failed(), "{}", suite.text());
        assert_eq!(suite.tests.len(), 2);
        assert_eq!(suite.warnings.len(), 1, "{:?}", suite.warnings);
        assert!(
            suite.warnings[0].contains(name),
            "{name}: {:?}",
            suite.warnings
        );
        let entries = suite.console_entries();
        let warned = entries
            .iter()
            .filter(|entry| entry.level == crate::console::Level::Warning);
        let warned: Vec<_> = warned.map(|entry| &entry.text).collect();
        assert_eq!(warned, [&suite.warnings[0]]);
    }
}

#[test]
fn a_press_of_the_start_button_goes_to_its_scene() {
    let project = project();
    // The Start Button may lead to a scene that is not in Scenes in Build.
    project.scene("hall", None);
    let hall = project.root.join("hall.scene.json");
    edit(&hall, |scene| scene["scene"]["id"] = json!("hall"));
    let set = |scene_id: &str| {
        edit(&project.root.join(".rot-project.json"), |settings| {
            settings["startup_transition"] = json!({"action_id": "up",
                "target_scene": {"file": "hall.scene.json", "scene_id": scene_id}});
        });
    };
    set("hall");
    let body = |start: &str| {
        file(
            start,
            "[\"Starts\"] = function(t)\nt:wait_ticks(2)\nt:press(\"up\")\nt:wait_ticks(1)\nprint(t:scene())\nend,",
        )
    };
    write(&project, "a.lua", &body("lift"));
    // The button works in the first scene of the game only.
    write(&project, "b.lua", &body("end"));
    let suite = project.run(None);
    assert!(!suite.failed(), "{}", suite.text());
    assert_eq!(suite.tests[0].output, ["hall.scene.json"]);
    assert_eq!(suite.tests[1].output, ["end.scene.json"]);

    // As in Play, a route that cannot be used is an error once it is taken.
    set("other");
    let suite = project.run(None);
    let test = &suite.tests[0];
    assert_eq!(test.status, Outcome::ScriptError, "{test:?}");
    assert_eq!((test.tick, test.line), (Some(2), Some(5)));
    let message = test.message.as_deref().unwrap();
    assert!(
        message.starts_with("Couldn't follow the Start Button. "),
        "{message}"
    );
    assert_eq!(suite.tests[1].status, Outcome::Passed);
}

#[test]
fn a_cancelled_run_reads_no_more_test_files() {
    let project = project();
    write(&project, "a.lua", "while true do end");
    write(&project, "b.lua", &file("lift", PASSES));
    let scenes = ["lift.scene.json".to_owned()];
    let read = |cancelled| {
        let cancel = Arc::new(AtomicBool::new(cancelled));
        Plan::read(&project.root, &scenes, None, &cancel).len()
    };
    assert_eq!((read(false), read(true)), (2, 0));
}

#[test]
fn a_cancel_stops_the_copy_of_the_project() {
    use super::super::{copy_file, fill_scratch, COPY_PART};
    let project = project();
    write(&project, "a.lua", &file("lift", PASSES));
    std::fs::create_dir(project.root.join("Assets/more")).unwrap();
    std::fs::write(project.root.join("Assets/more/notes.txt"), "text").unwrap();
    let scenes = ["lift.scene.json".to_owned()];
    let directory = ProjectDirectory::capture(&project.root).unwrap();
    let plan = Plan::read(&project.root, &scenes, None, &Arc::default());
    let fill = |name: &str, cancelled: bool| {
        let target = project.folder.path().join(name);
        std::fs::create_dir(&target).unwrap();
        let filled = fill_scratch(&directory, &target, &Default::default(), &plan, &|| {
            cancelled
        });
        (filled.unwrap(), target)
    };
    let (filled, whole) = fill("whole", false);
    assert!(filled);
    assert_eq!(
        std::fs::read_to_string(whole.join("Assets/more/notes.txt")).unwrap(),
        "text"
    );
    let (filled, part) = fill("part", true);
    assert!(!filled, "a cancel is no error of the project");
    let bytes: u64 = std::fs::read_dir(&part)
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap())
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .sum();
    assert_eq!(bytes, 0);
    assert!(!part.join("Assets").exists());

    // Files longer than one part, and of exactly one, arrive whole.
    for length in [COPY_PART, COPY_PART + 3] {
        let (from, to) = (part.join("from"), part.join("to"));
        let mut bytes = vec![7; length as usize];
        *bytes.last_mut().unwrap() = 9;
        std::fs::write(&from, &bytes).unwrap();
        copy_file(&from, &to, &|| false).unwrap();
        assert!(std::fs::read(&to).unwrap() == bytes, "{length}");
    }
}

#[test]
fn a_cancel_during_the_copy_of_the_tests_scenes_leaves_out_the_rest() {
    use super::super::fill_scratch;
    let project = project();
    std::fs::write(project.root.join("strings.csv"), "key,en\n").unwrap();
    write(&project, "a.lua", &file("lift", PASSES));
    let scenes = ["lift.scene.json".to_owned()];
    let directory = ProjectDirectory::capture(&project.root).unwrap();
    let plan = Plan::read(&project.root, &scenes, None, &Arc::default());
    let target = project.folder.path().join("part");
    std::fs::create_dir(&target).unwrap();
    // Cancelled once the first of them is there, and not before.
    let first = target.join("end.scene.json");
    let filled = fill_scratch(&directory, &target, &Default::default(), &plan, &|| {
        first.exists()
    });
    assert!(!filled.unwrap());
    assert!(target.join("Assets").is_dir() && first.exists());
    for rest in ["lift.scene.json", "strings.csv"] {
        assert!(!target.join(rest).exists(), "{rest}");
    }
}

#[test]
fn a_game_in_a_test_loads_assets_by_address_in_every_scene() {
    let project = project();
    std::fs::write(
        project.root.join("Assets/Floor.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 0 1\nf 1 3 2\n",
    )
    .unwrap();
    let load = |then: &str| {
        format!(
            "return {{on_start = function(_, _, host)
                host.assets.load('room/floor', function(asset, problem)
                    if problem then error(problem) end
                    host.vars.set('floors', host.vars.get('floors') + 1)
                    {then}
                end, {{ticks = 2}})
            end}}"
        )
    };
    std::fs::write(
        project.root.join("Assets/lift.lua"),
        load("host.load_scene('end')"),
    )
    .unwrap();
    project.scene("loads", Some(&load("")));
    let end = project.root.join("end.scene.json");
    std::fs::rename(project.root.join("loads.scene.json"), &end).unwrap();
    edit(&end, |scene| scene["scene"]["id"] = json!("last"));
    // The Inspector writes an address into the asset's sidecar.
    edit(&project.root.join("Assets/Floor.obj.rotmeta"), |entry| {
        entry["address"] = json!("room/floor")
    });
    let test = "[\"Loads\"] = function(t)\nt:wait_ticks(9)\nt:expect_equal(t:scene(), \"end.scene.json\")\nt:expect_equal(t:variable(\"floors\"), 4)\nend,";
    write(&project, "a.lua", &file("lift", test));
    let suite = project.run(None);
    assert!(!suite.failed(), "{}", suite.text());
    assert_eq!(suite.tests[0].status, Outcome::Passed);
}
