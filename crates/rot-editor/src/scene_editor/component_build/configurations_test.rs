//! Builds of named configurations, from the command line and the dialog.
use super::super::project_startup::{
    configurations::Configurations, BuildFormat, BuildPreferences, ProjectDirectory,
};
use super::cli_build_test::{headless, player_fixture, rooms, small_project, tree};
use super::*;
use rot_app::creation::CreationManifest;

fn listed(numbers: &[u8]) -> Vec<(String, String)> {
    numbers
        .iter()
        .map(|n| (format!("Room {n}.scene.json"), format!("room-{n}")))
        .collect()
}

fn edit(project: &Path, change: impl FnOnce(Configurations) -> Configurations) {
    let observed = ProjectDirectory::capture(project)
        .unwrap()
        .observe()
        .unwrap();
    let before = observed.configurations().unwrap();
    let after = change(before.clone());
    observed.replace_configurations(&before, &after).unwrap();
}

const DEVELOPMENT: BuildPreferences = BuildPreferences {
    format: BuildFormat::Folder,
    development: true,
};

/// Two rooms. Demo builds Room 2 as a Development Build into `../out/demo`,
/// Full builds both without a folder of its own.
fn demo_and_full(scratch: &Path) -> PathBuf {
    let project = rooms(scratch, "Rooms", true, true);
    fs::create_dir(scratch.join("out")).unwrap();
    edit(&project, |all| {
        let all = all.add(listed(&[1, 2])).unwrap();
        let all = all.rename("Configuration 2", "Full").unwrap();
        let all = all.add(listed(&[2])).unwrap();
        let all = all.rename("Configuration 3", "Demo").unwrap();
        let all = all.with_options("Demo", DEVELOPMENT).unwrap();
        all.with_output(Some("Demo"), Some("../out/demo".into()))
            .unwrap()
    });
    project
}

fn build(
    project: &Path,
    name: &str,
    out: Option<&Path>,
    player: &Path,
) -> Result<ProjectBuild, ProjectBuildError> {
    let configured = ConfiguredProject::open(project, name)?;
    let (archive, development) = (configured.archive, configured.development);
    let out = match out {
        Some(out) => out.to_owned(),
        None => configured.output()?,
    };
    configured.build(
        &out,
        archive,
        development,
        player,
        &AtomicBool::new(false),
        |_| {},
    )
}

fn manifest(built: &Path) -> CreationManifest {
    CreationManifest::load(&rot_app::ResourceRoot::new(built).unwrap()).unwrap()
}

#[test]
fn two_configurations_build_their_own_scenes_and_development_option() {
    let scratch = tempfile::tempdir().unwrap();
    let project = demo_and_full(scratch.path());
    let player = player_fixture(scratch.path());

    let demo = build(&project, "demo", None, &player).unwrap();
    assert_eq!(demo.configuration.as_deref(), Some("Demo"));
    assert_eq!((demo.scenes, demo.development), (1, true));
    assert_eq!(
        demo.path,
        scratch.path().canonicalize().unwrap().join("out/demo")
    );
    // Room 1 is in Full, so leaving it out of the demo is no surprise.
    assert_eq!(demo.left_out, Vec::<String>::new());
    assert!(manifest(&demo.path).development);
    assert_eq!(super::tests::built_scene(&demo.path).id, "room-2");
    let catalog = fs::read_to_string(demo.path.join(SCENE_CATALOG_NAME)).unwrap();
    assert!(catalog.contains("Room 2") && !catalog.contains("Room 1"));

    let out = scratch.path().join("out/full");
    let full = build(&project, "Full", Some(&out), &player).unwrap();
    assert_eq!((full.scenes, full.development), (2, false));
    assert!(!manifest(&full.path).development);
    for exported in [&demo, &full] {
        assert_eq!(manifest(&exported.path).game_name.as_deref(), Some("Rooms"));
    }
    assert_eq!(super::tests::built_scene(&full.path).id, "room-1");
    let catalog = fs::read_to_string(full.path.join(SCENE_CATALOG_NAME)).unwrap();
    assert!(catalog.contains("Room 1") && catalog.contains("Room 2"));

    // The stored folder is no licence to replace what is there.
    let before = tree(&demo.path);
    let refused = build(&project, "Demo", None, &player).unwrap_err();
    assert_eq!((refused.code, refused.exit), ("destination_occupied", 4));
    assert!(tree(&demo.path) == before);
}

#[test]
fn a_named_configuration_cannot_export_an_unassigned_game_or_import_assets() {
    let scratch = tempfile::tempdir().unwrap();
    let project = demo_and_full(scratch.path());
    let player = player_fixture(scratch.path());
    let file = project.join(".rot-project.json");
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings
        .as_object_mut()
        .unwrap()
        .remove("game_identity")
        .unwrap();
    fs::write(&file, serde_json::to_vec(&settings).unwrap()).unwrap();
    fs::write(
        project.join("Assets/Triangle.obj"),
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    let before = tree(&project);
    let refused = build(&project, "Demo", None, &player).unwrap_err();
    assert!(refused.message.contains("Game ID"), "{refused:?}");
    assert!(!scratch.path().join("out/demo").exists());
    assert!(tree(&project) == before);
}

#[test]
fn a_build_without_a_configuration_ignores_the_named_ones() {
    let scratch = tempfile::tempdir().unwrap();
    let player = player_fixture(scratch.path());
    let plain = rooms(scratch.path(), "Plain", true, true);
    let plain_out = scratch.path().join("Plain Out");
    headless(&plain, &plain_out, false, &player).unwrap();

    fs::create_dir(scratch.path().join("two")).unwrap();
    let project = rooms(&scratch.path().join("two"), "Plain", true, true);
    let file = project.join(".rot-project.json");
    let bytes = fs::read(&file).unwrap();
    let before = tree(&plain_out);
    // Building writes nothing to the project file.
    let first = scratch.path().join("two/first");
    headless(&project, &first, false, &player).unwrap();
    assert!(tree(&first) == before);
    assert_eq!(fs::read(&file).unwrap(), bytes);

    edit(&project, |all| {
        let all = all.add(listed(&[2])).unwrap();
        all.with_options("Configuration 2", DEVELOPMENT).unwrap()
    });
    let out = scratch.path().join("two/out");
    let built = headless(&project, &out, false, &player).unwrap();
    assert_eq!(built.configuration, None);
    assert!(tree(&out) == before, "Default builds the same files");

    // Default by name takes the options remembered for it.
    ProjectDirectory::capture(&project)
        .unwrap()
        .observe()
        .unwrap()
        .set_build_preferences(DEVELOPMENT)
        .unwrap();
    let named = scratch.path().join("two/named");
    let built = build(&project, "Default", Some(&named), &player).unwrap();
    assert_eq!(built.configuration.as_deref(), Some("Default"));
    assert_eq!((built.scenes, built.development), (2, true));
}

#[test]
fn wrong_names_missing_scenes_and_bad_folders_say_what_to_do() {
    let scratch = tempfile::tempdir().unwrap();
    let project = demo_and_full(scratch.path());
    let player = player_fixture(scratch.path());

    let refused = build(&project, "Dmeo", None, &player).unwrap_err();
    assert_eq!((refused.code, refused.exit), ("unknown_configuration", 2));
    assert!(
        refused.message.ends_with("Default, Full, Demo."),
        "{refused:?}"
    );
    let refused = build(&project, "Full", None, &player).unwrap_err();
    assert_eq!((refused.code, refused.exit), ("output_folder_missing", 2));
    assert!(refused.message.contains("--out"), "{refused:?}");

    // A folder written by hand is checked again before it is used.
    edit(&project, |all| {
        all.with_output(Some("Demo"), Some("Assets/demo".into()))
            .unwrap()
    });
    let refused = build(&project, "Demo", None, &player).unwrap_err();
    assert_eq!((refused.code, refused.exit), ("invalid_destination", 4));
    assert!(refused.message.contains("Assets"), "{refused:?}");
    edit(&project, |all| {
        all.with_output(Some("Demo"), Some("../nowhere/demo".into()))
            .unwrap()
    });
    let refused = build(&project, "Demo", None, &player).unwrap_err();
    assert_eq!(refused.exit, 4, "{refused:?}");
    assert!(!scratch.path().join("nowhere").exists());

    fs::remove_file(project.join("Room 2.scene.json")).unwrap();
    for name in ["Demo", "Full"] {
        let out = scratch.path().join("out/missing");
        let refused = build(&project, name, Some(&out), &player).unwrap_err();
        assert_eq!(refused.exit, 3, "{refused:?}");
        assert!(
            refused.message.contains(name) && refused.message.contains("Room 2.scene.json"),
            "{refused:?}"
        );
        assert!(!out.exists());
    }
}

#[test]
fn the_dialog_opens_with_the_chosen_configuration_and_does_not_change_it() {
    let scratch = tempfile::tempdir().unwrap();
    let project = demo_and_full(scratch.path());
    let scene = project.join("Room 1.scene.json");
    let session = ComponentSession::open(&scene).unwrap();
    let file = project.join(".rot-project.json");
    let observe = || {
        ProjectDirectory::capture(&project)
            .unwrap()
            .observe_chosen()
    };

    let mut ui = BuildUi::default();
    ui.open(&scene, "room-1", observe());
    assert_eq!(ui.configuration.as_deref(), Some("Demo"));
    assert!(ui.development);
    let demo = scratch.path().canonicalize().unwrap().join("out/demo");
    // Windows puts a prefix on resolved paths, which the dialog leaves out.
    let demo = demo.to_str().unwrap();
    let demo = demo.strip_prefix(r"\\?\").unwrap_or(demo);
    assert_eq!(ui.path.as_deref(), Some(demo));
    if let Some(StartupSelection::Preparing { result, .. }) = &ui.startup {
        ui.startup = Some(StartupSelection::Ready(
            result
                .recv_timeout(std::time::Duration::from_secs(60))
                .unwrap(),
        ));
    }
    super::tests::assert_startup_scene_label(&mut ui, &session, None, "Room 2.scene.json");
    let request = ui.capture_project_request(&session, None).unwrap();
    assert_eq!(request.scene.scene().id, "room-2");
    assert_eq!(request.catalog.unwrap().0.scenes.len(), 1);
    // What the dialog ticks for one build stays out of the configuration.
    let bytes = fs::read(&file).unwrap();
    ui.development = false;
    ui.remember();
    assert_eq!(fs::read(&file).unwrap(), bytes);

    edit(&project, |all| all.choose(Some("Full")).unwrap());
    let mut ui = BuildUi::default();
    ui.open(&scene, "room-1", observe());
    assert_eq!(ui.configuration.as_deref(), Some("Full"));
    assert!(ui.path.as_deref().unwrap().ends_with("Rooms-Full-build"));
    edit(&project, |all| all.choose(None).unwrap());
    let mut ui = BuildUi::default();
    ui.open(&scene, "room-1", observe());
    assert_eq!(ui.configuration.as_deref(), Some("Default"));
    assert!(ui.path.as_deref().unwrap().ends_with("Rooms-build"));

    // A project with one configuration shows nothing new.
    let small = small_project(scratch.path());
    let scene = small.join("scene.json");
    let observed = ProjectDirectory::capture(&small).unwrap().observe_chosen();
    let mut ui = BuildUi::default();
    ui.open(&scene, "demo", observed);
    assert_eq!(ui.configuration, None);
}

#[cfg(target_os = "linux")]
#[test]
fn a_configuration_can_make_an_archive() {
    let scratch = tempfile::tempdir().unwrap();
    let project = demo_and_full(scratch.path());
    let player = player_fixture(scratch.path());
    let archive = BuildPreferences {
        format: BuildFormat::LinuxArchive,
        development: false,
    };
    edit(&project, |all| all.with_options("Full", archive).unwrap());
    let out = scratch.path().join("out/full.tar.gz");
    let built = build(&project, "Full", Some(&out), &player).unwrap();
    assert!(built.archive && out.is_file());
}

/// A project's scripts run when a person names one, never for a build.
#[test]
fn building_a_configuration_runs_no_editor_script() {
    let scratch = tempfile::tempdir().unwrap();
    let project = demo_and_full(scratch.path());
    let player = player_fixture(scratch.path());
    fs::create_dir_all(project.join("Editor")).unwrap();
    fs::write(
        project.join("Editor/trip.lua"),
        "error('read') return { name = 'Trip', run = function() end }",
    )
    .unwrap();
    let before = tree(&project.join("Assets"));
    let demo = build(&project, "Demo", None, &player).unwrap();
    assert!(tree(&project.join("Assets")) == before);
    let shipped = tree(&demo.path);
    assert!(!shipped.keys().any(|path| path.ends_with("trip.lua")));
}
