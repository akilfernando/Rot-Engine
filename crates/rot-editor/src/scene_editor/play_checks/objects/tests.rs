use super::*;
use crate::scene_editor::play_checks::{
    suite::tests::Project,
    trial::tests::{Bench, SMALL},
};

const PICK: &str = "Choose Object";

fn enabled(object_id: &str) -> Expectation {
    Expectation {
        select: Selection::ObjectEnabled {
            object_id: object_id.into(),
        },
        comparison: Comparison::Equals {
            expected: StateValue::Bool(true),
            tolerance: None,
        },
    }
}

/// A room with two objects named Crate, one of them on a Shelf, and a check.
/// Returns their IDs, the one on the shelf first.
fn two_crates() -> (Project, Bench, String, String) {
    let project = Project::new();
    project.scene("room", None);
    let mut bench = Bench::open(project.root.join("room.scene.json"));
    let ids: Vec<String> = bench
        .editor
        .play_check_workspace()
        .0
        .scene()
        .objects
        .iter()
        .map(|object| object.id.clone())
        .collect();
    bench.save_edit(&ids[2], |object| object.name = "Shelf".into());
    bench.save_edit(&ids[0], |object| {
        object.name = "Crate".into();
        object.parent = Some(ids[2].clone());
    });
    bench.save_edit(&ids[1], |object| object.name = "Crate".into());
    project.check("room", 12, 12.);
    bench.run(DialogAction::Reopen);
    bench.editor.play_checks.page = Page::Edit;
    (project, bench, ids[0].clone(), ids[1].clone())
}

fn chosen(bench: &Bench) -> String {
    let draft = bench.editor.play_checks.draft.as_ref().unwrap();
    match &draft.expectations[0].select {
        Selection::ObjectEnabled { object_id } | Selection::Translation { object_id } => {
            object_id.clone()
        }
        _ => panic!("the assertion looks at an object"),
    }
}

fn expect(bench: &mut Bench, select: Expectation) {
    let draft = bench.editor.play_checks.draft.as_mut().unwrap();
    draft.expectations = vec![select];
}

#[test]
fn the_keyboard_picks_one_of_two_objects_with_the_same_name() {
    let (_project, mut bench, on_shelf, _) = two_crates();
    expect(&mut bench, enabled(""));
    assert!(bench.shows(Text::ScriptNoneObject.plain()));
    assert!(!bench.shows(Text::ObjectId.plain()));
    assert!(bench.press_by_keyboard(PICK));
    let labels = bench.labels();
    for label in ["Crate", "Crate (Shelf)", "Shelf"] {
        assert!(labels.iter().any(|row| row == label), "{labels:?}");
    }
    assert!(bench.press_by_keyboard("Crate (Shelf)"));
    assert_eq!(chosen(&bench), on_shelf);

    let saved = bench.run(DialogAction::Save);
    assert_eq!(saved["state"], "complete", "{saved}");
    let case = PlayCheck::decode(&bench.sidecar()).unwrap();
    assert!(matches!(
        &case.expectations[0].select,
        Selection::ObjectEnabled { object_id } if *object_id == on_shelf
    ));

    let mut reopened = Bench::open(bench.path.clone());
    reopened.run(DialogAction::Reopen);
    reopened.editor.play_checks.page = Page::Edit;
    assert!(reopened.shows("Crate (Shelf)"));
    assert_eq!(chosen(&reopened), on_shelf);
    let run = reopened.run(DialogAction::Run);
    assert_eq!(run["report"]["status"], "passed", "{run}");
}

#[test]
fn a_missing_object_is_shown_and_stays_until_another_is_chosen() {
    let (_project, mut bench, _, root) = two_crates();
    let mut moved = enabled("gone");
    moved.select = Selection::Translation {
        object_id: "gone".into(),
    };
    moved.comparison = Comparison::Equals {
        expected: StateValue::Vec3([0.; 3]),
        tolerance: None,
    };
    expect(&mut bench, moved);
    assert!(bench.shows("Missing (gone)"));
    let saved = bench.run(DialogAction::Save);
    assert_eq!(saved["state"], "complete", "{saved}");
    assert_eq!(chosen(&bench), "gone");
    let run = bench.run(DialogAction::Run);
    assert_eq!(run["report"]["status"], "assertion_failed", "{run}");

    bench.editor.play_checks.page = Page::Edit;
    assert!(bench.press_by_keyboard(PICK));
    assert!(bench.press_by_keyboard("Crate"));
    assert_eq!(chosen(&bench), root);
    assert!(!bench.shows("Missing (gone)"));
}

#[test]
fn a_check_that_loads_another_scene_keeps_the_typed_id() {
    let (_project, mut bench, _, _) = two_crates();
    expect(&mut bench, enabled("only-in-the-next-room"));
    bench.editor.play_checks.destination_file = "next.scene.json".into();
    assert!(bench.shows(Text::ObjectId.plain()));
    assert!(bench.shows("only-in-the-next-room"));
    assert!(!bench.labels().iter().any(|row| row.contains("Missing")));
}

#[test]
fn unsaved_edits_do_not_change_the_list_and_siblings_show_their_ids() {
    let (_project, mut bench, on_shelf, root) = two_crates();
    bench.save_edit(&root, |object| object.parent = None);
    let shelf = {
        let (session, _) = bench.editor.play_check_workspace();
        session.scene().objects[2].id.clone()
    };
    bench.save_edit(&root, |object| object.parent = Some(shelf));
    let (session, _) = bench.editor.play_check_workspace();
    let mut list = SavedObjects::default();
    list.refresh(session.path(), None);
    assert!(list.choices(session.path()).is_none());
    list.refresh(session.path(), session.saved_pin());
    let names = |list: &SavedObjects| -> Vec<String> {
        let objects = list.choices(session.path()).unwrap();
        objects.iter().map(|object| object.name.clone()).collect()
    };
    let saved = names(&list);
    for id in [on_shelf, root] {
        assert!(
            saved.contains(&format!("Crate (Shelf) · {id}")),
            "{saved:?}"
        );
    }
    list.refresh(session.path(), None);
    assert_eq!(names(&list), saved);
    let other = Some(std::path::Path::new("other.scene.json"));
    list.refresh(other, None);
    assert!(list.choices(other).is_none());
}

#[test]
fn saves_made_while_the_dialog_is_closed_reach_the_list() {
    let (_project, mut bench, on_shelf, root) = two_crates();
    expect(&mut bench, enabled(&root));
    assert!(bench.shows("Crate"));
    bench.editor.play_checks.open = false;
    bench.save_edit(&root, |object| object.name = "Goal".into());
    bench.frame(Vec::new());
    let unsaved = bench.edited(&on_shelf, |object| object.name = "Not saved".into());
    bench.show(bench.path.clone(), unsaved);
    bench.frame(Vec::new());
    assert!(bench.shows("Goal"), "{:?}", bench.labels());
    assert!(bench.press_by_keyboard(PICK));
    let labels = bench.labels();
    assert!(labels.iter().any(|row| row == "Crate"), "{labels:?}");
    assert!(!labels.iter().any(|row| row == "Not saved"), "{labels:?}");
}

#[test]
fn a_scene_edited_before_the_dialog_first_opens_still_has_its_list() {
    let (project, bench, on_shelf, root) = two_crates();
    let mut bench = Bench::open(bench.path.clone());
    bench.run(DialogAction::Reopen);
    bench.editor.play_checks.page = Page::Edit;
    expect(&mut bench, enabled(&root));
    bench.frame(Vec::new());
    let unsaved = bench.edited(&on_shelf, |object| object.name = "Not saved".into());
    bench.show(bench.path.clone(), unsaved.clone());
    assert!(bench.shows("Crate"), "{:?}", bench.labels());
    assert!(!bench.shows(Text::ObjectId.plain()));

    // Another scene beside it, and back while this one is still unsaved.
    project.scene("hall", None);
    let (room, hall) = (bench.path.clone(), project.root.join("hall.scene.json"));
    let other = rot_scene::component_scene::ComponentSession::open(&hall).unwrap();
    bench.show(hall, other);
    bench.labels();
    bench.show(room, unsaved);
    assert!(bench.shows("Crate"), "{:?}", bench.labels());
}

#[test]
fn a_long_list_of_parents_stays_inside_a_small_window() {
    let (_project, mut bench, on_shelf, _) = two_crates();
    let shelf = bench.editor.play_check_workspace().0.scene().objects[2]
        .id
        .clone();
    bench.save_edit(&shelf, |object| {
        object.name = "Long Shelf ".repeat(11).trim().into()
    });
    expect(&mut bench, enabled(""));
    for size in SMALL {
        bench.size = size;
        assert!(bench.fits(Text::PlayChecksObject.plain()), "{size}");
        assert!(bench.fits(Text::ScriptNoneObject.plain()), "{size}");
        assert!(bench.press_by_keyboard(PICK));
        assert!(bench.fits("Crate"), "{size}");
        assert!(bench.press_by_keyboard("Crate"));
        expect(&mut bench, enabled(&on_shelf));
        bench.labels();
        expect(&mut bench, enabled(""));
    }
}
