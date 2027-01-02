//! The outline and Show Me, followed through every step of the walk tutorial.
use super::pane_tests::{center, Window};
use super::pointing::{marks_of, End, Mark, Marks, Place, OUTLINE};
use super::*;
use crate::input_ui::{Next, Side};
use crate::scene_editor::project_settings::ProjectPage;
use crate::workspace::Action;
use eframe::egui::{
    self,
    accesskit::{Node, Role},
};
use rot_scene::component_scene::Component;

impl Window {
    fn marks(&self) -> Option<Marks> {
        marks_of(&self.ctx)
    }

    pub(super) fn way(&self) -> (End, Option<Mark>) {
        let marks = self.marks().expect("a step that is open");
        self.editor.tutorial_way(&marks)
    }

    fn outlined(&self) -> Option<Place> {
        self.way().1.map(|mark| mark.place)
    }

    /// Have the walk script, as its step finds it.
    fn give_script(&mut self) {
        let starter = include_str!("../../assets/walk_controller.lua");
        let root = self.editor.startup_project.as_ref().unwrap().root();
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        std::fs::write(root.join("Assets/Walk.lua"), starter).unwrap();
        // The editor's own scan brings it. A script put into the open catalog
        // here would go again with a scan that began before the file was there.
        self.until("the script", |window| {
            let assets = window.editor.assets.as_ref().unwrap();
            let mut scripts = assets.infos();
            scripts.any(|info| info.source == "Assets/Walk.lua")
        });
        self.show_step("create-script");
    }

    fn show_step(&mut self, id: &str) {
        let index = WALK.steps.iter().position(|step| step.id == id).unwrap();
        self.editor.tutorial.as_mut().unwrap().show(index);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Do what the outline of the open form asks for, up to Apply Action.
    /// Returns the way it took.
    fn follow_form(&mut self) -> Vec<Next> {
        let step = self.marks().unwrap().step;
        let [Condition::InputAxisExists {
            id,
            negative,
            positive,
        }] = &step.done[..]
        else {
            panic!("{} has no form", step.id);
        };
        let mut way = Vec::new();
        loop {
            let (end, seen) = self.way();
            let mark = seen.unwrap_or_else(|| panic!("{id}: no outline at {end:?}"));
            let Place::Form(next) = mark.place else {
                panic!("{id}: {:?} is outlined", mark.place);
            };
            way.push(next);
            if next == Next::Apply {
                return way;
            }
            assert!(way.len() < 10, "{id}: {way:?}");
            self.click_at(mark.rect.center());
            match next {
                Next::Id => {
                    let all = egui::Modifiers {
                        ctrl: true,
                        ..egui::Modifiers::COMMAND
                    };
                    self.key_with(all, egui::Key::A);
                    self.frame(vec![egui::Event::Text(id.clone())]);
                }
                Next::Capture(side, _) => {
                    // Nothing is outlined while a key is waited for.
                    assert_eq!(outline(self), None);
                    let key = match side {
                        Side::Negative => negative,
                        _ => positive,
                    };
                    self.key(egui::Key::from_name(&key.id().to_uppercase()).unwrap());
                }
                _ => {}
            }
            self.frame(vec![]);
            self.frame(vec![]);
        }
    }

    /// The step's last control is in sight, and the last frame has the
    /// outline around it.
    fn at_the_end(&self) -> bool {
        let Some(marks) = self.marks() else {
            return false;
        };
        let last = match marks.target.last().unwrap() {
            Control::Panel(pane) => Place::Pane(*pane),
            Control::Label(text) => Place::Label(text.plain()),
            Control::Row(_) => Place::Row,
            Control::Asset(_) => Place::Asset,
            Control::EditAction(_) => Place::EditAction,
            Control::ActionForm => Place::Form(Next::Apply),
            Control::OpenField => marks.field.clone().expect("a number to set"),
        };
        let mut drawn = marks.drawn.iter();
        drawn.any(|mark| {
            let around = mark.rect.expand(2.0);
            mark.place == last
                && mark.rect.is_positive()
                && strokes(self)
                    .iter()
                    .any(|at| at.contains_rect(mark.rect) && around.contains_rect(*at))
        })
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
            "add-script" => window.give_script(),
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
        let mut followed = None;
        for _ in 0..8 {
            if window.at_the_end() {
                break;
            }
            let (end, seen) = window.way();
            let mark = seen.unwrap_or_else(|| panic!("{}: nothing outlined at {end:?}", step.id));
            if matches!(mark.place, Place::Form(_)) {
                followed = Some(window.follow_form());
                continue;
            }
            window.click_at(mark.rect.center());
            window.frame(vec![]);
            // A list scrolls to the choice after its first frame.
            window.frame(vec![]);
        }
        assert!(
            window.at_the_end(),
            "{}: stays at {:?}",
            step.id,
            window.way().0
        );
        if step.action().is_some() {
            // Apply Action was not pointed at before the keys were there. A new
            // row comes with the first free key, which is A.
            let mut expected = vec![Next::Id, Next::Add(Side::Negative)];
            if step.id == "forward-keys" {
                expected.push(Next::Capture(Side::Negative, 0));
            }
            expected.extend([
                Next::Add(Side::Positive),
                Next::Capture(Side::Positive, 0),
                Next::Apply,
            ]);
            assert_eq!(followed, Some(expected), "{}", step.id);
        }
        if step.id == "save" {
            // The button alone is not enough: this frame without its outline.
            let save = Place::Label(Text::LabelSave.plain());
            assert_eq!(window.outlined(), Some(save.clone()));
            window
                .shapes
                .retain(|shape| !is_outline(&window.ctx, shape));
            let marks = window.marks().unwrap();
            assert!(marks.drawn.iter().any(|mark| mark.place == save));
            assert!(!window.at_the_end());
        }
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

fn is_outline(ctx: &egui::Context, shape: &egui::epaint::ClippedShape) -> bool {
    let accent = crate::editor_theme::palette(ctx).accent;
    let stroke = egui::Stroke::new(OUTLINE, accent);
    matches!(&shape.shape, egui::Shape::Rect(rect) if rect.stroke == stroke)
}

pub(super) fn strokes(window: &Window) -> Vec<egui::Rect> {
    let shapes = window.shapes.iter();
    shapes
        .filter(|shape| is_outline(&window.ctx, shape))
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) => Some(rect.rect),
            _ => None,
        })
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
    window.give_script();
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
    // The choices are open, and their list shows Script.
    assert_eq!(window.way().0, End::Control(Place::Label("Script")));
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

/// The one outline, if it is there.
fn outline(window: &Window) -> Option<egui::Rect> {
    let drawn = strokes(window);
    assert!(drawn.len() < 2, "{drawn:?}");
    drawn.first().copied()
}

fn node(window: &Window, is: impl Fn(&Node) -> bool) -> egui::Pos2 {
    let mut nodes = window.nodes.iter().map(|(_, node)| node);
    center(nodes.find(|node| is(node)).expect("the control"))
}

pub(super) fn assert_on(window: &Window, name: &str) {
    let at = node(window, |node| {
        node.label().map(str::trim_end) == Some(name) && node.role() != Role::Label
    });
    let drawn = outline(window).unwrap_or_else(|| panic!("no outline for {name}"));
    assert!(drawn.contains(at), "{name} at {at:?}, outline {drawn:?}");
    assert!(drawn.size().y < 60.0, "{name}: {drawn:?} is a whole panel");
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, window.size);
    assert!(screen.contains_rect(drawn), "{name}: {drawn:?}");
}

/// In the list of components the choice a step means is scrolled into view.
#[test]
fn the_list_of_components_opens_at_the_choice() {
    for (step, object, choice) in [
        ("add-script", "Cube", "Script"),
        ("add-controller", "Cube", "Character Controller"),
        ("solid-ground", "Ground", "Collider"),
    ] {
        let mut window = Window::new();
        window.size = egui::vec2(1280.0, 720.0);
        window.start();
        window.select("Cube");
        window.frame(vec![]);
        window.select(object);
        if step == "add-script" {
            window.give_script();
        }
        window.show_step(step);
        assert_on(&window, "Add Component");
        window.click("Add Component");
        for _ in 0..3 {
            window.frame(vec![]);
        }
        assert_on(&window, choice);
    }
}

/// The form covers the page's other controls, and Apply Action is below the
/// part in view.
#[test]
fn a_form_is_outlined_where_it_goes_on() {
    let mut window = Window::new();
    window.size = egui::vec2(1280.0, 720.0);
    window.start();
    window.show_step("sideways-keys");
    window.editor.project_settings = Some(ProjectPage::InputActions);
    // The window takes its place in its first frames.
    let last = std::cell::Cell::new(None);
    window.until("Add Axis in its place", |window| {
        let place = window.button("Add Axis").map(center);
        place.is_some() && last.replace(place) == place
    });
    assert_on(&window, "Add Axis");
    window.click("Add Axis");
    window.frame(vec![]);
    let id = node(&window, |node| {
        node.role() == Role::TextInput && node.value() == Some("action-1")
    });
    assert!(outline(&window).unwrap().contains(id));
}

#[test]
fn nothing_is_outlined_behind_a_dialog() {
    let mut window = Window::new();
    window.start();
    window.show_step("create-script");
    assert_on(&window, "Assets");
    let project = window.editor.startup_project.as_ref().unwrap();
    let folder = window.editor.asset_browser.import_folder();
    let template = crate::scene_editor::project_assets::ScriptTemplate::WalkController;
    let browser = &mut window.editor.asset_browser;
    browser.queue_new_script(project, folder, template);
    for _ in 0..3 {
        window.frame(vec![]);
    }
    assert!(window.editor.asset_browser.file_dialog_open());
    assert_eq!(outline(&window), None);

    // Nor behind Project Settings, which the last step left open.
    let mut window = Window::new();
    window.start();
    window.show_step("save");
    window.editor.project_settings = Some(ProjectPage::InputActions);
    window.select("Cube");
    window.editor.command(Action::Duplicate);
    window.frame(vec![]);
    window.frame(vec![]);
    assert!(window.marks().is_some(), "the step is open");
    assert_eq!(outline(&window), None);
}

#[test]
fn the_first_field_that_is_not_right_is_outlined() {
    let mut window = Window::new();
    window.start();
    window.select("Cube");
    window.frame(vec![]);
    window.show_step("shape-cube");
    for (name, change) in [
        ("Position Y", [0.55, 1.0, 1.0]),
        ("Scale X", [0.55, 0.4, 1.0]),
        ("Scale Z", [0.55, 0.4, 0.5]),
        ("Scale Z", [0.5, 0.4, 0.5]),
        ("Position Y", [0.5, 0.4, 0.5]),
    ] {
        assert_on(&window, name);
        let cube = window.editor.draft.as_mut().unwrap();
        cube.transform.translation[1] = change[0];
        cube.transform.scale = [change[1], 1.0, change[2]];
        assert!(window.editor.apply());
        window.frame(vec![]);
        window.frame(vec![]);
    }
}

/// The Inspector stays on the cube, so a component would go there.
#[test]
fn a_locked_inspector_is_unlocked_first() {
    let mut window = Window::new();
    window.start();
    window.select("Cube");
    window.frame(vec![]);
    assert!(window.editor.set_inspector_lock(true));
    window.show_step("solid-ground");
    window.select("Ground");
    window.frame(vec![]);
    assert_on(&window, Text::InspectorUnlock.plain());
    window.click("Show Me");
    for _ in 0..3 {
        window.frame(vec![]);
    }
    assert!(!window.editor.inspector_locked());
    assert_eq!(window.focused(), Some(Text::ComponentAdd.plain()));

    // A lock on the object the step uses is no hindrance.
    assert!(window.editor.set_inspector_lock(true));
    window.select("Cube");
    window.frame(vec![]);
    assert_on(&window, "Add Component");
}
