//! `rot-editor --build` runs the dialog's capture, staging and publication.
use super::tests::{executable_fixture, EXPECTED_GAME_NOTICES};
use super::*;
use rot_scene::{component_scene::ComponentScene, Scene, Session};
use std::time::Duration;

pub(super) fn player_fixture(folder: &Path) -> PathBuf {
    let player = folder.join(PLAYER);
    fs::write(&player, b"fixture player").unwrap();
    executable_fixture(&player, 0o755);
    player
}

/// A copy of the Canopy Crossing sample: Startup Scene, Start Transition and
/// four Scenes in Build.
fn canopy(scratch: &Path) -> PathBuf {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let project = scratch.join("Canopy Crossing");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    project
}

pub(super) fn small_project(scratch: &Path) -> PathBuf {
    let project = unassigned_project(scratch);
    super::tests::keep_previous_saves(&project, "Small Game");
    project
}

/// A project with only `scene.json` and no Project Settings.
fn unassigned_project(scratch: &Path) -> PathBuf {
    let project = scratch.join("Small Game");
    fs::create_dir_all(project.join("Assets")).unwrap();
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(project.join("scene.json")).unwrap();
    project
}

pub(super) fn headless(
    project: &Path,
    destination: &Path,
    archive: bool,
    player: &Path,
) -> Result<ProjectBuild, ProjectBuildError> {
    build_project(
        project,
        destination,
        archive,
        player,
        &AtomicBool::new(false),
        |_| {},
    )
}

/// Every file under `root` by relative path, with its bytes and whether it
/// is executable.
pub(super) fn tree(root: &Path) -> BTreeMap<PathBuf, (Vec<u8>, bool)> {
    let mut files = BTreeMap::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let metadata = path.symlink_metadata().unwrap();
            if metadata.is_dir() {
                pending.push(path);
                continue;
            }
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                metadata.permissions().mode() & 0o111 != 0
            };
            #[cfg(windows)]
            let executable = false;
            files.insert(
                path.strip_prefix(root).unwrap().to_owned(),
                (fs::read(&path).unwrap(), executable),
            );
        }
    }
    files
}

#[test]
fn command_line_build_matches_the_dialog_byte_for_byte() {
    let scratch = tempfile::tempdir().unwrap();
    let project = canopy(scratch.path());
    let player = player_fixture(scratch.path());

    // The dialog's path: Build opened over the Startup Scene.
    let title = project.join("title.scene.json");
    let session = ComponentSession::open(&title).unwrap();
    let (assets, issues) = AssetStore::open_project(&project).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut ui = BuildUi::default();
    let observed = super::super::project_startup::ProjectDirectory::capture(&project)
        .unwrap()
        .observe();
    ui.open(&title, &session.scene().id, observed);
    if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
        ui.startup = Some(StartupSelection::Ready(
            result.recv_timeout(Duration::from_secs(60)).unwrap(),
        ));
    }
    let dialog = scratch.path().join("Dialog Build");
    ui.capture_project_request(&session, Some(&assets))
        .unwrap()
        .publish_output(
            &dialog,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();

    let command_line = scratch.path().join("Command Line Build");
    let built = headless(&project, &command_line, false, &player).unwrap();
    assert_eq!(built.path, command_line.canonicalize().unwrap());
    assert_eq!(built.scenes, 4);
    assert!(!built.archive);

    let expected = tree(&dialog);
    assert!(expected.contains_key(Path::new(SCENE_CATALOG_NAME)));
    assert!(expected.contains_key(Path::new(STARTUP_TRANSITION_NAME)));
    let actual = tree(&command_line);
    for (name, bytes) in EXPECTED_GAME_NOTICES {
        let (actual, executable) = actual
            .get(Path::new(name))
            .unwrap_or_else(|| panic!("missing {name} at the game root"));
        assert!(actual == bytes, "{name} differs from its source");
        assert!(!executable, "{name} should be a plain text file");
    }
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (path, file) in &expected {
        assert!(actual[path] == *file, "{} differs", path.display());
    }
}

#[test]
fn new_project_title_matches_build_and_relocated_player_without_renaming_saves() {
    use super::super::project_startup::Observation;

    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let player = player_fixture(root);
    let name = "Hop – 夜";
    project_picker::create_basic_project(root, name);
    let project = root.join("Moved");
    fs::rename(root.join(name), &project).unwrap();
    let path = project.join("scene.json");
    let session = ComponentSession::open(&path).unwrap();
    assert_eq!(session.scene().id, "main");
    let key = Observation::read(&project)
        .unwrap()
        .build_game_key()
        .unwrap();

    let check = |folder: &str, title: &str, window: &str| {
        let mut ui = BuildUi::default();
        ui.open(&path, &session.scene().id, Observation::read(&project));
        assert_eq!(ui.inspect()["player_window"]["title"], window);

        let output = root.join("out");
        headless(&project, &output, false, &player).unwrap();
        let moved = root.join(folder);
        fs::rename(output, &moved).unwrap();
        let game = CreationManifest::load(&rot_app::ResourceRoot::new(&moved).unwrap()).unwrap();
        assert_eq!(game.title, title);
        assert_eq!(game.player.effective_title(&game.title), window);
        assert_eq!(game.game_name.as_deref(), Some(key.as_str()));
    };
    check("Initial", name, name);
    let set_name = |title| {
        Observation::read(&project)
            .unwrap()
            .set_player_window(PlayerWindow {
                title,
                ..Default::default()
            })
            .unwrap();
    };
    set_name(Some("Hop Higher".into()));
    check("Override", "Hop Higher", "Hop Higher");
    set_name(None);
    check("Cleared", "main", "Rot Engine | main");
}

#[test]
fn games_with_equal_names_keep_separate_saves_through_rebuild_move_and_fork() {
    use crate::scene_editor::project_startup::{GameIdentity, Observation};
    use rot_support::save_data::SaveStore;

    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let profile = root.join("Profile");
    fs::create_dir(&profile).unwrap();
    let player = player_fixture(root);
    let assign = |project: &Path| {
        Observation::read(project)
            .unwrap()
            .set_game_identity(GameIdentity::fresh().unwrap())
            .unwrap();
    };
    let new_demo = |name: &str| {
        let parent = root.join(name);
        let source = unassigned_project(&parent);
        let demo = parent.join("Demo");
        fs::rename(source, &demo).unwrap();
        assign(&demo);
        let settings = Observation::read(&demo).unwrap();
        let mut player = settings.player_window().unwrap().clone();
        player.saves.version = 2;
        player.saves.notice_edits = true;
        settings.set_player_window(player).unwrap();
        demo
    };
    let first = new_demo("Forest");
    let second = new_demo("Island");
    let play = |project: &Path, build: &str, expected: Option<u64>, score: u64| {
        let destination = root.join(build);
        let settings = project.join(".rot-project.json");
        let prior = fs::read(&settings).unwrap();
        headless(project, &destination, false, &player).unwrap();
        assert_eq!(fs::read(settings).unwrap(), prior);
        let resources = rot_app::ResourceRoot::new(&destination).unwrap();
        let game = CreationManifest::load(&resources).unwrap();
        let raw = game.game_name.as_deref().unwrap();
        assert!(raw.starts_with("rot/"));
        let key = game.save_game_name();
        let observed = Observation::read(project).unwrap();
        assert_eq!(observed.build_game_key().unwrap(), raw);
        assert_eq!(observed.discovery_name().as_deref(), Some(key.as_str()));
        let store = SaveStore::for_game(&profile, &key)
            .unwrap()
            .with_rules(game.player.saves.rules(&key));
        let mut slot = store.load("default").unwrap();
        assert_eq!(slot.version, 2);
        assert!(!slot.edited);
        assert_eq!(slot.data.get("score").and_then(|v| v.as_u64()), expected);
        slot.data.insert("score".into(), score.into());
        store.write("default", &slot.revision, &slot.data).unwrap();
        key
    };

    let a = play(&first, "A", None, 14);
    let b = play(&second, "B", None, 55);
    assert_ne!(a, b);
    let renamed = root.join("Moved project");
    fs::rename(first, &renamed).unwrap();
    assert_eq!(play(&renamed, "Moved", Some(14), 15), a);
    assert_eq!(play(&second, "Rebuild", Some(55), 56), b);
    let copy = root.join("Branch");
    crate::scene_editor::copy_canopy_sample(&renamed, &copy).unwrap();
    assert_eq!(play(&copy, "Update", Some(15), 16), a);
    assign(&copy);
    let fork = play(&copy, "Fork", None, 19);
    assert_ne!(fork, a);
    assert_ne!(fork, b);
    assert_eq!(play(&renamed, "Original", Some(16), 17), a);
}

#[test]
fn an_unassigned_game_cannot_be_published_or_modify_authored_files() {
    let scratch = tempfile::tempdir().unwrap();
    let project = unassigned_project(scratch.path());
    let player = player_fixture(scratch.path());
    let settings = project.join(".rot-project.json");
    let scene = project.join("scene.json");
    let bytes = fs::read(&scene).unwrap();
    fs::write(
        project.join("Assets/Triangle.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    let destination = scratch.path().join("No ID");
    for existing in [None, Some(br#"{"player":{"title":"Blue Sky"}}"#.as_slice())] {
        if let Some(contents) = existing {
            fs::write(&settings, contents).unwrap();
        }
        let before = tree(&project);
        let Err(failure) = headless(&project, &destination, false, &player) else {
            panic!("Published a folder-named game with no game identity choice");
        };
        assert!(failure.message.contains("Game ID"), "{failure:?}");
        assert!(!destination.exists());
        assert_eq!(fs::read(&scene).unwrap(), bytes);
        assert_eq!(fs::read(&settings).ok().as_deref(), existing);
        assert!(!project.join("Assets/Triangle.obj.rotmeta").exists());
        assert!(!project.join(".rot-assets.json").exists());
        assert_eq!(tree(&project), before);
    }
}

#[test]
fn command_line_build_without_startup_scene_builds_scene_json() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let player = player_fixture(scratch.path());
    let destination = scratch.path().join("Out");
    let built = headless(&project, &destination, false, &player).unwrap();
    assert_eq!(built.scenes, 1);
    let scene = ComponentScene::open(project.join("scene.json")).unwrap();
    assert_eq!(*super::tests::built_scene(&destination), scene);
    assert_eq!(
        fs::read(destination.join(APPLICATION)).unwrap(),
        b"fixture player"
    );
}

#[test]
fn command_line_build_refuses_an_existing_destination_and_leaves_it() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let player = player_fixture(scratch.path());
    let parent = scratch.path().join("Releases");
    let existing = parent.join("Game");
    fs::create_dir_all(&existing).unwrap();
    fs::write(existing.join("keep.txt"), b"previous release").unwrap();

    let error = headless(&project, &existing, false, &player).unwrap_err();
    assert_eq!((error.code, error.exit), ("destination_occupied", 4));
    assert!(error.message.contains("Game"), "{}", error.message);
    assert_eq!(fs::read_dir(&existing).unwrap().count(), 1);
    assert_eq!(
        fs::read(existing.join("keep.txt")).unwrap(),
        b"previous release"
    );
    assert_eq!(fs::read_dir(&parent).unwrap().count(), 1, "no staging left");

    let inside = project.join("Assets").join("Build");
    let error = headless(&project, &inside, false, &player).unwrap_err();
    assert_eq!((error.code, error.exit), ("destination_in_assets", 4));
    assert!(error.message.contains("Assets"), "{}", error.message);
    assert!(!inside.exists());

    let error = headless(
        &project,
        &scratch.path().join("No Player"),
        false,
        &scratch.path().join("missing-player"),
    )
    .unwrap_err();
    assert_eq!((error.code, error.exit), ("player_unavailable", 5));
    assert!(!scratch.path().join("No Player").exists());
}

#[test]
fn command_line_build_names_a_broken_scene_and_exits_with_3() {
    let scratch = tempfile::tempdir().unwrap();
    let project = canopy(scratch.path());
    let player = player_fixture(scratch.path());
    fs::write(project.join("level-2.scene.json"), b"{ \"broken\": ").unwrap();
    let destination = scratch.path().join("Out");
    let error = headless(&project, &destination, false, &player).unwrap_err();
    assert_eq!(error.exit, 3, "{error:?}");
    assert!(
        error.message.contains("level-2.scene.json"),
        "{}",
        error.message
    );
    assert!(!destination.exists());

    let missing = scratch.path().join("Not A Project");
    let error = headless(&missing, &destination, false, &player).unwrap_err();
    assert_eq!(error.exit, 3, "{error:?}");
    assert!(error.message.contains("Not A Project"), "{}", error.message);
}

#[cfg(target_os = "linux")]
#[test]
fn command_line_archive_build_publishes_one_tar_gz() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let player = player_fixture(scratch.path());
    let destination = scratch.path().join("small-game.tar.gz");
    let built = headless(&project, &destination, true, &player).unwrap();
    assert!(built.archive);
    assert_eq!(built.path, destination);
    use std::io::Read;
    let mut names = Vec::new();
    let mut notices = EXPECTED_GAME_NOTICES
        .into_iter()
        .map(|(name, bytes)| (Path::new("small-game").join(name), bytes))
        .collect::<BTreeMap<_, _>>();
    let file = fs::File::open(&destination).unwrap();
    for entry in tar::Archive::new(flate2::read::GzDecoder::new(file))
        .entries()
        .unwrap()
    {
        let mut entry = entry.unwrap();
        let path = entry.path().unwrap().into_owned();
        if let Some(expected) = notices.remove(&path) {
            assert!(entry.header().entry_type().is_file());
            let mut actual = Vec::new();
            entry.read_to_end(&mut actual).unwrap();
            assert!(
                actual == expected,
                "{} differs from its source",
                path.display()
            );
        }
        names.push(path.display().to_string());
    }
    assert!(
        notices.is_empty(),
        "missing archive notices: {:?}",
        notices.keys()
    );
    assert!(
        names.contains(&format!("small-game/{APPLICATION}")),
        "{names:?}"
    );
    assert!(
        names.contains(&format!("small-game/{DESCRIPTOR_NAME}")),
        "{names:?}"
    );
    let entries = fs::read_dir(scratch.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<BTreeSet<_>>();
    assert!(
        entries.iter().all(|name| !name.starts_with(".rot-")),
        "{entries:?}"
    );
}

/// Room 1 as the Startup Scene, Room 2 beside it when `second`, and both in
/// Scenes in Build when `listed`.
pub(super) fn rooms(scratch: &Path, name: &str, second: bool, listed: bool) -> PathBuf {
    let project = scratch.join(name);
    fs::create_dir_all(project.join("Assets")).unwrap();
    let mut entries = Vec::new();
    let count = 1 + usize::from(second);
    for (file, id) in [
        ("Room 1.scene.json", "room-1"),
        ("Room 2.scene.json", "room-2"),
    ]
    .into_iter()
    .take(count)
    {
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.id = id.into();
        scene.save_new(project.join(file)).unwrap();
        entries.push(serde_json::json!({"file": file, "scene_id": id}));
    }
    let mut settings =
        serde_json::json!({"startup_scene": entries[0], "game_identity": {"legacy_name": name}});
    if listed {
        settings["scenes_in_build"] = entries.into();
    }
    fs::write(
        project.join(".rot-project.json"),
        serde_json::to_vec_pretty(&settings).unwrap(),
    )
    .unwrap();
    project
}

/// The Canopy dry run: a second room built without being listed (P5B-118).
#[test]
fn a_build_names_the_project_scenes_it_leaves_out() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());

    let alone = rooms(scratch.path(), "Alone", false, false);
    let alone_out = scratch.path().join("Alone Out");
    let built = headless(&alone, &alone_out, false, &player).unwrap();
    assert!(built.left_out.is_empty());

    let two = rooms(scratch.path(), "Two Rooms", true, false);
    let two_out = scratch.path().join("Two Rooms Out");
    let built = headless(&two, &two_out, false, &player).unwrap();
    assert_eq!(built.scenes, 1);
    assert_eq!(built.left_out, ["Room 2.scene.json"]);
    let warning = left_out_warning(&built.left_out).expect("a warning");
    assert!(warning.contains("Room 2.scene.json"), "{warning}");
    assert!(
        warning.contains("Project Settings → Build → Scenes in Build"),
        "{warning}"
    );
    assert_eq!(
        tree(&two_out).keys().collect::<Vec<_>>(),
        tree(&alone_out).keys().collect::<Vec<_>>(),
        "the extra scene file does not change what is built"
    );

    let listed = rooms(scratch.path(), "Listed", true, true);
    let built = headless(&listed, &scratch.path().join("Listed Out"), false, &player).unwrap();
    assert_eq!(built.scenes, 2);
    assert!(built.left_out.is_empty());
    assert_eq!(left_out_warning(&built.left_out), None);
}

#[test]
fn the_left_out_warning_names_at_most_five_scenes() {
    let scenes: Vec<String> = (1..=7).map(|n| format!("Room {n}.scene.json")).collect();
    let warning = left_out_warning(&scenes).unwrap();
    for named in &scenes[..5] {
        assert!(warning.contains(named.as_str()), "{warning}");
    }
    assert!(!warning.contains("Room 6.scene.json"), "{warning}");
    assert!(warning.contains("2 more"), "{warning}");
}

/// A copy of the Additive Scenes sample: the hub's doors load the garden
/// and the workshop as additive parts.
fn additive_scenes(scratch: &Path) -> PathBuf {
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/additive-scenes");
    let project = scratch.join("Additive Scenes");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    project
}

/// The hub's two rooms ship inside the hub as additive parts, so the build
/// does not call them left out; a scene nothing loads still is (P5B-125).
#[test]
fn a_build_does_not_name_the_scenes_it_bakes_as_additive_parts() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = additive_scenes(scratch.path());
    let built = headless(&project, &scratch.path().join("Out"), false, &player).unwrap();
    assert_eq!(built.scenes, 1);
    assert_eq!(built.left_out, Vec::<String>::new());

    let mut attic = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    attic.id = "attic".into();
    attic.save_new(project.join("attic.scene.json")).unwrap();
    let built = headless(&project, &scratch.path().join("Out 2"), false, &player).unwrap();
    assert_eq!(built.left_out, ["attic.scene.json"]);
}

/// A build into the project's Assets folder is refused before anything is
/// written, by the request the dialog and the command line share (P5B-125).
#[test]
fn a_build_into_the_projects_assets_folder_is_refused_before_writing() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let player = player_fixture(scratch.path());
    let session = ComponentSession::open(project.join("scene.json")).unwrap();
    let (assets, _) = AssetStore::open_project(&project).unwrap();
    let mut ui = BuildUi::default();
    let observed = super::super::project_startup::ProjectDirectory::capture(&project)
        .unwrap()
        .observe();
    ui.open(&project.join("scene.json"), &session.scene().id, observed);
    if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
        ui.startup = Some(StartupSelection::Ready(
            result.recv_timeout(Duration::from_secs(60)).unwrap(),
        ));
    }
    let listing = |path: &Path| {
        fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<BTreeSet<_>>()
    };
    let before = listing(&project.join("Assets"));
    for inside in [
        project.join("Assets").join("Game"),
        // The same folder reached through `..` is still inside.
        project
            .join("Assets")
            .join("..")
            .join("Assets")
            .join("Game"),
    ] {
        let refused = ui
            .capture_project_request(&session, Some(&assets))
            .unwrap()
            .publish_output(
                &inside,
                &player,
                &AtomicBool::new(false),
                OutputFormat::Folder,
                |_| {},
            );
        let Err(PublishError::Failed(failure)) = refused else {
            panic!("a build into Assets went ahead: {}", inside.display());
        };
        let (code, message, recovery) = failure.kind.feedback();
        assert_eq!(code, "destination_in_assets", "{failure:?}");
        assert!(message.plain().contains("Assets"), "{}", message.plain());
        assert!(recovery.plain().contains("outside"), "{}", recovery.plain());
        assert_eq!(listing(&project.join("Assets")), before, "nothing written");
    }
    // Beside the project is fine.
    ui.capture_project_request(&session, Some(&assets))
        .unwrap()
        .publish_output(
            &scratch.path().join("Beside"),
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
}

/// P5B-129: an archive destination inside Assets is refused before anything
/// is written, as a folder destination is, from the Build dialog's request
/// and from `rot-editor --build --archive`.
#[cfg(target_os = "linux")]
#[test]
fn an_archive_into_the_projects_assets_folder_is_refused_before_writing() {
    let scratch = tempfile::tempdir().unwrap();
    let project = small_project(scratch.path());
    let player = player_fixture(scratch.path());
    let session = ComponentSession::open(project.join("scene.json")).unwrap();
    let (assets, _) = AssetStore::open_project(&project).unwrap();
    let mut ui = BuildUi::default();
    let observed = super::super::project_startup::ProjectDirectory::capture(&project)
        .unwrap()
        .observe();
    ui.open(&project.join("scene.json"), &session.scene().id, observed);
    if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
        ui.startup = Some(StartupSelection::Ready(
            result.recv_timeout(Duration::from_secs(60)).unwrap(),
        ));
    }
    let listing = |path: &Path| {
        fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<BTreeSet<_>>()
    };
    let before = listing(&project.join("Assets"));
    let inside = project.join("Assets").join("small-game.tar.gz");
    let refused = ui
        .capture_project_request(&session, Some(&assets))
        .unwrap()
        .publish_output(
            &inside,
            &player,
            &AtomicBool::new(false),
            OutputFormat::LinuxArchive,
            |_| {},
        );
    let Err(PublishError::Failed(failure)) = refused else {
        panic!("an archive into Assets went ahead");
    };
    assert_eq!(failure.kind.feedback().0, "destination_in_assets");
    assert_eq!(listing(&project.join("Assets")), before, "nothing written");

    let error = headless(&project, &inside, true, &player).unwrap_err();
    assert_eq!(error.code, "destination_in_assets", "{error:?}");
    assert_eq!(listing(&project.join("Assets")), before, "nothing written");

    // An archive beside the project is fine.
    let beside = scratch.path().join("small-game.tar.gz");
    let built = headless(&project, &beside, true, &player).unwrap();
    assert!(built.archive && beside.is_file());
}

/// The Button Counter's Game Variables reach every built scene's manifest
/// with their defaults, so the player starts each Play from them (P5B-170).
#[test]
fn a_build_of_the_button_counter_carries_its_game_variable_defaults() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/button-counter");
    let project = scratch.path().join("Button Counter");
    crate::scene_editor::copy_canopy_sample(&sample, &project).unwrap();
    let destination = scratch.path().join("Out");
    let built = headless(&project, &destination, false, &player).unwrap();
    assert_eq!(built.scenes, 2);
    let manifests: Vec<_> = tree(&destination)
        .into_iter()
        .filter(|(path, _)| path.file_name().is_some_and(|name| name == "app.json"))
        .collect();
    assert_eq!(
        manifests.len(),
        2,
        "{:?}",
        manifests.iter().map(|m| &m.0).collect::<Vec<_>>()
    );
    for (path, (bytes, _)) in manifests {
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            manifest["game_variables"],
            serde_json::json!([{"name":"presses","type":"number","default":0}]),
            "{}",
            path.display()
        );
        let root = rot_app::ResourceRoot::new(destination.join(path.parent().unwrap())).unwrap();
        let loaded = rot_app::creation::CreationManifest::load(&root).unwrap();
        assert_eq!(loaded.game_variables.len(), 1);
    }
}

/// A project whose one material reads the Shader Value `name`, declared
/// as `values`.
fn shader_value_project(scratch: &Path, name: &str, values: serde_json::Value) -> PathBuf {
    let project = small_project(scratch);
    let path = project.join("scene.json");
    let mut scene: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    scene["scene"]["materials"]["ground"] = serde_json::json!({
        "tint": [0.5, 0.5, 0.5], "filter": "linear", "address": "repeat",
        "surface_shader": format!("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ return base * (1.0 - shared.{name}); }}"),
    });
    fs::write(&path, serde_json::to_vec(&scene).unwrap()).unwrap();
    fs::write(
        project.join(".rot-project.json"),
        serde_json::json!({ "game_identity": {"legacy_name": "Small Game"}, "shader_values": values }).to_string(),
    )
    .unwrap();
    project
}

/// Shader Values reach the built game's manifest with their defaults, and
/// a material reading one the project lost stops the build by name.
#[test]
fn a_build_carries_shader_values_and_refuses_an_unknown_one() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let values = serde_json::json!([{"name":"wetness","type":"number","default":0.25}]);
    let project = shader_value_project(scratch.path(), "wetness", values.clone());
    let destination = scratch.path().join("Out");
    headless(&project, &destination, false, &player).unwrap();
    let (path, (bytes, _)) = tree(&destination)
        .into_iter()
        .find(|(path, _)| path.file_name().is_some_and(|name| name == "app.json"))
        .unwrap();
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(manifest["shader_values"], values);
    let root = rot_app::ResourceRoot::new(destination.join(path.parent().unwrap())).unwrap();
    let loaded = rot_app::creation::CreationManifest::load(&root).unwrap();
    assert_eq!(loaded.shader_values[0].default[0], 0.25);

    let other = tempfile::tempdir().unwrap();
    let project = shader_value_project(other.path(), "wetnes", values);
    let error = headless(&project, &other.path().join("Out"), false, &player).unwrap_err();
    let shown = format!("{error:?}");
    assert!(
        shown.contains("material ground") && shown.contains("shared.wetnes is not a Shader Value"),
        "{shown}"
    );
}

/// Two materials on one shader keep their own switch settings in a build,
/// and each compiles there from the text the editor compiles.
#[test]
fn a_build_compiles_the_switch_settings_the_editor_does() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = small_project(scratch.path());
    let path = project.join("scene.json");
    let mut scene: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let shader = "override moss: bool = true;\nfn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { if moss { return base * shared.wetness; } return base; }";
    for (id, switches) in [
        ("mossy", serde_json::json!({})),
        ("clean", serde_json::json!({"moss": false})),
    ] {
        scene["scene"]["materials"][id] = serde_json::json!({
            "tint": [0.5, 0.5, 0.5], "filter": "linear", "address": "repeat",
            "surface_shader": shader, "shader_switches": switches,
        });
    }
    fs::write(&path, serde_json::to_vec(&scene).unwrap()).unwrap();
    let values = r#"{"game_identity":{"legacy_name":"Small Game"},"shader_values":[{"name":"wetness","type":"number","default":0.25}]}"#;
    fs::write(project.join(".rot-project.json"), values).unwrap();
    let destination = scratch.path().join("Out");
    headless(&project, &destination, false, &player).unwrap();

    let folder = tree(&destination)
        .into_keys()
        .find(|path| path.file_name().is_some_and(|name| name == "app.json"))
        .map(|path| destination.join(path.parent().unwrap()))
        .unwrap();
    let root = rot_app::ResourceRoot::new(folder).unwrap();
    let loaded = rot_app::creation::CreationManifest::load(&root).unwrap();
    let shared = rot_scene::shader_values::ShaderValues::new(&loaded.shader_values);
    let built = super::tests::built_scene(&destination);
    let edited = ComponentScene::read_json(fs::read(&path).unwrap().as_slice()).unwrap();
    let compiled = |scene: &ComponentScene, id: &str| {
        rot_render::resolve_material_shader(&scene.materials[id], Some(&shared)).unwrap()
    };
    for id in ["mossy", "clean"] {
        assert_eq!(compiled(&built, id), compiled(&edited, id), "{id}");
    }
    assert_ne!(compiled(&built, "mossy"), compiled(&built, "clean"));
}

/// Input Actions belong to the project (P5B-194): every built scene of
/// Canopy Crossing carries the project's map, a moved build reads it with the
/// player's loader and the binding drives the action, and a binding changed
/// in the project is in the next build rather than a cached cook.
#[test]
fn a_build_gives_every_scene_the_projects_input_actions() {
    use rot_scene::input::{ActionValue, InputKey, KeyEventAccumulator};
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let project = canopy(scratch.path());
    let built_scenes = |destination: &Path| -> Vec<ComponentScene> {
        tree(destination)
            .into_keys()
            .filter(|path| path.file_name().is_some_and(|name| name == "app.json"))
            .map(|path| {
                let root =
                    rot_app::ResourceRoot::new(destination.join(path.parent().unwrap())).unwrap();
                rot_app::creation::CreationManifest::load(&root)
                    .unwrap()
                    .load_runtime_scene(&root)
                    .unwrap()
                    .into_scene()
                    .as_ref()
                    .clone()
            })
            .collect()
    };
    let jumps = |scene: &ComponentScene, key: InputKey| {
        let mut keys = KeyEventAccumulator::new(scene.actions.clone()).unwrap();
        keys.key_event(key, true);
        matches!(keys.take_snapshot().get("jump"), Some(ActionValue::Button(state)) if state.pressed)
    };

    let first = scratch.path().join("First");
    assert_eq!(
        headless(&project, &first, false, &player).unwrap().scenes,
        4
    );
    let moved = scratch.path().join("Moved");
    fs::rename(&first, &moved).unwrap();
    let mut actions = rot_scene::input::read_project_actions(&project).unwrap();
    let scenes = built_scenes(&moved);
    assert_eq!(scenes.len(), 4);
    for scene in &scenes {
        assert_eq!(scene.actions, actions, "{}", scene.id);
        assert!(jumps(scene, InputKey::Space), "{}", scene.id);
    }

    // Rebind Jump to W in the project only; no scene file changes.
    let ids: Vec<_> = scenes.iter().map(|scene| scene.id.clone()).collect();
    actions.get_mut("jump").unwrap().kind = rot_scene::input::ActionKind::Button {
        keys: vec![InputKey::W],
        mouse_buttons: vec![],
        gamepad_buttons: vec![],
    };
    rot_scene::input::write_project_actions(&project, &actions).unwrap();
    let second = scratch.path().join("Second");
    headless(&project, &second, false, &player).unwrap();
    let scenes = built_scenes(&second);
    assert_eq!(
        scenes
            .iter()
            .map(|scene| scene.id.clone())
            .collect::<Vec<_>>(),
        ids
    );
    for scene in &scenes {
        assert_eq!(scene.actions, actions, "{}", scene.id);
        assert!(jumps(scene, InputKey::W), "{}", scene.id);
        assert!(!jumps(scene, InputKey::Space), "{}", scene.id);
    }
}
