//! The Inspector's search field (P5B-260) through the drawn Inspector.
use super::component_inspector_commit_tests::Rig;
use super::*;
use crate::scene_editor::component_inspector::AddComponent;

/// Every piece of text drawn this frame.
fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => out.push(text.galley.job.text.clone()),
            egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for shape in shapes {
        walk(&shape.shape, &mut out);
    }
    out
}

fn body_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::RigidBody.instance("body".into()));
    })
}

/// Draw frames until `done` holds for the drawn text, at most 60.
fn until(rig: &mut Rig, done: impl Fn(&[String]) -> bool) -> Vec<String> {
    let mut drawn = Vec::new();
    for _ in 0..60 {
        drawn = texts(&rig.frame(vec![]));
        if done(&drawn) {
            return drawn;
        }
    }
    panic!("condition never held; drawn: {drawn:?}");
}

fn has(drawn: &[String], text: Text) -> bool {
    drawn.iter().any(|line| line == text.plain())
}

fn search(rig: &mut Rig, text: &str) {
    rig.editor.inspector_search.text = text.into();
}

/// A match in one card shows that row and that card; rows and cards
/// without a match go, and come back when the text is cleared.
#[test]
fn a_match_in_one_card_shows_only_that_row() {
    let mut rig = body_rig();
    let drawn = until(&mut rig, |drawn| has(drawn, Text::ComponentMass));
    assert!(has(&drawn, Text::ComponentPosition) && has(&drawn, Text::ComponentLinearDamping));
    search(&mut rig, "MAS");
    let drawn = until(&mut rig, |drawn| {
        !has(drawn, Text::ComponentPosition) && has(drawn, Text::ComponentMass)
    });
    assert!(has(&drawn, Text::ComponentMass));
    assert!(has(&drawn, Text::ComponentRigidBody), "its card stays");
    assert!(!has(&drawn, Text::ComponentLinearDamping));
    assert!(
        !has(&drawn, Text::ComponentTransform),
        "a card with no match goes"
    );
    search(&mut rig, "");
    let drawn = until(&mut rig, |drawn| has(drawn, Text::ComponentPosition));
    assert!(has(&drawn, Text::ComponentLinearDamping));
    assert_eq!(rig.editor.session.revision(), 0);
}

/// A card whose title matches shows every row; text that matches nothing
/// says so.
#[test]
fn a_card_title_match_shows_all_its_rows_and_no_match_says_so() {
    let mut rig = body_rig();
    search(&mut rig, "rigid");
    let drawn = until(&mut rig, |drawn| !has(drawn, Text::ComponentPosition));
    assert!(has(&drawn, Text::ComponentMass) && has(&drawn, Text::ComponentLinearDamping));
    assert!(has(&drawn, Text::ComponentBodyType));
    search(&mut rig, "zzzz");
    let drawn = until(&mut rig, |drawn| has(drawn, Text::InspectorSearchEmpty));
    assert!(!has(&drawn, Text::ComponentMass) && !has(&drawn, Text::ComponentRigidBody));
}

/// A vector row (Position) and a check box row (Continuous Collision) are
/// found by their labels like any other row.
#[test]
fn vector_and_check_box_rows_are_found_by_label() {
    let mut rig = body_rig();
    search(&mut rig, "posit");
    let drawn = until(&mut rig, |drawn| {
        !has(drawn, Text::ComponentMass) && has(drawn, Text::ComponentPosition)
    });
    assert!(has(&drawn, Text::ComponentPosition));
    assert!(!has(&drawn, Text::ComponentRotation));
    search(&mut rig, "continuous");
    let drawn = until(&mut rig, |drawn| {
        !has(drawn, Text::ComponentPosition) && has(drawn, Text::ComponentContinuousCollision)
    });
    assert!(has(&drawn, Text::ComponentContinuousCollision));
    assert!(!has(&drawn, Text::ComponentMass));
}

/// A collapsed card with a match opens while the search is on and is
/// collapsed again after.
#[test]
fn a_collapsed_card_opens_while_searching_and_closes_after() {
    let mut rig = body_rig();
    rig.ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let output = rig.frame_output(vec![]);
    let title = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text)
                if text.galley.job.text == Text::ComponentRigidBody.plain() =>
            {
                Some(text.pos + text.galley.size() / 2.0)
            }
            _ => None,
        })
        .expect("Rigid Body title");
    let click = |pressed| egui::Event::PointerButton {
        pos: title,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    rig.frame(vec![egui::Event::PointerMoved(title), click(true)]);
    rig.frame(vec![click(false)]);
    until(&mut rig, |drawn| {
        !has(drawn, Text::ComponentMass) && has(drawn, Text::ComponentRigidBody)
    });
    search(&mut rig, "mass");
    until(&mut rig, |drawn| has(drawn, Text::ComponentMass));
    search(&mut rig, "");
    let drawn = until(&mut rig, |drawn| has(drawn, Text::ComponentPosition));
    assert!(!has(&drawn, Text::ComponentMass), "collapsed again");
}

/// With several objects selected the shared rows filter the same way.
#[test]
fn several_selected_objects_filter_their_shared_rows() {
    let mut rig = Rig::new(|scene| {
        for object in scene.objects.iter_mut().take(2) {
            object
                .components
                .retain(|component| !matches!(component.kind, Component::RigidBody { .. }));
            object
                .components
                .push(AddComponent::RigidBody.instance(format!("{}-body", object.id)));
        }
    });
    let ids: Vec<_> = rig.editor.session.scene().objects[..2]
        .iter()
        .map(|object| object.id.clone())
        .collect();
    rig.editor.selection = ids.into_iter().collect();
    rig.editor.rebuild_draft();
    until(&mut rig, |drawn| {
        drawn
            .iter()
            .any(|line| line.ends_with(Text::ComponentObjectsSelected.plain()))
    });
    assert!(rig.editor.multi_draft.is_some());
    search(&mut rig, "mass");
    let drawn = until(&mut rig, |drawn| {
        !has(drawn, Text::ComponentPosition) && has(drawn, Text::ComponentMass)
    });
    assert!(!has(&drawn, Text::ComponentContinuousCollision));
}

/// A half-typed number stays in its field, with focus, when other rows are
/// hidden around it and when the search text changes while it is edited;
/// Enter then commits it to the right property.
#[test]
fn a_half_typed_number_survives_the_search() {
    let mut rig = body_rig();
    search(&mut rig, "mass");
    until(&mut rig, |drawn| {
        !has(drawn, Text::ComponentPosition) && has(drawn, Text::ComponentMass)
    });
    rig.type_in(Text::ComponentMass, "7.5");
    // The typed text settles as an undo point after a pause.
    let typed = |rig: &mut Rig| {
        (0..200).find_map(|_| {
            rig.frame(vec![]);
            rig.editor
                .unfinished_field(&rig.ctx)
                .map(|field| field.text)
        })
    };
    assert_eq!(typed(&mut rig).as_deref(), Some("7.5"));
    // The text changes while Mass is being edited: Mass stays.
    search(&mut rig, "zzzz");
    let drawn = until(&mut rig, |drawn| has(drawn, Text::ComponentMass));
    assert!(!has(&drawn, Text::InspectorSearchEmpty));
    assert_eq!(typed(&mut rig).as_deref(), Some("7.5"), "typing still kept");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let Component::RigidBody { mass, .. } = &rig.editor.session.scene().objects[0]
        .components
        .iter()
        .find(|component| component.id == "body")
        .unwrap()
        .kind
    else {
        panic!("rigid body");
    };
    assert_eq!(*mass, 7.5);
    // Focus left Mass: the waiting text now filters.
    until(&mut rig, |drawn| has(drawn, Text::InspectorSearchEmpty));
}

/// The text stays when another object is selected; Escape in the field
/// clears it; the command focuses the field.
#[test]
fn the_text_stays_across_selections_and_escape_clears_it() {
    let mut rig = body_rig();
    search(&mut rig, "mass");
    until(&mut rig, |drawn| !has(drawn, Text::ComponentPosition));
    let other = rig.editor.session.scene().objects[1].id.clone();
    rig.editor.select(Some(other.clone()));
    until(&mut rig, |drawn| !has(drawn, Text::ComponentPosition));
    assert_eq!(rig.editor.inspector_search.text, "mass");

    rig.editor.command(Action::FindProperties);
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig.key(egui::Key::Escape);
    let drawn = until(&mut rig, |drawn| has(drawn, Text::ComponentPosition));
    assert!(rig.editor.inspector_search.text.is_empty(), "{drawn:?}");
    assert!(
        rig.editor.selection.contains(&other),
        "Escape kept the selection"
    );
}

/// Script properties are rows like any other.
#[test]
fn script_properties_are_found_by_name() {
    let mut rig = super::script_hint_tests::Rig::with_script(
        r#"return {
            properties = { jump_height = 2, run_speed = 5 },
            on_update = function() end,
        }"#,
        serde_json::json!({}),
        |_| {},
    );
    let texts_now = |rig: &mut super::script_hint_tests::Rig| texts(&rig.frame(vec![]));
    let mut drawn = texts_now(&mut rig);
    let lower = |drawn: &[String], part: &str| {
        drawn
            .iter()
            .any(|line| line.to_lowercase().replace('_', " ").contains(part))
    };
    assert!(lower(&drawn, "jump") && lower(&drawn, "run"), "{drawn:?}");
    rig.editor.inspector_search.text = "JUMP".into();
    for _ in 0..60 {
        drawn = texts_now(&mut rig);
        if !lower(&drawn, "run") {
            break;
        }
    }
    assert!(lower(&drawn, "jump") && !lower(&drawn, "run"), "{drawn:?}");
}
