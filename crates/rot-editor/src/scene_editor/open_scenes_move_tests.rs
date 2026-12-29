use super::super::open_scenes::tests::{beside, project, write};
use super::*;
use rot_scene::component_scene::ComponentScene;

const TOWN: &str = "town.scene.json";
const PARK: &str = "park.scene.json";

/// Town is active with a Lantern, ID `own`, holding a Flame. Park beside it
/// has an object with the ID `own` too.
fn town_and_park() -> (tempfile::TempDir, ComponentWorkspace) {
    let (folder, mut editor) = project(&[TOWN, PARK]);
    let mut lantern = object(&editor.session, "own").unwrap().clone();
    lantern.name = "Lantern".into();
    let mut flame = lantern.clone();
    flame.id = "flame".into();
    flame.name = "Flame".into();
    flame.parent = Some("own".into());
    flame.components.clear();
    let revision = editor.session.revision();
    editor.session.put_objects(revision, vec![lantern]).unwrap();
    editor
        .session
        .put_object(editor.session.revision(), flame)
        .unwrap();
    assert!(editor.save());
    beside(&mut editor, PARK);
    (folder, editor)
}

fn object<'a>(session: &'a ComponentSession, id: &str) -> Option<&'a ObjectNode> {
    session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == id)
}

fn named(scene: &ComponentScene, name: &str) -> usize {
    let named = |object: &&ObjectNode| object.name == name;
    scene.objects.iter().filter(named).count()
}

fn park(editor: &ComponentWorkspace) -> &OpenScene {
    let other = &editor.open_scenes.others[0];
    assert_eq!(other.file(), PARK);
    other
}

fn activate_other(editor: &mut ComponentWorkspace) {
    let number = editor.open_scenes.others[0].number();
    editor.activate_scene(number, None).unwrap();
}

fn move_lantern(editor: &mut ComponentWorkspace) {
    let number = park(editor).number();
    editor.move_to_scene(number, Some("own"));
    assert_eq!(editor.error, None);
    assert!(editor.open_scenes.moving.is_none());
    assert_eq!(named(editor.session.scene(), "Lantern"), 0);
    assert_eq!(named(editor.session.scene(), "Flame"), 0);
    let there = park(editor).document.session.scene();
    assert_eq!(named(there, "Lantern"), 1);
    assert_eq!(named(there, "Flame"), 1);
    assert_eq!(named(there, "Object of park.scene.json"), 1);
}

#[test]
fn a_move_there_and_back_is_one_undo_step_in_both_scenes() {
    let (_folder, mut editor) = town_and_park();
    let before = [
        editor.session.scene().clone(),
        park(&editor).document.session.scene().clone(),
    ];
    move_lantern(&mut editor);
    assert_eq!(editor.unsaved_scenes(), [TOWN, PARK]);
    let label = editor.session.history_label(true).unwrap().to_owned();
    assert_eq!(label, "Move to park.scene.json");
    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    assert_eq!(editor.session.scene(), &before[0]);
    assert_eq!(park(&editor).document.session.scene(), &before[1]);
    assert!(editor.unsaved_scenes().is_empty());
    editor.command(Action::Redo);
    assert_eq!(named(park(&editor).document.session.scene(), "Lantern"), 1);

    // Undo from the scene the objects went to does the same.
    activate_other(&mut editor);
    let label = editor.session.history_label(true).unwrap().to_owned();
    assert_eq!(label, "Move from town.scene.json");
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before[1]);
    let town = &editor.open_scenes.others[0];
    assert_eq!(town.document.session.scene(), &before[0]);
    editor.command(Action::Redo);
    // And the objects go back with a move of their own.
    let lantern = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == "Lantern")
        .unwrap()
        .id
        .clone();
    assert_ne!(lantern, "own", "the park had that ID already");
    let number = editor.open_scenes.others[0].number();
    editor.move_to_scene(number, Some(&lantern));
    assert_eq!(editor.error, None);
    assert_eq!(editor.session.scene().objects, before[1].objects);
    let town = editor.open_scenes.others[0].document.session.scene();
    assert_eq!(named(town, "Lantern"), 1);
    assert_eq!(named(town, "Flame"), 1);
}

#[test]
fn undo_after_a_later_edit_in_the_other_scene_changes_nothing_and_says_so() {
    let (_folder, mut editor) = town_and_park();
    move_lantern(&mut editor);
    activate_other(&mut editor);
    let mut later = object(&editor.session, "own").unwrap().clone();
    later.name = "Later".into();
    editor
        .session
        .put_object(editor.session.revision(), later)
        .unwrap();
    activate_other(&mut editor);
    let now = editor.session.scene().clone();
    editor.command(Action::Undo);
    assert_eq!(
        editor.error.as_deref(),
        Some("Undo the later changes in park.scene.json first.")
    );
    assert_eq!(editor.session.scene(), &now);
    // An agent's Undo never writes to the scene it does not work with.
    assert!(editor
        .history_step(editor.session.revision(), true)
        .is_err());
    activate_other(&mut editor);
    editor.command(Action::Undo);
    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    let town = editor.open_scenes.others[0].document.session.scene();
    assert_eq!(named(town, "Lantern"), 1);
    assert_eq!(named(editor.session.scene(), "Lantern"), 0);
}

#[test]
fn closing_the_other_scene_never_loses_the_moved_objects() {
    // Closed without saving: its file has no Lantern, so Undo brings it back.
    let (_folder, mut editor) = town_and_park();
    move_lantern(&mut editor);
    editor.ask_to_close_beside(0);
    assert!(editor.open_scenes.closing.is_some());
    editor.open_scenes.closing = None;
    editor.close_beside(0);
    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    assert_eq!(named(editor.session.scene(), "Lantern"), 1);
    editor.command(Action::Redo);
    assert!(editor.error.is_some());
    assert_eq!(named(editor.session.scene(), "Lantern"), 1);

    // Closed after a save: its file has the Lantern, so it is not doubled.
    let (_folder, mut editor) = town_and_park();
    move_lantern(&mut editor);
    assert!(editor.save_open_scenes());
    editor.close_beside(0);
    editor.command(Action::Undo);
    assert_eq!(editor.error.as_deref(), Some(Text::MoveOtherGone.plain()));
    assert_eq!(named(editor.session.scene(), "Lantern"), 0);
}

#[test]
fn references_that_would_cross_are_shown_before_anything_moves() {
    use rot_scene::component_scene::Component;
    let (_folder, mut editor) = town_and_park();
    let mut first = editor.session.scene().objects[0].clone();
    let holder = first.name.clone();
    let mut joint = component_inspector::AddComponent::Joint.instance("hinge".into());
    let Component::Joint { connected_body, .. } = &mut joint.kind else {
        unreachable!()
    };
    *connected_body = Some("own".into());
    first.components.push(joint);
    editor
        .session
        .put_object(editor.session.revision(), first)
        .unwrap();
    editor.refresh();
    let before = editor.session.scene().clone();
    let number = park(&editor).number();
    editor.move_to_scene(number, Some("own"));
    let moving = editor.open_scenes.moving.take().unwrap();
    assert_eq!(moving.lost.len(), 1);
    assert!(
        moving.lost[0].starts_with(&holder) && moving.lost[0].ends_with("its target goes."),
        "{}",
        moving.lost[0]
    );
    assert_eq!(
        moving.effect,
        "Objects to move from town.scene.json to park.scene.json: 2."
    );
    assert_eq!(editor.session.scene(), &before);
    editor
        .make_scene_move(moving.number, moving.plan, &moving.lost)
        .unwrap();
    let joint = editor.session.scene().objects[0].components.last().unwrap();
    assert!(matches!(
        &joint.kind,
        Component::Joint {
            connected_body: None,
            ..
        }
    ));
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before);
}

#[test]
fn nothing_moves_to_a_scene_that_could_not_be_saved() {
    let (_folder, mut editor) = town_and_park();
    let number = park(&editor).number();
    activate_other(&mut editor);
    let mut edited = object(&editor.session, "own").unwrap().clone();
    edited.name = "Edited".into();
    editor
        .session
        .put_object(editor.session.revision(), edited)
        .unwrap();
    activate_other(&mut editor);
    assert!(editor.open_scenes.position(number).is_none());
    write(&editor.path.with_file_name(PARK), "changed", 2.0);
    editor.look_at_open_files();
    let number = park(&editor).number();
    editor.move_to_scene(number, Some("own"));
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::OpenScenesChanged.plain())
    );
    assert_eq!(named(editor.session.scene(), "Lantern"), 1);
}

/// Save the active scene's `own` object as a prefab, and say its asset ID.
fn prefab_of_own(editor: &mut ComponentWorkspace) -> String {
    editor.select(Some("own".into()));
    editor.save_selection_as_prefab();
    let link = editor.session.scene().prefabs.get("own");
    link.expect("own is an instance now").asset.clone()
}

/// Write `asset` again as another editor or a teammate would.
fn change_prefab(
    editor: &mut ComponentWorkspace,
    asset: &str,
    change: impl FnOnce(&mut serde_json::Value),
) {
    let old = &editor.prefab_files[asset];
    let mut json: serde_json::Value = serde_json::from_slice(&old.bytes).unwrap();
    change(&mut json);
    let json = serde_json::to_vec(&json).unwrap();
    let source = rot_scene::component_scene::PrefabSource::read_json(&json).unwrap();
    let edit = rot_scene::component_scene::PrefabFileEdit {
        asset: asset.into(),
        path_hint: old.source.clone(),
        before: Some(old.bytes.clone()),
        after: Some(source.bytes().unwrap().into()),
    };
    let root = project_directory(&editor.path).to_owned();
    let edit = prefabs::publish(&root, &editor.prefab_files, &edit).unwrap();
    editor.accept_prefab_edit(edit);
}

fn grow(prefab: &mut serde_json::Value) {
    let objects = prefab["scene"]["objects"].as_array_mut().unwrap();
    let mut extra = objects[0].clone();
    extra["parent"] = extra["id"].clone();
    extra["id"] = "extra".into();
    extra["name"] = "Extra".into();
    extra["components"] = serde_json::json!([]);
    objects.push(extra);
}

#[test]
fn a_prefab_change_after_a_move_never_loses_the_moved_objects() {
    let (_folder, mut editor) = town_and_park();
    // The park uses a prefab.
    activate_other(&mut editor);
    let asset = prefab_of_own(&mut editor);
    assert!(editor.save());
    activate_other(&mut editor);
    move_lantern(&mut editor);
    assert!(editor.save(), "the town's file has no Lantern now");
    assert_eq!(editor.discarded_moves(0), Some(Text::MoveDiscarded));

    // The prefab changes, and the park takes it in when it is the active one.
    change_prefab(&mut editor, &asset, grow);
    activate_other(&mut editor);
    assert_eq!(editor.session.history_position(), (0, 0));
    assert_eq!(named(editor.session.scene(), "Lantern"), 1);
    activate_other(&mut editor);
    editor.command(Action::Undo);
    let ended = Text::MoveUndoEnded.plain().replace("{file}", PARK);
    assert_eq!(editor.error.as_deref(), Some(ended.as_str()));

    // Closed without saving, the park's file has no Lantern either.
    assert_eq!(editor.discarded_moves(0), Some(Text::MoveDiscarded));
    editor.close_beside(0);
    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    assert_eq!(named(editor.session.scene(), "Lantern"), 1);
}

#[test]
fn closing_says_when_no_undo_holds_the_moved_objects() {
    let (_folder, mut editor) = town_and_park();
    // This time the town, which the objects leave, loses its Undo steps.
    let asset = {
        let mut keeper = object(&editor.session, "own").unwrap().clone();
        keeper.id = "keeper".into();
        keeper.name = "Keeper".into();
        keeper.components.clear();
        let revision = editor.session.revision();
        editor.session.put_object(revision, keeper).unwrap();
        editor.select(Some("keeper".into()));
        editor.save_selection_as_prefab();
        editor.session.scene().prefabs["keeper"].asset.clone()
    };
    move_lantern(&mut editor);
    assert_eq!(editor.discarded_moves(0), Some(Text::MoveDiscarded));
    change_prefab(&mut editor, &asset, grow);
    editor.prefab_refresh_pending = true;
    editor.reconcile_prefabs();
    assert_eq!(editor.session.history_position(), (0, 0));
    assert_eq!(editor.discarded_moves(0), Some(Text::MoveDiscardedLost));
}

#[test]
fn undo_of_create_prefab_is_refused_while_another_scene_uses_it() {
    let (_folder, mut editor) = town_and_park();
    let asset = prefab_of_own(&mut editor);
    let file = project_directory(&editor.path).join(&editor.prefab_files[&asset].source);
    activate_other(&mut editor);
    let placed = editor
        .place_prefab(&asset, None, Transform::default(), None)
        .unwrap();
    activate_other(&mut editor);
    editor.command(Action::Undo);
    let used = Text::OpenScenesPrefabUsed.plain().replace("{file}", PARK);
    assert!(editor.error.as_deref().unwrap().contains(&used));
    assert!(file.is_file());
    assert!(editor.session.scene().prefabs.contains_key("own"));

    // With the instance gone from the park, Undo works as with one scene.
    activate_other(&mut editor);
    editor.select(Some(placed));
    editor.command(Action::Delete);
    activate_other(&mut editor);
    editor.command(Action::Undo);
    assert_eq!(editor.error, None);
    assert!(!file.exists());
}

/// Give `object`'s light, its only component, this range.
fn light(object: &mut ObjectNode, id: &str, range: f64) {
    let light = serde_json::json!({
        "id": id, "enabled": true, "type": "light",
        "color": [1.0, 1.0, 1.0], "intensity": 1.0,
        "kind": {"type": "point", "range": range},
    });
    object.components = vec![serde_json::from_value(light).unwrap()];
}

#[test]
fn a_changed_field_the_prefab_lost_is_named_for_a_scene_beside_too() {
    let (_folder, mut editor) = town_and_park();
    let mut flame = object(&editor.session, "flame").unwrap().clone();
    light(&mut flame, "flame-light", 4.0);
    let revision = editor.session.revision();
    editor.session.put_object(revision, flame).unwrap();
    let asset = prefab_of_own(&mut editor);
    activate_other(&mut editor);
    let placed = editor
        .place_prefab(&asset, None, Transform::default(), None)
        .unwrap();
    let flame = |object: &&ObjectNode| object.parent.as_deref() == Some(placed.as_str());
    let objects = &editor.session.scene().objects;
    let mut changed = objects.iter().find(flame).unwrap().clone();
    let id = changed.components[0].id.clone();
    light(&mut changed, &id, 9.0);
    let revision = editor.session.revision();
    editor.session.put_object(revision, changed).unwrap();
    assert!(editor.save());
    // Opened again beside the town, the park has no Undo steps.
    activate_other(&mut editor);
    editor.close_beside(0);
    beside(&mut editor, PARK);

    change_prefab(&mut editor, &asset, |prefab| {
        for object in prefab["scene"]["objects"].as_array_mut().unwrap() {
            if object["name"] == "Flame" {
                object["components"] = serde_json::json!([]);
            }
        }
    });
    editor.settle_open_scenes();
    let objects = &park(&editor).document.session.scene().objects;
    let flame = objects.iter().find(|object| object.name == "Flame");
    assert!(flame.unwrap().components.is_empty());
    let warned: Vec<_> = editor
        .console
        .entries()
        .filter(|entry| entry.level == crate::console::Level::Warning)
        .filter(|entry| entry.text.starts_with(PARK))
        .collect();
    assert_eq!(warned.len(), 1);
    assert!(warned[0].text.contains("kind.range of Flame's light"));
}
