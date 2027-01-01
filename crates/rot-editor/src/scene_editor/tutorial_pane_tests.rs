//! The Tutorials panel in the editor's window, as egui draws it.
use super::*;
use crate::scene_editor::{
    component_workspace::ComponentWorkspace, project_picker::templates::Template,
};
use crate::workspace::{Action, Workspace};
use eframe::egui::{
    self,
    accesskit::{Live, Node, NodeId, Role},
};
use rot_scene::component_scene::ComponentSession;
use std::time::{Duration, Instant};

pub(super) struct Window {
    _folder: tempfile::TempDir,
    pub(super) editor: ComponentWorkspace,
    pub(super) ctx: egui::Context,
    pub(super) shapes: Vec<egui::epaint::ClippedShape>,
    nodes: Vec<(NodeId, Node)>,
    focus: NodeId,
    repaint: Duration,
    time: f64,
}

impl Window {
    /// A new Basic 3D project, its assets loaded and nothing selected.
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("main.scene.json");
        Template::Basic3d.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut window = Self {
            _folder: folder,
            editor,
            ctx,
            shapes: Vec::new(),
            nodes: Vec::new(),
            focus: NodeId(0),
            repaint: Duration::ZERO,
            time: 0.0,
        };
        window.until("the assets", |window| window.editor.assets.is_some());
        window.editor.select(None);
        window.frame(vec![]);
        window
    }

    pub(super) fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
        self.shapes = std::mem::take(&mut output.shapes);
        self.repaint = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
            self.focus = update.focus;
        }
    }

    pub(super) fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            self.frame(vec![]);
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < limit,
                "waiting for {what}: {:?}",
                self.names()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(super) fn names(&self) -> Vec<&str> {
        let nodes = self.nodes.iter();
        nodes
            .filter_map(|(_, node)| node.label().or(node.value()))
            .collect()
    }

    pub(super) fn button(&self, name: &str) -> Option<&Node> {
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        nodes.find(|node| {
            node.role() == Role::Button && node.label().map(str::trim_end) == Some(name)
        })
    }

    pub(super) fn focused(&self) -> Option<&str> {
        let (_, node) = self.nodes.iter().find(|(id, _)| *id == self.focus)?;
        node.label()
    }

    pub(super) fn key(&mut self, key: egui::Key) {
        self.key_with(egui::Modifiers::NONE, key);
    }

    pub(super) fn key_with(&mut self, modifiers: egui::Modifiers, key: egui::Key) {
        for pressed in [true, false] {
            self.frame(vec![egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.frame(vec![]);
    }

    pub(super) fn click(&mut self, name: &str) {
        let node = self.button(name);
        let bounds = node
            .unwrap_or_else(|| panic!("no {name} in {:?}", self.names()))
            .bounds()
            .unwrap();
        let pos = egui::pos2(
            (bounds.x0 + bounds.x1) as f32 / 2.0,
            (bounds.y0 + bounds.y1) as f32 / 2.0,
        );
        self.click_at(pos);
    }

    pub(super) fn click_at(&mut self, pos: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    /// What a screen reader is told of the step.
    pub(super) fn status(&self) -> &str {
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        nodes
            .find(|node| node.role() == Role::Status && node.live() == Some(Live::Polite))
            .and_then(|node| node.label())
            .unwrap_or_else(|| panic!("no status in {:?}", self.names()))
    }

    pub(super) fn select(&mut self, name: &str) {
        let mut objects = self.editor.session.scene().objects.iter();
        let id = objects
            .find(|object| object.name == name)
            .unwrap()
            .id
            .clone();
        self.editor.select(Some(id));
        self.frame(vec![]);
    }

    pub(super) fn start(&mut self) {
        self.editor.command(Action::Tutorials);
        self.frame(vec![]);
        self.frame(vec![]);
        self.click(Text::TutorialStart.plain());
    }
}

fn start_of(status: &str, step: usize) -> bool {
    let (number, title) = (step + 1, &WALK.steps[step].title);
    status.starts_with(&format!("Step {number} of {}. {title}. ", WALK.steps.len()))
}

#[test]
fn the_panel_names_the_step_its_number_and_its_buttons() {
    let mut window = Window::new();
    window.start();
    let status = window.status().to_owned();
    assert!(start_of(&status, 0), "{status}");
    assert!(status.ends_with(&WALK.steps[0].text), "{status}");
    assert!(window.button("Back").unwrap().is_disabled());
    for name in ["Skip", "Open Guide", "Leave"] {
        assert!(!window.button(name).unwrap().is_disabled(), "{name}");
    }
    assert!(window.button("Next").is_none());

    window.select("Cube");
    window.frame(vec![]);
    assert!(start_of(window.status(), 1), "{}", window.status());
    window.click("Back");
    let status = window.status().to_owned();
    assert!(start_of(&status, 0), "{status}");
    assert!(status.ends_with(Text::TutorialDone.plain()), "{status}");
    assert!(window.button("Skip").is_none());
    window.click("Next");
    assert!(start_of(window.status(), 1), "{}", window.status());

    window.click("Open Guide");
    let (path, heading) = window.editor.documentation.location();
    let guide = format!("{path}#{}", heading.unwrap());
    assert_eq!(Some(guide), WALK.steps[1].guide);
}

#[test]
fn leaving_offers_to_resume_or_start_again() {
    let mut window = Window::new();
    window.start();
    window.click("Skip");
    window.click("Leave");
    assert!(window.editor.tutorial.is_none());
    let number = format!("Step 2 of {}", WALK.steps.len());
    assert!(window.names().contains(&number.as_str()));
    window.click("Resume");
    assert!(start_of(window.status(), 1), "{}", window.status());
    window.click("Leave");
    window.click("Start Again");
    assert!(start_of(window.status(), 0), "{}", window.status());
    for _ in &WALK.steps {
        let name = if window.button("Skip").is_some() {
            "Skip"
        } else {
            "Next"
        };
        window.click(name);
    }
    assert_eq!(window.status(), "Finished.");
    window.click("Leave");
    assert!(window.button("Resume").is_none());
    assert!(window.button("Start Again").is_some());
}

/// The step changes while a menu is open and while a button has focus.
#[test]
fn a_new_step_takes_no_focus_and_closes_no_menu() {
    let mut window = Window::new();
    window.start();
    window.click("Help");
    let about = Action::About.label();
    assert!(window.button(about).is_some(), "{:?}", window.names());
    window.select("Cube");
    window.frame(vec![]);
    assert!(start_of(window.status(), 1), "{}", window.status());
    assert!(window.button(about).is_some(), "the menu closed");
    window.key(egui::Key::Escape);
    assert!(window.button(about).is_none());

    // Typing in the Hierarchy's search field goes on.
    window.click("Back");
    window.editor.select(None);
    window.editor.command(Action::FindObjects);
    window.frame(vec![]);
    window.frame(vec![]);
    let field = window.focus;
    let (_, node) = window.nodes.iter().find(|(id, _)| *id == field).unwrap();
    assert_eq!(node.role(), Role::TextInput);
    assert!(start_of(window.status(), 0), "{}", window.status());
    window.select("Cube");
    window.frame(vec![]);
    assert!(start_of(window.status(), 1), "{}", window.status());
    assert_eq!(window.focus, field);
}

#[test]
fn the_panels_buttons_work_with_keys_alone() {
    let mut window = Window::new();
    window.editor.command(Action::Tutorials);
    window.frame(vec![]);
    window.frame(vec![]);
    assert_eq!(window.focused(), Some("Start"));
    window.key(egui::Key::Enter);
    let reach = |window: &mut Window, name: &str| {
        for _ in 0..200 {
            if window.focused() == Some(name) {
                return;
            }
            window.key(egui::Key::Tab);
        }
        panic!("Tab does not reach {name}");
    };
    window.select("Cube");
    reach(&mut window, "Skip");
    window.key(egui::Key::Enter);
    assert!(start_of(window.status(), 2), "{}", window.status());
    // Focus stays, so Enter goes on.
    assert_eq!(window.focused(), Some("Skip"));
    window.key(egui::Key::Enter);
    assert!(start_of(window.status(), 3), "{}", window.status());
    reach(&mut window, "Back");
    window.key(egui::Key::Enter);
    assert!(start_of(window.status(), 2), "{}", window.status());
    reach(&mut window, "Leave");
    window.key(egui::Key::Enter);
    assert!(window.editor.tutorial.is_none());
}

/// Without the Cube a later step says so, and Back leads to selecting it.
#[test]
fn a_step_without_its_object_leads_back_to_the_one_that_finds_it() {
    let mut window = Window::new();
    window.start();
    window.click("Skip");
    window.click("Skip");
    let status = window.status().to_owned();
    assert!(start_of(&status, 2), "{status}");
    assert!(status.ends_with(Text::TutorialMissing.plain()), "{status}");
    window.click("Back");
    assert!(start_of(window.status(), 0), "{}", window.status());
}

#[test]
fn an_idle_tutorial_asks_for_no_frames() {
    let mut window = Window::new();
    window.start();
    window.until("a quiet editor", |window| window.repaint == Duration::MAX);
    window.frame(vec![]);
    assert_eq!(window.repaint, Duration::MAX);
}

/// The panel is beside the panels its steps use, not behind one of them.
#[test]
fn the_panel_hides_none_of_the_others() {
    let mut window = Window::new();
    window.start();
    for action in [Action::FindContent, Action::FindObjects] {
        window.editor.command(action);
        window.frame(vec![]);
        window.frame(vec![]);
        assert!(start_of(window.status(), 0), "{}", window.status());
    }
    for pane in [
        Pane::Hierarchy,
        Pane::Inspector,
        Pane::Assets,
        Pane::Tutorials,
    ] {
        assert!(window.editor.pane_visible(pane), "{pane:?}");
    }
}
