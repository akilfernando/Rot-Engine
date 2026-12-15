//! Help → Documentation in the docked workspace at 1280×800.
use super::{
    tests::{button, Rig},
    *,
};
use egui::accesskit::Role;

fn frame(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    rig.time += 1.0 / 60.0;
    let mut output = rig.ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(rig.time),
            events,
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, true);
        },
    );
    output.textures_delta.clear();
    output
}

fn bounds(output: &egui::FullOutput, role: Role, name: &str) -> Option<egui::Rect> {
    output
        .platform_output
        .accesskit_update
        .as_ref()?
        .nodes
        .iter()
        .find_map(|(_, node)| {
            let bounds = node.bounds()?;
            (node.role() == role && node.label().or(node.value()) == Some(name)).then(|| {
                egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                )
            })
        })
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn help_documentation_searches_and_jumps_without_a_browser_or_a_scene_edit() {
    let _ = crate::platform::shell::take_opened();
    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    let mut editor = rig.editor();
    editor.command(Action::CreateCube);
    let revision = editor.session.revision();
    let scene = editor.session.scene().clone();
    frame(&mut rig, &mut editor, vec![]);

    editor.command(Action::Documentation);
    frame(&mut rig, &mut editor, vec![]);
    let output = frame(&mut rig, &mut editor, vec![]);
    assert!(editor.documentation.is_open());
    let search = bounds(&output, Role::TextInput, Text::DocumentationSearch.plain())
        .or_else(|| {
            // The field is named by its hint until the creator types.
            output
                .platform_output
                .accesskit_update
                .as_ref()?
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == Role::TextInput
                        && node.description() == Some(Text::DocumentationSearchTip.plain())
                })
                .and_then(|(_, node)| node.bounds())
                .map(|b| {
                    egui::Rect::from_min_max(
                        egui::pos2(b.x0 as f32, b.y0 as f32),
                        egui::pos2(b.x1 as f32, b.y1 as f32),
                    )
                })
        })
        .expect("the search field");
    assert!(
        bounds(&output, Role::Heading, "Rot Engine creator guide").is_some(),
        "the window opens at the guide's contents page"
    );

    frame(
        &mut rig,
        &mut editor,
        vec![egui::Event::Text("rigid body".into())],
    );
    let output = frame(&mut rig, &mut editor, vec![]);
    let result = bounds(&output, Role::Button, "Component reference › Rigid Body")
        .expect("Rigid Body is a result");
    let snippet_shown = output.shapes.iter().any(|shape| match &shape.shape {
        egui::Shape::Text(text) => text
            .galley
            .text()
            .contains("Moves the object under physics"),
        _ => false,
    });
    assert!(snippet_shown, "the result shows a snippet");
    for result_row in output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            node.label()
                .filter(|label| label.contains(" › "))
                .and(node.bounds())
        })
    {
        assert!(
            result_row.y0 as f32 >= result.top() - 0.5,
            "Rigid Body is the first result"
        );
    }

    let at = result.center();
    frame(&mut rig, &mut editor, vec![egui::Event::PointerMoved(at)]);
    frame(&mut rig, &mut editor, vec![button(at, true)]);
    frame(&mut rig, &mut editor, vec![button(at, false)]);
    frame(&mut rig, &mut editor, vec![]);
    let output = frame(&mut rig, &mut editor, vec![]);
    assert_eq!(
        editor.documentation.location(),
        ("docs/guide/components.md", Some("rigid-body"))
    );
    let heading = bounds(&output, Role::Heading, "Rigid Body").expect("the heading is drawn");
    assert!(
        heading.top() > search.bottom() && heading.top() < search.bottom() + 48.0,
        "the heading is at the top of the page: {heading:?}, search {search:?}"
    );
    assert!(
        bounds(&output, Role::Heading, "Reflection Probe").is_none(),
        "the heading before it is scrolled out of view"
    );

    // Escape clears the search first, then closes the window.
    frame(
        &mut rig,
        &mut editor,
        vec![egui::Event::PointerMoved(search.center())],
    );
    frame(&mut rig, &mut editor, vec![button(search.center(), true)]);
    frame(&mut rig, &mut editor, vec![button(search.center(), false)]);
    frame(&mut rig, &mut editor, vec![key(egui::Key::Escape)]);
    frame(&mut rig, &mut editor, vec![]);
    assert!(editor.documentation.is_open());
    frame(&mut rig, &mut editor, vec![key(egui::Key::Escape)]);
    frame(&mut rig, &mut editor, vec![]);
    assert!(!editor.documentation.is_open(), "Escape closes the window");

    assert!(
        crate::platform::shell::take_opened().is_empty(),
        "no browser opened"
    );
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(editor.session.scene(), &scene);
}

#[test]
fn escape_after_enter_clears_the_search_then_closes() {
    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    let mut editor = rig.editor();
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    frame(&mut rig, &mut editor, vec![]);
    editor.command(Action::Documentation);
    frame(&mut rig, &mut editor, vec![]);
    frame(&mut rig, &mut editor, vec![]);
    frame(
        &mut rig,
        &mut editor,
        vec![egui::Event::Text("rigid body".into())],
    );
    frame(&mut rig, &mut editor, vec![key(egui::Key::Enter)]);
    frame(&mut rig, &mut editor, vec![]);
    assert_eq!(
        editor.documentation.location(),
        ("docs/guide/components.md", Some("rigid-body"))
    );
    frame(&mut rig, &mut editor, vec![key(egui::Key::Escape)]);
    frame(&mut rig, &mut editor, vec![]);
    assert!(editor.documentation.is_open(), "the first Escape clears");
    frame(&mut rig, &mut editor, vec![key(egui::Key::Escape)]);
    frame(&mut rig, &mut editor, vec![]);
    assert!(!editor.documentation.is_open(), "the second Escape closes");
}
