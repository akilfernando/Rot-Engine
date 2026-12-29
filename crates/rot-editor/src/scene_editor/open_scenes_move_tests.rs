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
