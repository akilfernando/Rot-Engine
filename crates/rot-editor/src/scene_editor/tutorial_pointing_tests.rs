//! The outline and Show Me, followed through every step of the walk tutorial.
use super::pane_tests::Window;
use super::pointing::{marks_of, End, Mark, Marks, Place, OUTLINE};
use super::*;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::Component;

impl Window {
    fn marks(&self) -> Option<Marks> {
        marks_of(&self.ctx)
    }

    fn way(&self) -> (End, Option<Mark>) {
        let marks = self.marks().expect("a step that is open");
        self.editor.tutorial_way(&marks)
    }

    fn outlined(&self) -> Option<Place> {
        self.way().1.map(|mark| mark.place)
    }

    fn show_step(&mut self, id: &str) {
        let index = WALK.steps.iter().position(|step| step.id == id).unwrap();
        self.editor.tutorial.as_mut().unwrap().show(index);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// The step's last control was drawn, or its object can be selected.
    fn at_the_end(&self, step: &Step) -> bool {
        let Some(marks) = self.marks() else {
            return false;
        };
        let last = match step.target.last().unwrap() {
            Control::Panel(pane) => Place::Pane(*pane),
            Control::Label(text) => Place::Label(text.plain()),
            Control::Row(_) => Place::Row,
        };
        marks.drawn.iter().any(|mark| mark.place == last)
    }
}

/// The outline alone leads to the last control of every step.
#[test]
fn every_target_is_drawn() {
    let mut window = Window::new();
    window.start();
    window.select("Cube");
    window.frame(vec![]);
    for step in &WALK.steps {
        match step.id.as_str() {
            // The first step is done once its row is selected.
            "select-cube" => window.editor.select(None),
            "stop" => {
                window.editor.command(Action::Play);
                window.until("Play", |window| window.editor.runtime.in_play_mode());
            }
            "save" => {
                window.click("Stop");
                window.until("Stop", |window| !window.editor.runtime.in_play_mode());
                window.select("Cube");
                window.editor.command(Action::Duplicate);
                window.until("an edit", |window| window.editor.session.is_dirty());
            }
            _ => {}
        }
        window.show_step(&step.id);
        for _ in 0..8 {
            if window.at_the_end(step) {
                break;
            }
            let (end, seen) = window.way();
            let mark = seen.unwrap_or_else(|| panic!("{}: nothing outlined at {end:?}", step.id));
            window.click_at(mark.rect.center());
            window.frame(vec![]);
        }
        assert!(
            window.at_the_end(step),
            "{}: stays at {:?}",
            step.id,
            window.way().0
        );
        if step.id == "add-controller" {
            // The next steps need the component.
            let name = Text::ComponentCharacterController.plain();
            window.frame(vec![egui::Event::Text(name.into())]);
            window.frame(vec![]);
            assert_eq!(window.outlined(), Some(Place::Label(name)));
            window.key(egui::Key::Enter);
            window.until("the component", |window| {
                let cube = window.editor.selection.iter().next().unwrap();
                let mut objects = window.editor.session.scene().objects.iter();
                let cube = objects.find(|object| object.id == *cube).unwrap();
                cube.components.iter().any(|component| {
                    matches!(component.kind, Component::CharacterController { .. })
                })
            });
        }
        // Leave no menu or dialog for the next step.
        window.key(egui::Key::Escape);
        window.key(egui::Key::Escape);
        window.editor.project_settings = None;
        window.frame(vec![]);
    }
}

fn strokes(window: &Window) -> Vec<egui::Rect> {
    let accent = crate::editor_theme::palette(&window.ctx).accent;
    let shapes = window.shapes.iter().filter_map(|shape| match &shape.shape {
        egui::Shape::Rect(rect) => Some(rect),
        _ => None,
    });
    shapes
        .filter(|rect| rect.stroke == egui::Stroke::new(OUTLINE, accent))
        .map(|rect| rect.rect)
        .collect()
}

#[test]
fn the_outline_is_on_one_control_and_goes_with_the_tutorial() {
    let mut window = Window::new();
    assert!(strokes(&window).is_empty());
    window.start();
    let (end, seen) = window.way();
    assert!(matches!(end, End::Object(_)), "{end:?}");
    let row = seen.unwrap().rect;
    let drawn = strokes(&window);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    assert!(drawn[0].contains_rect(row));

    // The click goes to the row under the outline.
    window.click_at(row.center());
    window.frame(vec![]);
    assert_eq!(window.editor.selection.len(), 1);
    assert_eq!(window.outlined(), Some(Place::Label("Assets")));
    assert_eq!(strokes(&window).len(), 1);

    // A closed panel points at nothing, and nothing is kept without one.
    window.editor.hide_pane(Pane::Tutorials);
    window.frame(vec![]);
    assert!(strokes(&window).is_empty());
    window.editor.leave_tutorial();
    window.frame(vec![]);
    assert!(window.marks().is_none());
}

/// A step that is done or lacks its object has nothing to point at.
#[test]
fn only_an_open_step_is_outlined() {
    let mut window = Window::new();
    window.start();
    window.show_step("add-script");
    assert!(window.marks().is_none());
    window.show_step("select-cube");
    assert!(!strokes(&window).is_empty());
    window.show_step("stop");
    window.frame(vec![]);
    assert!(window.marks().is_none());
    assert!(strokes(&window).is_empty());
}

#[test]
fn show_me_opens_a_hidden_panel_and_focuses_the_control() {
    let mut window = Window::new();
    window.start();
    window.select("Cube");
    window.frame(vec![]);
    window.editor.hide_pane(Pane::Inspector);
    window.show_step("add-script");
    assert_eq!(window.way().0, End::Hidden(Pane::Inspector));
    window.click("Show Me");
    window.frame(vec![]);
    window.frame(vec![]);
    assert_eq!(window.focused(), Some(Text::ComponentAdd.plain()));
    window.frame(vec![]);
    assert_eq!(window.focused(), Some(Text::ComponentAdd.plain()));
    window.key(egui::Key::Enter);
    window.frame(vec![]);
    // The choices are open. Their own list may still hide Script.
    assert_eq!(window.way().0, End::Label("Script"));
}

#[test]
fn show_me_reveals_the_object_to_select() {
    let mut window = Window::new();
    window.start();
    window.editor.hide_pane(Pane::Hierarchy);
    window.frame(vec![]);
    window.click("Show Me");
    for _ in 0..3 {
        window.frame(vec![]);
    }
    assert_eq!(window.focused(), Some("Cube"));
    window.key(egui::Key::Enter);
    window.frame(vec![]);
    assert!(
        window.status().starts_with("Step 2 "),
        "{}",
        window.status()
    );
}

#[test]
fn keys_menus_and_undo_work_while_a_tutorial_runs() {
    let mut window = Window::new();
    window.start();
    window.select("Cube");
    window.frame(vec![]);
    let count = window.editor.session.scene().objects.len();
    let command = |window: &mut Window, key| {
        let modifiers = egui::Modifiers {
            ctrl: true,
            ..egui::Modifiers::COMMAND
        };
        window.key_with(modifiers, key);
        window.frame(vec![]);
    };
    command(&mut window, egui::Key::D);
    assert_eq!(window.editor.session.scene().objects.len(), count + 1);
    command(&mut window, egui::Key::Z);
    assert_eq!(window.editor.session.scene().objects.len(), count);

    // A menu opens over the outline, and Escape closes it.
    window.click("Edit");
    let open = |window: &Window| {
        let names = window.names();
        names.iter().any(|name| name.starts_with("Undo "))
    };
    assert!(open(&window), "{:?}", window.names());
    window.key(egui::Key::Escape);
    assert!(!open(&window));
    assert!(window.editor.tutorial.is_some());
}
