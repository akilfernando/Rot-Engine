//! Creating a play test and opening a failed one at its line.
use super::*;
use crate::scene_editor::play_check_suite::tests::Project;
use rot_scene::component_scene::ComponentSession;

fn editor(project: &Project) -> ComponentWorkspace {
    let path = project.root.join("hall.scene.json");
    ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap())
}

#[test]
fn a_created_test_is_new_each_time_and_passes_as_written() {
    let project = Project::new();
    project.scene("hall", None);
    let mut editor = editor(&project);
    editor.create_play_test();
    editor.create_play_test();
    let entry = editor.console.entries().last().unwrap();
    assert_eq!(entry.text, "Created Tests/play-test-2.lua");
    assert!(is_play_test(entry.location.as_ref().unwrap()));
    let suite = project.run(None);
    let rows: Vec<_> = suite.tests.iter().map(|test| test.file.as_str()).collect();
    assert_eq!(rows, ["Tests/play-test-2.lua", "Tests/play-test.lua"]);
    assert!(!suite.failed(), "{}", suite.text());
}

#[test]
fn a_created_test_does_not_follow_a_blocked_folder() {
    let project = Project::new();
    project.scene("hall", None);
    std::fs::write(project.root.join("Tests"), "mine").unwrap();
    let mut editor = editor(&project);
    editor.create_play_test();
    let entry = editor.console.entries().last().unwrap();
    assert_eq!(entry.level, Level::Warning);
    assert!(entry.text.contains("Tests"), "{}", entry.text);
    let kept = std::fs::read_to_string(project.root.join("Tests")).unwrap();
    assert_eq!(kept, "mine");
}

#[test]
fn a_starter_names_a_scene_with_quotes() {
    let source = starter("it's \"one\".scene.json");
    let file =
        rot_behavior::play_test::inspect_play_tests("Tests/a.lua", &source, &Default::default())
            .unwrap();
    assert_eq!(file.scene, "it's \"one\".scene.json");
}

/// The command itself, so that Windows is held to its paths too.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn the_code_editor_gets_the_test_file_and_the_line() {
    let project = Project::new();
    project.scene("hall", None);
    let folder = project.root.join("Tests");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("hall.lua"), "return 5").unwrap();
    let mut editor = editor(&project);
    let location = Location {
        path: "Tests/hall.lua".into(),
        line: 3,
        asset: None,
    };
    let file = std::path::absolute(folder.join("hall.lua")).unwrap();
    let file = file.to_str().unwrap().to_owned();
    for (args, expected) in [
        (
            vec!["-g", "{file}:{line}"],
            vec!["-g".to_owned(), format!("{file}:3")],
        ),
        (vec!["+{line}", "{file}"], vec!["+3".to_owned(), file]),
    ] {
        editor.workspace.prefs.external_editor = crate::behavior_files::LaunchSpec {
            executable: "code-editor".into(),
            args: args.into_iter().map(str::to_owned).collect(),
        };
        let command = editor.play_test_command(&location).unwrap();
        assert_eq!(command.get_program(), "code-editor");
        let sent: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        assert_eq!(sent, expected);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_failed_test_opens_its_file_at_the_line() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    let project = Project::new();
    project.scene("hall", None);
    std::fs::create_dir(project.root.join("Tests")).unwrap();
    std::fs::write(
        project.root.join("Tests/hall.lua"),
        "return { scene = 'hall.scene.json', tests = {\nWaits = function(t)\nt:expect(false) end } }",
    )
    .unwrap();
    let launcher = project.folder.path().join("test-editor");
    // Written under another name first, so a reader never sees half of it.
    std::fs::write(
        &launcher,
        "#!/bin/sh\nprintf '%s' \"$2\" > \"$1/part\" && mv \"$1/part\" \"$1/opened.txt\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut editor = editor(&project);
    editor.workspace.prefs.external_editor = crate::behavior_files::LaunchSpec {
        executable: launcher,
        args: vec!["{workspace}".into(), "{file}:{line}".into()],
    };
    let entries = project.run(None).console_entries();
    editor.open_console_source(entries[0].location.clone().unwrap());
    let opened = project.root.join("opened.txt");
    let until = Instant::now() + Duration::from_secs(30);
    while !opened.exists() {
        assert!(Instant::now() < until, "the editor was not started");
        std::thread::sleep(Duration::from_millis(5));
    }
    let root = std::path::absolute(&project.root).unwrap();
    assert_eq!(
        std::fs::read_to_string(opened).unwrap(),
        format!("{}:3", root.join("Tests/hall.lua").display())
    );

    // A file that is gone says so.
    std::fs::remove_file(project.root.join("Tests/hall.lua")).unwrap();
    editor.open_console_source(entries[0].location.clone().unwrap());
    let last = editor.console.entries().last().unwrap();
    assert!(
        last.text.starts_with("Couldn't open Tests/hall.lua:3."),
        "{}",
        last.text
    );
}
