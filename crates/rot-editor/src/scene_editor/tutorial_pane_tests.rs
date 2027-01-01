//! The Tutorials panel in the editor's window, as egui draws it.
use super::progress::State;
use super::*;
use crate::scene_editor::{
    component_workspace::ComponentWorkspace, project_picker::create_basic_project, OpenedScene,
};
use crate::workspace::{Action, Workspace};
use eframe::egui::{
    self,
    accesskit::{Live, Node, NodeId, Role, Toggled},
};
use rot_scene::component_scene::ComponentSession;
use std::time::{Duration, Instant};

pub(super) struct Window {
    pub(super) folder: tempfile::TempDir,
    /// The scene that the editor asks to open.
    pub(super) opened: Option<OpenedScene>,
    pub(super) editor: ComponentWorkspace,
    pub(super) ctx: egui::Context,
    pub(super) shapes: Vec<egui::epaint::ClippedShape>,
    pub(super) nodes: Vec<(NodeId, Node)>,
    pub(super) focus: NodeId,
    repaint: Duration,
    time: f64,
    pub(super) size: egui::Vec2,
}

impl Window {
    /// A new Basic 3D project, its assets loaded and nothing selected.
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        create_basic_project(folder.path(), "Walk");
        let path = folder.path().join("Walk/scene.json");
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut window = Self {
            folder,
            opened: None,
            editor,
            ctx,
            shapes: Vec::new(),
            nodes: Vec::new(),
            focus: NodeId(0),
            repaint: Duration::ZERO,
            time: 0.0,
            size: egui::vec2(1600.0, 1000.0),
        };
        window.until("the assets", |window| window.editor.assets.is_some());
        window.editor.select(None);
        window.frame(vec![]);
        window
    }

    pub(super) fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let editor = &mut self.editor;
        let opened = &mut self.opened;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(scene) = editor.show_workspace(ui, true) {
                    *opened = Some(scene);
                }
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
        let pos = center(node.unwrap_or_else(|| panic!("no {name} in {:?}", self.names())));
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

pub(super) fn center(node: &Node) -> egui::Pos2 {
    let bounds = node.bounds().unwrap();
    egui::pos2(
        (bounds.x0 + bounds.x1) as f32 / 2.0,
        (bounds.y0 + bounds.y1) as f32 / 2.0,
    )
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
    let text = WALK.steps[0].text.replace("{object:cube}", "Cube");
    assert!(status.ends_with(&text), "{status}");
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

/// Fill in the New Project form, which has focus on the name.
fn fill(window: &mut Window, name: &str) {
    let folder = window.folder.path().display().to_string();
    window.frame(vec![egui::Event::Text(name.into())]);
    // The location, with its text replaced.
    window.key(egui::Key::Tab);
    let all = egui::Modifiers {
        ctrl: true,
        ..egui::Modifiers::COMMAND
    };
    window.key_with(all, egui::Key::A);
    window.frame(vec![egui::Event::Text(folder)]);
}

/// Create the project, in the editor that opens it.
fn create(window: &mut Window) -> ComponentWorkspace {
    window.click("Create Project");
    let Some(OpenedScene::Components(path, session)) = window.opened.take() else {
        panic!("no project in {:?}", window.names());
    };
    let mut next = ComponentWorkspace::new(path, *session);
    next.adopt_workspace(window.editor.take_workspace());
    next
}

fn start_box(window: &Window) -> &Node {
    let mut nodes = window.nodes.iter().map(|(_, node)| node);
    let label = Text::TutorialInNewProject.plain();
    nodes
        .find(|node| node.role() == Role::CheckBox && node.label() == Some(label))
        .unwrap_or_else(|| panic!("no {label} in {:?}", window.names()))
}

/// Without the template's Cube the first step says so and leads to a project
/// that has it, where the tutorial begins.
#[test]
fn a_step_whose_object_is_not_here_leads_to_a_new_project() {
    let mut window = Window::new();
    window.select("Cube");
    window.editor.command(Action::Delete);
    window.editor.command(Action::Save);
    window.start();
    let status = window.status().to_owned();
    assert!(status.contains("No object here is named Cube."), "{status}");
    assert!(window.button("Show Me").unwrap().is_disabled());
    window.click("New Project…");
    window.frame(vec![]);
    assert_eq!(start_box(&window).toggled(), Some(Toggled::True));
    fill(&mut window, "Lesson");
    let mut next = create(&mut window);
    assert!(next.path.starts_with(window.folder.path().join("Lesson")));
    assert_eq!(next.tutorial.as_ref().unwrap().index(), 0);
    assert!(next.pane_visible(Pane::Tutorials));
    // Once only: the project opens like any other from then on.
    assert!(next.workspace.tutorial_scene.is_none());
}

#[test]
fn a_new_project_starts_the_tutorial_only_when_asked() {
    for template in ["Basic 3D", "Empty"] {
        for asked in [false, true] {
            let mut window = Window::new();
            window.editor.command(Action::OpenProject);
            window.frame(vec![]);
            window.click("New Project…");
            window.frame(vec![]);
            assert_eq!(start_box(&window).toggled(), Some(Toggled::False));
            fill(&mut window, "Game");
            if asked {
                let at = center(start_box(&window));
                window.click_at(at);
                assert_eq!(start_box(&window).toggled(), Some(Toggled::True));
            }
            let mut nodes = window.nodes.iter().map(|(_, node)| node);
            let tile = nodes.find(|node| node.label() == Some(template)).unwrap();
            let at = center(tile);
            window.click_at(at);
            let basic = template == "Basic 3D";
            assert_eq!(start_box(&window).is_disabled(), !basic);
            let mut next = create(&mut window);
            assert_eq!(next.tutorial.is_some(), basic && asked, "{template}");
            assert_eq!(next.pane_visible(Pane::Tutorials), basic && asked);
        }
    }
}

/// The choice belongs to the project that was created, until that opens.
#[test]
fn a_cancelled_switch_starts_no_tutorial_later() {
    for answer in ["Cancel", "Discard and Open", "Save and Open"] {
        let mut window = Window::new();
        window.select("Cube");
        window.editor.command(Action::Duplicate);
        window.until("an edit", |window| window.editor.session.is_dirty());
        window.editor.command(Action::OpenProject);
        window.frame(vec![]);
        window.click("New Project…");
        window.frame(vec![]);
        fill(&mut window, "Lesson");
        let at = center(start_box(&window));
        window.click_at(at);
        window.click("Create Project");
        window.frame(vec![]);
        assert!(window.opened.is_none());
        assert!(window.editor.workspace.tutorial_scene.is_none());
        window.click(answer);
        let (path, session) = match window.opened.take() {
            Some(OpenedScene::Components(path, session)) => (path, *session),
            None if answer == "Cancel" => {
                // The project is there, and is opened as any other.
                let path = window.folder.path().join("Lesson/scene.json");
                let session = ComponentSession::open(&path).unwrap();
                (path, session)
            }
            _ => panic!("no project in {:?}", window.names()),
        };
        let mut next = ComponentWorkspace::new(path, session);
        next.adopt_workspace(window.editor.take_workspace());
        let accepted = answer != "Cancel";
        assert_eq!(next.tutorial.is_some(), accepted, "{answer}");
        assert_eq!(next.pane_visible(Pane::Tutorials), accepted, "{answer}");
        assert!(next.workspace.tutorial_scene.is_none());
    }
}

#[test]
fn the_end_leads_on_to_the_guide_and_the_sample() {
    let mut window = Window::new();
    window.start();
    let end = WALK.steps.len();
    window.editor.tutorial.as_mut().unwrap().show(end);
    window.frame(vec![]);
    window.click("Build a Short Course");
    let (path, heading) = window.editor.documentation.location();
    assert_eq!(path, "docs/guide/walk-controller.md");
    assert_eq!(heading, Some("lay-out-a-short-route"));

    // Without a click, which would open a browser.
    assert!(window.button("Button Counter").is_some());
    window.editor.open_guide(&WALK.next[1].guide);
    let address = window.editor.url_request.take().unwrap();
    assert!(
        address.ends_with("/examples/content/button-counter/README.md"),
        "{address}"
    );
}

/// The Windows checks click Agent in a window of this size.
#[test]
fn the_window_menu_keeps_agent_in_a_short_window() {
    let mut window = Window::new();
    window.size = egui::vec2(1024.0, 560.0);
    for _ in 0..4 {
        window.frame(vec![]);
    }
    window.click("Window");
    let mut nodes = window.nodes.iter().map(|(_, node)| node);
    let agent = Action::ToggleAgent.label();
    let item = nodes
        .find(|node| node.role() == Role::CheckBox && node.label() == Some(agent))
        .unwrap();
    assert!(center(item).y < window.size.y, "{:?}", item.bounds());
}

/// What is done while the panel is hidden waits for Next when it is back.
#[test]
fn a_step_done_while_the_panel_is_hidden_waits_for_next() {
    fn window_menu(window: &mut Window) {
        window.click("Window");
        let item = window.nodes.iter().find(|(_, node)| {
            node.role() == Role::CheckBox && node.label() == Some(Action::Tutorials.label())
        });
        let at = center(&item.expect("Tutorials in the Window menu").1);
        window.click_at(at);
        window.frame(vec![]);
    }
    fn tab_close(window: &mut Window) {
        let tab = window.button("Tutorials").unwrap().bounds().unwrap();
        let mut nodes = window.nodes.iter().map(|(_, node)| node);
        let close = nodes.find(|node| {
            node.label() == Some("Close") && {
                let at = center(node);
                (tab.x0..tab.x1).contains(&f64::from(at.x))
                    && (tab.y0..tab.y1).contains(&f64::from(at.y))
            }
        });
        let at = center(close.expect("the tab's Close"));
        window.click_at(at);
        window.frame(vec![]);
    }
    for hide in [window_menu, tab_close] {
        let mut window = Window::new();
        window.start();
        window.editor.select(None);
        window.frame(vec![]);
        let here = |window: &Window| {
            let progress = window.editor.tutorial.as_ref().unwrap();
            (progress.index(), progress.state())
        };
        assert_eq!(here(&window), (0, State::Open));
        hide(&mut window);
        assert!(!window.editor.pane_drawn(Pane::Tutorials));
        window.select("Cube");
        window.frame(vec![]);
        window_menu(&mut window);
        assert!(window.editor.pane_drawn(Pane::Tutorials));
        assert_eq!(here(&window), (0, State::Done));
        assert!(!window.button("Next").unwrap().is_disabled());
        window.click("Next");
        assert_eq!(here(&window), (1, State::Open));
    }
}

/// Cube alone is not enough: a later step needs the Ground.
#[test]
fn a_scene_without_the_ground_is_told_at_the_first_step() {
    let mut window = Window::new();
    window.select("Ground");
    window.editor.command(Action::Delete);
    window.select("Cube");
    window.start();
    let status = window.status().to_owned();
    assert!(start_of(&status, 0), "{status}");
    let absent = Text::TutorialAbsent.plain().replace("{name}", "Ground");
    assert!(status.ends_with(&absent), "{status}");
    assert!(window.button("Next").is_none());
    assert!(!window
        .button(Text::LabelNewProject.plain())
        .unwrap()
        .is_disabled());

    // With a Ground the step is as it would be at the start.
    window.editor.command(Action::Undo);
    window.select("Cube");
    window.frame(vec![]);
    assert!(window.button("Next").is_some(), "{}", window.status());
}
