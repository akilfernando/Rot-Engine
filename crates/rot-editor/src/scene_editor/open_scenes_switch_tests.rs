use super::super::open_scenes::tests::{beside, hierarchy, project, write};
use super::*;
use crate::scene_editor::project_startup::SCENE_FILENAME_TAKEN;
use std::fs;

const TOWN: &str = "town.scene.json";
const PARK: &str = "park.scene.json";

/// Two scenes with the same object IDs: `town` is active, `park` beside it.
fn town_and_park() -> (tempfile::TempDir, ComponentWorkspace) {
    let (folder, mut editor) = project(&[TOWN, PARK]);
    beside(&mut editor, PARK);
    (folder, editor)
}

fn activate(editor: &mut ComponentWorkspace, file: &str) {
    let number = editor
        .open_scenes
        .number_of(&editor.path.with_file_name(file))
        .unwrap();
    editor.activate_scene(number, None).unwrap();
    assert_eq!(editor.active_file(), file);
}

fn rename_own(editor: &mut ComponentWorkspace, name: &str) {
    let mut object = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == "own")
        .unwrap()
        .clone();
    object.name = name.into();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
}

fn own_name(session: &ComponentSession) -> &str {
    let objects = &session.scene().objects;
    &objects
        .iter()
        .find(|object| object.id == "own")
        .unwrap()
        .name
}

fn saved_name(editor: &ComponentWorkspace, file: &str) -> String {
    let session = ComponentSession::open(editor.path.with_file_name(file)).unwrap();
    own_name(&session).to_owned()
}

#[test]
fn a_click_on_another_scenes_object_edits_that_scene_and_each_keeps_its_own_state() {
    let (_folder, mut editor) = town_and_park();
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first.clone()));
    editor.collapsed_objects.insert(first.clone());
    rename_own(&mut editor, "Town square");
    let camera = editor.view.navigation.camera;
    let epoch = editor.document_epoch;
    let revision = editor.session.revision();

    // Both scenes hold an object with the ID "own". The one drawn for the
    // park is the park's.
    let index = editor.session.scene().objects.len() - 1;
    let shown = {
        let drawn = editor.preview.as_ref().unwrap().scene();
        drawn.objects.last().unwrap().id.clone()
    };
    assert_ne!(shown, "own");
    let (number, object) = editor.other_scene_object(&shown).unwrap();
    assert_eq!(object, "own");
    assert_eq!(editor.other_scene_object("own"), None);
    editor.activate_scene(number, Some(object)).unwrap();

    assert_eq!(editor.active_file(), PARK);
    assert_eq!(editor.path.file_name().unwrap(), PARK);
    assert_eq!(editor.selection, HashSet::from(["own".to_owned()]));
    assert_eq!(own_name(&editor.session), "Object of park.scene.json");
    assert!(!editor.session.is_dirty());
    assert!(editor.collapsed_objects.is_empty());
    assert_eq!(editor.view.navigation.camera, camera);
    // What an agent held was for the scene just left.
    assert_ne!(editor.document_epoch, epoch);
    assert!(editor.session.revision() > revision);
    // The number of the park's drawn objects is gone with the switch.
    assert!(editor.other_scene_object(&shown).is_none());
    assert_eq!(editor.session.scene().objects.len(), index + 1);

    rename_own(&mut editor, "Park gate");
    let labels = hierarchy(&mut editor);
    assert!(labels.iter().any(|label| label == "Town square"));
    assert!(labels.iter().any(|label| label == "town.scene.json*"));

    // Each scene undoes its own steps.
    activate(&mut editor, TOWN);
    assert_eq!(editor.selection, HashSet::from([first.clone()]));
    assert!(editor.collapsed_objects.contains(&first));
    assert!(editor.session.is_dirty());
    editor.command(Action::Undo);
    assert_eq!(own_name(&editor.session), "Object of town.scene.json");
    assert!(!editor.session.is_dirty());
    activate(&mut editor, PARK);
    assert_eq!(own_name(&editor.session), "Park gate");
    editor.command(Action::Undo);
    assert_eq!(own_name(&editor.session), "Object of park.scene.json");
    activate(&mut editor, TOWN);
    editor.command(Action::Redo);
    assert_eq!(own_name(&editor.session), "Town square");
}

#[test]
fn save_writes_the_active_scene_alone_to_its_own_file() {
    let (_folder, mut editor) = town_and_park();
    rename_own(&mut editor, "Town square");
    activate(&mut editor, PARK);
    rename_own(&mut editor, "Park gate");
    assert!(editor.save());
    assert_eq!(saved_name(&editor, PARK), "Park gate");
    assert_eq!(saved_name(&editor, TOWN), "Object of town.scene.json");
    assert_eq!(editor.unsaved_scenes(), [TOWN]);
    assert!(editor.save_open_scenes());
    assert_eq!(saved_name(&editor, TOWN), "Town square");
    assert_eq!(saved_name(&editor, PARK), "Park gate");
    assert!(editor.unsaved_scenes().is_empty());
}

#[test]
fn save_all_writes_the_rest_when_one_fails_and_names_it() {
    let (_folder, mut editor) = project(&[TOWN, PARK, "mine.scene.json"]);
    for file in [PARK, "mine.scene.json"] {
        beside(&mut editor, file);
    }
    for (file, name) in [
        (TOWN, "Town square"),
        (PARK, "Park gate"),
        ("mine.scene.json", "Shaft"),
    ] {
        if editor.active_file() != file {
            activate(&mut editor, file);
        }
        rename_own(&mut editor, name);
    }
    // Something else wrote the park meanwhile: Save must not replace it.
    write(&editor.path.with_file_name(PARK), "another-program", 3.0);
    let theirs = fs::read(editor.path.with_file_name(PARK)).unwrap();
    editor.command(Action::SaveAllScenes);

    assert_eq!(
        editor.error.as_deref(),
        Some("Couldn't save park.scene.json. See the Console.")
    );
    assert_eq!(editor.unsaved_scenes(), [PARK]);
    assert_eq!(fs::read(editor.path.with_file_name(PARK)).unwrap(), theirs);
    assert_eq!(saved_name(&editor, TOWN), "Town square");
    assert_eq!(saved_name(&editor, "mine.scene.json"), "Shaft");
    editor.look_at_open_files();
    let park = editor
        .open_scenes
        .number_of(&editor.path.with_file_name(PARK))
        .and_then(|number| editor.open_scenes.position(number))
        .unwrap();
    assert_eq!(
        editor.open_scenes.others[park].on_disk,
        OnDisk::Changed(None)
    );
    assert_eq!(
        own_name(&editor.open_scenes.others[park].document.session),
        "Park gate"
    );
}

#[test]
fn leaving_asks_when_any_open_scene_is_unsaved() {
    let (_folder, mut editor) = town_and_park();
    rename_own(&mut editor, "Town square");
    activate(&mut editor, PARK);
    assert!(!editor.session.is_dirty());
    assert!(!editor.can_recover_scene());
    editor.request_exit(false);
    assert!(editor.close_pending && !editor.close_approved);
    editor.close_pending = false;
    assert!(editor.save_open_scenes());
    editor.request_exit(false);
    assert!(editor.close_approved);
}

#[test]
fn closing_an_unsaved_scene_asks_and_a_saved_one_closes() {
    let (_folder, mut editor) = town_and_park();
    rename_own(&mut editor, "Town square");
    activate(&mut editor, PARK);
    editor.ask_to_close_beside(0);
    assert!(editor.open_scenes.closing.is_some());
    assert_eq!(editor.open_scenes.others.len(), 1);
    // Nothing else starts while the question is open.
    let number = editor.open_scenes.others[0].number();
    assert!(editor.activate_scene(number, None).is_err());
    editor.open_scenes.closing = None;
    assert!(editor.save_open_scenes());
    editor.ask_to_close_beside(0);
    assert!(editor.open_scenes.is_empty());
    assert_eq!(saved_name(&editor, TOWN), "Town square");
}

#[test]
fn a_scene_is_not_left_while_something_is_held_or_asked() {
    let (_folder, mut editor) = town_and_park();
    let number = editor.open_scenes.others[0].number();
    let refused = |editor: &mut ComponentWorkspace| {
        assert_eq!(
            editor.activate_scene(number, None).unwrap_err(),
            Text::OpenScenesBusy.plain()
        );
        assert_eq!(editor.active_file(), TOWN);
    };
    editor.command(Action::Rename);
    editor.select(Some("own".into()));
    editor.command(Action::Rename);
    assert!(editor.hierarchy_rename.is_some());
    refused(&mut editor);
    editor.hierarchy_rename = None;
    editor.close_pending = true;
    refused(&mut editor);
    editor.close_pending = false;
    // Asset work puts its object or Undo step in the active scene when done.
    let (_worker, reply) = std::sync::mpsc::channel();
    editor.asset_import = Some(reply);
    refused(&mut editor);
    editor.asset_import = None;
    editor.terrain_placement = Some(None);
    refused(&mut editor);
    editor.terrain_placement = None;

    // A changed Inspector value is applied to the scene it was typed for.
    editor.select(Some("own".into()));
    editor.draft.as_mut().unwrap().name = "Typed name".into();
    editor.activate_scene(number, None).unwrap();
    assert_eq!(own_name(&editor.session), "Object of park.scene.json");
    activate(&mut editor, TOWN);
    assert_eq!(own_name(&editor.session), "Typed name");
}

#[test]
fn save_scene_as_keeps_the_other_scenes_and_their_unsaved_changes() {
    let (_folder, mut editor) = town_and_park();
    rename_own(&mut editor, "Town square");
    activate(&mut editor, PARK);
    let copy = editor.path.with_file_name("copy.scene.json");
    editor.session.scene().save_new(&copy).unwrap();
    editor.keep_open_scenes_for(&copy);
    let next = ComponentWorkspace::open_in_project(
        copy.clone(),
        ComponentSession::open(&copy).unwrap(),
        Some(&mut editor),
    );
    assert_eq!(next.active_file(), "copy.scene.json");
    assert_eq!(next.unsaved_scenes(), [TOWN]);
    assert_eq!(
        own_name(&next.open_scenes.others[0].document.session),
        "Town square"
    );
    // Any other scene opened in its place starts alone.
    let (_folder, mut editor) = town_and_park();
    let other = editor.path.with_file_name("other.scene.json");
    write(&other, "other", 0.0);
    let next = ComponentWorkspace::open_in_project(
        other.clone(),
        ComponentSession::open(&other).unwrap(),
        Some(&mut editor),
    );
    assert!(next.open_scenes.is_empty());
}

#[test]
fn one_open_scene_offers_and_keeps_nothing_new() {
    let (folder, mut editor) = project(&[TOWN, PARK]);
    let bytes = fs::read(&editor.path).unwrap();
    assert!(editor.open_scenes.is_empty());
    rename_own(&mut editor, "Town square");
    let revision = editor.session.revision();
    assert_eq!(revision, 1);
    assert_eq!(editor.other_scenes().count(), 0);
    editor.command(Action::Undo);
    assert!(editor.save_open_scenes());
    assert_eq!(fs::read(&editor.path).unwrap(), bytes);
    let folders = fs::read_dir(folder.path().join("open-scenes")).map(Iterator::count);
    assert_eq!(folders.unwrap_or(0), 0);
}

#[test]
fn save_scene_as_does_not_take_the_name_of_an_open_scene_without_a_file() {
    let (_folder, mut editor) = town_and_park();
    fs::remove_file(editor.path.with_file_name(PARK)).unwrap();
    assert_eq!(
        editor.save_variant(PARK).err().as_deref(),
        Some(SCENE_FILENAME_TAKEN)
    );
    assert!(!editor.path.with_file_name(PARK).exists());
    assert_eq!(editor.open_scenes.others.len(), 1);
}
