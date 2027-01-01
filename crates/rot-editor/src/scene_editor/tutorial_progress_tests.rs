use super::{
    conditions_tests::{component, Desk},
    progress::{Look, State},
    *,
};
use crate::scene_editor::{
    component_workspace::ComponentWorkspace, project_picker::templates::Template,
};
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::ComponentSession;
use serde_json::json;
use std::path::Path;

fn shown(progress: &Progress) -> &str {
    progress.step().map_or("the end", |step| &step.id)
}

fn select(desk: &mut Desk, name: &str) {
    let id = desk.object(name).id.clone();
    desk.selection = HashSet::from([id]);
}

fn add_controller(desk: &mut Desk, size: [f32; 2]) {
    desk.object("Cube").components.push(component(json!({
        "id": "controller", "enabled": true, "type": "character_controller",
        "radius": size[0], "height": size[1]
    })));
    desk.edited();
}

/// A walk tutorial at the step `id`, with the Cube found.
fn at(desk: &mut Desk, id: &str) -> Progress {
    desk.selection.clear();
    let mut progress = Progress::start(&WALK, &desk.file);
    progress.look(&desk.snapshot());
    select(desk, "Cube");
    assert_eq!(progress.look(&desk.snapshot()), Look::Step);
    let index = WALK.steps.iter().position(|step| step.id == id).unwrap();
    progress.show(index);
    progress.look(&desk.snapshot());
    assert_eq!(shown(&progress), id);
    progress
}

#[test]
fn a_step_goes_on_when_it_is_done() {
    let mut desk = Desk::new();
    let mut progress = Progress::start(&WALK, &desk.file);
    assert_eq!(progress.look(&desk.snapshot()), Look::Same);
    assert_eq!(progress.state(), State::Open);
    select(&mut desk, "Ground");
    assert_eq!(progress.look(&desk.snapshot()), Look::Same);
    select(&mut desk, "Cube");
    assert_eq!(progress.look(&desk.snapshot()), Look::Step);
    assert_eq!((shown(&progress), progress.index()), ("create-script", 1));
    assert_eq!(progress.look(&desk.snapshot()), Look::Same);
}

#[test]
fn a_step_already_done_waits() {
    let mut desk = Desk::new();
    select(&mut desk, "Cube");
    let mut progress = Progress::start(&WALK, &desk.file);
    assert_eq!(progress.look(&desk.snapshot()), Look::State);
    assert_eq!(
        (shown(&progress), progress.state()),
        ("select-cube", State::Done)
    );
    // Nor does it go on when something else changes.
    desk.edited();
    assert_eq!(progress.look(&desk.snapshot()), Look::Same);

    // Doing one step does not run through the ones that are done after it.
    let mut progress = at(&mut desk, "add-controller");
    desk.object("Cube").transform.translation[1] = 0.55;
    desk.object("Cube").transform.scale = [0.4, 1.0, 0.4];
    add_controller(&mut desk, [0.3, 1.0]);
    assert_eq!(progress.look(&desk.snapshot()), Look::Step);
    assert_eq!(
        (shown(&progress), progress.state()),
        ("shape-cube", State::Done)
    );
    progress.next();
    progress.look(&desk.snapshot());
    assert_eq!(
        (shown(&progress), progress.state()),
        ("size-controller", State::Done)
    );

    // Undone while it is shown, it can be done once more.
    desk.object("Cube").components.pop();
    add_controller(&mut desk, [0.3, 1.8]);
    assert_eq!(progress.look(&desk.snapshot()), Look::State);
    assert_eq!(progress.state(), State::Open);
    desk.object("Cube").components.pop();
    add_controller(&mut desk, [0.3, 1.0]);
    assert_eq!(progress.look(&desk.snapshot()), Look::Step);
    assert_eq!(shown(&progress), "solid-ground");
}

#[test]
fn what_another_scene_or_loading_brings_does_not_go_on() {
    let mut desk = Desk::new();
    desk.unload_assets();
    let mut progress = at(&mut desk, "create-script");
    assert_eq!(progress.state(), State::Open);
    desk.load_assets_with_walk();
    assert_eq!(progress.look(&desk.snapshot()), Look::State);
    assert_eq!(
        (shown(&progress), progress.state()),
        ("create-script", State::Done)
    );
}

#[test]
fn a_deleted_object_asks_for_another() {
    let mut desk = Desk::new();
    let mut progress = at(&mut desk, "add-controller");
    let index = {
        let mut objects = desk.scene.objects.iter();
        objects.position(|object| object.name == "Cube").unwrap()
    };
    let cube = desk.scene.objects.remove(index);
    desk.selection.clear();
    desk.edited();
    assert_eq!(progress.look(&desk.snapshot()), Look::State);
    assert_eq!(
        (shown(&progress), progress.state()),
        ("add-controller", State::Missing(0))
    );

    // Undo brings it back, and the step goes on from where it was.
    desk.scene.objects.push(cube.clone());
    desk.edited();
    assert_eq!(progress.look(&desk.snapshot()), Look::State);
    assert_eq!(
        (shown(&progress), progress.state()),
        ("add-controller", State::Open)
    );

    desk.scene.objects.pop();
    desk.edited();
    progress.look(&desk.snapshot());
    progress.back();
    progress.look(&desk.snapshot());
    assert_eq!(
        (shown(&progress), progress.state()),
        ("select-cube", State::Absent("Cube"))
    );
    let mut other = cube;
    other.id = "other".into();
    desk.scene.objects.push(other);
    desk.edited();
    progress.look(&desk.snapshot());
    assert_eq!(progress.state(), State::Open);
    select(&mut desk, "Cube");
    assert_eq!(progress.look(&desk.snapshot()), Look::Step);
    assert_eq!(progress.place().found["cube"], "other");
}

fn open(path: &Path, preferences: &Path) -> ComponentWorkspace {
    let mut editor = ComponentWorkspace::new(path.into(), ComponentSession::open(path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(preferences.into()));
    editor
}

fn select_named(editor: &mut ComponentWorkspace, name: &str) {
    let mut objects = editor.session.scene().objects.iter();
    let id = objects
        .find(|object| object.name == name)
        .unwrap()
        .id
        .clone();
    editor.select(Some(id));
}

/// Through the editor: Undo does not go back, Back looks again, and the
/// place is there in the next session, in another scene and after Leave.
#[test]
fn back_undo_and_resume_keep_the_place() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("main.scene.json");
    Template::Basic3d.save_new(&path).unwrap();
    let second = folder.path().join("second.scene.json");
    Template::Empty.save_new(&second).unwrap();
    let preferences = folder.path().join("editor.json");
    let here = |editor: &ComponentWorkspace| {
        let progress = editor.tutorial.as_ref().unwrap();
        (shown(progress).to_owned(), progress.state())
    };

    let mut editor = open(&path, &preferences);
    assert!(editor.tutorial_left_at(&WALK).is_none());
    editor.select(None);
    editor.start_tutorial(&WALK);
    editor.look_at_tutorial();
    assert_eq!(here(&editor), ("select-cube".into(), State::Open));
    select_named(&mut editor, "Cube");
    assert_eq!(editor.look_at_tutorial(), Look::Step);
    for _ in 0..2 {
        editor.tutorial_next();
        editor.look_at_tutorial();
    }
    assert_eq!(here(&editor), ("add-controller".into(), State::Open));
    let mut cube = {
        let mut objects = editor.session.scene().objects.iter();
        objects
            .find(|object| object.name == "Cube")
            .unwrap()
            .clone()
    };
    cube.components.push(component(
        json!({"id": "controller", "enabled": true, "type": "character_controller"}),
    ));
    let revision = editor.session.revision();
    editor.session.put_object(revision, cube).unwrap();
    assert_eq!(editor.look_at_tutorial(), Look::Step);
    assert_eq!(here(&editor), ("shape-cube".into(), State::Open));

    editor.command(Action::Undo);
    editor.look_at_tutorial();
    assert_eq!(here(&editor), ("shape-cube".into(), State::Open));
    editor.tutorial_back();
    editor.look_at_tutorial();
    assert_eq!(here(&editor), ("add-controller".into(), State::Open));
    editor.command(Action::Redo);
    assert_eq!(editor.look_at_tutorial(), Look::Step);
    editor.tutorial_back();
    editor.look_at_tutorial();
    assert_eq!(here(&editor), ("add-controller".into(), State::Done));
    editor.leave_tutorial();
    assert!(editor.tutorial.is_none());
    editor.command(Action::Save);

    // The next session.
    let mut editor = open(&path, &preferences);
    let left = editor.tutorial_left_at(&WALK).unwrap();
    assert_eq!(left.step.as_deref(), Some("add-controller"));
    editor.resume_tutorial(&WALK);
    editor.look_at_tutorial();
    assert_eq!(here(&editor), ("add-controller".into(), State::Done));

    // Another scene of the project and back.
    let session = ComponentSession::open(&second).unwrap();
    let mut other = ComponentWorkspace::open_in_project(second, session, Some(&mut editor));
    other.look_at_tutorial();
    assert_eq!(here(&other), ("add-controller".into(), State::Elsewhere));
    let session = ComponentSession::open(&path).unwrap();
    let mut editor = ComponentWorkspace::open_in_project(path, session, Some(&mut other));
    editor.look_at_tutorial();
    assert_eq!(here(&editor), ("add-controller".into(), State::Done));

    // The end is kept too, and Start Again forgets it.
    editor.adopt_workspace(Workspace::at_for_test(preferences.clone()));
    for _ in 0..WALK.steps.len() {
        editor.tutorial_next();
    }
    editor.look_at_tutorial();
    assert_eq!(here(&editor).0, "the end");
    assert_eq!(editor.tutorial_left_at(&WALK).unwrap().step, None);
    editor.tutorial_back();
    assert_eq!(here(&editor).0, "save");
    editor.start_tutorial(&WALK);
    let left = editor.tutorial_left_at(&WALK).unwrap();
    assert_eq!(left.step.as_deref(), Some("select-cube"));
    assert!(left.found.is_empty());
    let project = std::fs::read_dir(folder.path()).unwrap();
    let files = project.map(|file| std::fs::read_to_string(file.unwrap().path()));
    let named = files.flatten().filter(|text| text.contains("select-cube"));
    assert_eq!(named.count(), 1, "only the preferences name the step");
}

#[test]
fn a_place_the_tutorial_no_longer_has_starts_it_again() {
    let desk = Desk::new();
    let mut place = Progress::start(&WALK, &desk.file).place();
    place.step = Some("gone".into());
    place.found.insert("cube".into(), "object".into());
    let mut progress = Progress::resume(&WALK, &place);
    progress.look(&desk.snapshot());
    assert_eq!(progress.index(), 0);
    assert!(progress.place().found.is_empty());
}
