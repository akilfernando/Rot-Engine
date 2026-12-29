use super::super::SETTINGS;
use super::*;
use rot_scene::component_scene::ComponentScene;
use std::{fs, path::Path};

const OLDER: &str = r#"{"player":{"title":"Older Project"},"input":{"gamepad_dead_zone":0.3}}"#;

fn scenes(files: &[&str]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|file| (format!("{file}.scene.json"), (*file).to_owned()))
        .collect()
}

fn save_scene(root: &Path, id: &str) {
    ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::empty(id)).unwrap())
        .unwrap()
        .save_new(root.join(format!("{id}.scene.json")))
        .unwrap();
}

fn project(ids: &[&str]) -> (tempfile::TempDir, ProjectDirectory) {
    let folder = tempfile::tempdir().unwrap();
    for id in ids {
        save_scene(folder.path(), id);
    }
    let project = ProjectDirectory::capture(folder.path()).unwrap();
    (folder, project)
}

fn read(text: &str) -> Result<Configurations, String> {
    serde_json::from_str(text).map_err(|error| error.to_string())
}

#[test]
fn a_project_with_only_default_keeps_its_file_bytes() {
    let (folder, project) = project(&["a"]);
    let file = folder.path().join(SETTINGS);
    fs::write(&file, OLDER).unwrap();
    let observed = project.observe().unwrap();
    let none = observed.configurations().unwrap();
    assert_eq!(none, Configurations::default());
    assert_eq!(none.names(), ["Default"]);
    observed.replace_configurations(&none, &none).unwrap();
    observed
        .set_build_preferences(BuildPreferences::default())
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), OLDER);

    let demo = none.add(scenes(&["a"])).unwrap();
    observed.replace_configurations(&none, &demo).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        saved["configurations"],
        serde_json::json!({
            "chosen": "Configuration 2",
            "list": [{
                "name": "Configuration 2",
                "scenes": [{"file": "a.scene.json", "scene_id": "a"}],
            }],
        })
    );
    // Reset clears the Startup Scene and leaves the configurations alone.
    let observed = project.observe().unwrap();
    observed.reset().unwrap();
    let observed = project.observe().unwrap();
    assert_eq!(observed.configurations().unwrap(), demo);

    let empty = demo.delete("Configuration 2").unwrap();
    observed.replace_configurations(&demo, &empty).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), OLDER);
}

#[test]
fn a_settings_file_that_only_held_configurations_goes_away_with_the_last_one() {
    let (folder, project) = project(&[]);
    let none = Configurations::default();
    let one = none.with_output(None, Some("../out".into())).unwrap();
    let observed = project.observe().unwrap();
    observed.replace_configurations(&none, &one).unwrap();
    assert_eq!(
        fs::read_to_string(folder.path().join(SETTINGS)).unwrap(),
        r#"{"configurations":{"output":"../out"}}"#
    );
    let observed = project.observe().unwrap();
    observed.replace_configurations(&one, &none).unwrap();
    assert!(!folder.path().join(SETTINGS).exists());
}

#[test]
fn renaming_deleting_and_duplicating_follow_the_choice() {
    let options = BuildPreferences {
        format: BuildFormat::LinuxArchive,
        development: true,
    };
    let all = Configurations::default().add(scenes(&["a", "b"])).unwrap();
    let all = all.rename("Configuration 2", " Demo ").unwrap();
    assert_eq!(all.names(), ["Default", "Demo"]);
    assert_eq!(all.chosen().unwrap().name(), "Demo");
    let all = all.with_options("Demo", options).unwrap();
    let all = all
        .with_output(Some("Demo"), Some("../demo".into()))
        .unwrap();

    let copied = all
        .duplicate(Some("Demo"), scenes(&["a", "b"]), options)
        .unwrap();
    let copy = copied.chosen().unwrap();
    assert_eq!(copy.name(), "Demo Copy");
    assert_eq!(copy.preferences(), options);
    assert_eq!(copy.scenes().unwrap().len(), 2);
    assert_eq!(copied.output(Some("Demo Copy")), None);
    assert_eq!(copied.output(Some("demo")), Some("../demo"));
    assert_eq!(copied.shares_output(Some("Demo")), None);
    let shared = copied
        .with_output(Some("Demo Copy"), Some("../DEMO".into()))
        .unwrap();
    assert_eq!(shared.shares_output(Some("Demo")), Some("Demo Copy"));

    // Renaming one that is not chosen leaves the choice.
    let renamed = copied.rename("Demo", "Short").unwrap();
    assert_eq!(renamed.chosen().unwrap().name(), "Demo Copy");
    // A change of capitals alone is a rename, not a clash with itself.
    assert_eq!(
        renamed.rename("Short", "SHORT").unwrap().names(),
        ["Default", "SHORT", "Demo Copy"]
    );
    // Deleting the chosen one chooses Default; another leaves the choice.
    assert!(copied.delete("Demo Copy").unwrap().chosen().is_none());
    assert_eq!(
        copied.delete("Demo").unwrap().chosen().unwrap().name(),
        "Demo Copy"
    );
    assert!(copied.choose(None).unwrap().chosen().is_none());
    assert!(copied.choose(Some("Gone")).is_err());

    let refused = copied.find("Dmeo").unwrap_err();
    assert_eq!(
        refused,
        "There is no configuration Dmeo. The project has: Default, Demo, Demo Copy."
    );
    assert!(copied.find("default").unwrap().is_none());
    assert_eq!(copied.find("DEMO").unwrap().unwrap().name(), "Demo");
}

#[test]
fn names_and_the_number_of_configurations_are_bounded() {
    let mut all = Configurations::default();
    for _ in 1..MAX_CONFIGURATIONS {
        all = all.add(Vec::new()).unwrap();
    }
    assert_eq!(all.names().len(), MAX_CONFIGURATIONS);
    assert!(all.add(Vec::new()).unwrap_err().contains("at most 16"));
    assert!(all
        .duplicate(None, Vec::new(), BuildPreferences::default())
        .is_err());
    for (name, part) in [
        ("", "Enter a configuration name"),
        ("  ", "Enter a configuration name"),
        ("default", "Default is the project's own"),
        ("--json", "start with a dash"),
        ("a\nb", "on one line"),
        ("configuration 3", "already a configuration"),
        (&"x".repeat(41), "at most 40"),
    ] {
        let refused = all.rename("Configuration 2", name).unwrap_err();
        assert!(refused.contains(part), "{name:?}: {refused}");
    }
    let long = all.rename("Configuration 2", &"é".repeat(40)).unwrap();
    let short = long.delete("Configuration 3").unwrap();
    let name = "é".repeat(40);
    let copied = short
        .duplicate(Some(&name), Vec::new(), BuildPreferences::default())
        .unwrap();
    assert_eq!(copied.chosen().unwrap().name().chars().count(), 40);
}

#[test]
fn a_hand_edited_file_is_refused_or_read_with_a_reason() {
    for (text, part) in [
        (
            r#"{"list":[{"name":"Demo","script":"Editor/build.lua"}]}"#,
            "unknown field `script`",
        ),
        (r#"{"run":"build.lua"}"#, "unknown field `run`"),
        (
            r#"{"list":[{"name":"Demo"},{"name":"demo"}]}"#,
            "already a configuration demo",
        ),
        (r#"{"list":[{"name":"DEFAULT"}]}"#, "project's own"),
        (r#"{"list":[{"scenes":[]}]}"#, "missing field `name`"),
        (
            r#"{"list":[{"name":"Demo","format":"zip"}]}"#,
            "unknown variant `zip`",
        ),
    ] {
        let refused = read(text).unwrap_err();
        assert!(refused.contains(part), "{text}: {refused}");
    }
    let many = (0..16)
        .map(|n| format!(r#"{{"name":"{n}"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let refused = read(&format!(r#"{{"list":[{many}]}}"#)).unwrap_err();
    assert!(refused.contains("at most 16"), "{refused}");

    // A choice that is gone, as after a merge, is Default and is named.
    let gone = read(r#"{"chosen":"Demo","list":[{"name":"Full"}]}"#).unwrap();
    assert!(gone.chosen().is_none());
    assert_eq!(gone.missing_choice(), Some("Demo"));
    let default = read(r#"{"chosen":"Default"}"#).unwrap();
    assert_eq!(default, Configurations::default());

    // A folder from another system keeps the rest of the project readable.
    let (folder, project) = project(&["a"]);
    fs::write(
        folder.path().join(SETTINGS),
        r#"{"player":{"title":"Kept"},"configurations":{"chosen":"Demo","list":[
            {"name":"Demo","scenes":[{"file":"a.scene.json","scene_id":"a"}],"output":"Assets/x"}]}}"#,
    )
    .unwrap();
    let observed = project.observe_chosen().unwrap();
    assert_eq!(
        observed.player_window().unwrap().title.as_deref(),
        Some("Kept")
    );
    assert_eq!(observed.choice(), Ok(Some(("a.scene.json", "a"))));
    let refused = observed.output_folder().unwrap_err();
    assert!(refused.contains("Assets"), "{refused}");
}

#[test]
fn a_configuration_replaces_the_scenes_and_keeps_default_as_it_was() {
    let (folder, project) = project(&["a", "b", "c", "d"]);
    project.edit_build_scenes(scenes(&["a", "b"])).unwrap();
    let observed = project.observe().unwrap();
    let none = observed.configurations().unwrap();
    let demo = none.add(scenes(&["c"])).unwrap();
    observed.replace_configurations(&none, &demo).unwrap();

    let chosen = project.observe_chosen().unwrap();
    assert_eq!(chosen.choice(), Ok(Some(("c.scene.json", "c"))));
    assert_eq!(chosen.play_scene_list().unwrap(), scenes(&["c"]));
    let built = chosen.explicit_build_scenes().unwrap().unwrap();
    assert_eq!(built.len(), 1);
    // Play follows the choice; what only Default lists is not loaded.
    assert_eq!(project.load_play_scene("c.scene.json").unwrap().id, "c");
    assert!(project.load_play_scene("a.scene.json").is_err());
    let default = project.observe().unwrap();
    assert_eq!(default.play_scene_list().unwrap(), scenes(&["a", "b"]));
    assert_eq!(default.choice(), Ok(Some(("a.scene.json", "a"))));
    // Only the scene no configuration builds is reported as left out.
    assert_eq!(chosen.scenes_left_out(None), ["d.scene.json"]);
    assert_eq!(default.scenes_left_out(None), ["d.scene.json"]);

    // Asset moves and searches must check scenes only a configuration names.
    let bytes = fs::read(folder.path().join(SETTINGS)).unwrap();
    assert_eq!(
        ProjectDirectory::move_scene_names(&bytes).unwrap(),
        [
            "a.scene.json",
            "a.scene.json",
            "b.scene.json",
            "c.scene.json"
        ]
    );
}

#[test]
fn a_missing_scene_names_the_configuration_and_the_file() {
    let (folder, project) = project(&["a", "b"]);
    let none = Configurations::default();
    let all = none.add(scenes(&["a", "b"])).unwrap();
    let observed = project.observe().unwrap();
    observed.replace_configurations(&none, &all).unwrap();
    for file in ["b.scene.json", "a.scene.json"] {
        fs::rename(folder.path().join(file), folder.path().join("away")).unwrap();
        let chosen = project.observe_chosen().unwrap();
        assert!(!chosen.has_scene_file(file));
        let refused = chosen
            .choice()
            .map_err(str::to_owned)
            .and_then(|_| chosen.explicit_build_scenes().map(|_| ()))
            .unwrap_err();
        assert!(
            refused.contains("Configuration 2") && refused.contains(file),
            "{refused}"
        );
        // Default does not list them and still reads.
        assert_eq!(project.observe().unwrap().choice(), Ok(None));
        fs::rename(folder.path().join("away"), folder.path().join(file)).unwrap();
    }
    let empty = all.with_scenes("Configuration 2", Vec::new()).unwrap();
    let observed = project.observe().unwrap();
    observed.replace_configurations(&all, &empty).unwrap();
    let chosen = project.observe_chosen().unwrap();
    assert!(chosen.choice().unwrap_err().contains("has no scenes"));
}

#[test]
fn an_edit_made_from_an_old_page_is_refused() {
    let (_folder, project) = project(&["a"]);
    let none = Configurations::default();
    let stale = project.observe().unwrap();
    let first = none.add(scenes(&["a"])).unwrap();
    let observed = project.observe().unwrap();
    observed.replace_configurations(&none, &first).unwrap();
    assert!(stale.replace_configurations(&none, &first).is_err());
    let observed = project.observe().unwrap();
    assert_eq!(
        observed.replace_configurations(&none, &first),
        Err(CHANGED.into())
    );
    assert_eq!(observed.configurations().unwrap(), first);
}
