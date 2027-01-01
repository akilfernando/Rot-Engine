//! A tutorial belongs to the scene it was started in, and its first step to
//! the object it found there.
use super::pane_tests::Window;
use super::pointing_tests::{assert_on, strokes};
use super::progress::State;
use super::*;
use crate::{
    scene_editor::{
        component_inspector::AddComponent, component_workspace::ComponentWorkspace, OpenedScene,
    },
    workspace::{Action, Workspace},
};
use eframe::egui::Key;
use rot_scene::component_scene::ComponentSession;
use std::path::PathBuf;

const SECOND: &str = "second.scene.json";

fn here(window: &Window) -> (Option<&str>, State) {
    let progress = window.editor.tutorial.as_ref().unwrap();
    (
        progress.step().map(|step| step.id.as_str()),
        progress.state(),
    )
}

fn origin(window: &Window) -> Option<&str> {
    window.editor.tutorial.as_ref().unwrap().scene()
}

impl Window {
    fn sibling(&self, file: &str) -> PathBuf {
        self.editor.path.with_file_name(file)
    }

    /// The editor of a scene that takes this one's place.
    fn go_on_in(&mut self, path: PathBuf, session: ComponentSession) {
        let mut next = ComponentWorkspace::open_in_project(path, session, Some(&mut self.editor));
        next.adopt_workspace(self.editor.take_workspace());
        self.editor = next;
        self.settle();
    }

    fn settle(&mut self) {
        self.until("the assets", |window| window.editor.assets.is_some());
        self.editor.select(None);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn open_sibling(&mut self, file: &str) {
        let path = self.sibling(file);
        let session = ComponentSession::open(&path).unwrap();
        self.go_on_in(path, session);
    }

    /// As the host does with the scene the picker hands over.
    fn take_opened(&mut self) {
        self.until("the opened scene", |window| window.opened.is_some());
        let Some(OpenedScene::Picked(pin, document)) = self.opened.take() else {
            panic!("the scene comes from the picker");
        };
        pin.verify().unwrap();
        let OpenedScene::Components(path, session) = *document else {
            panic!("a component scene");
        };
        self.go_on_in(path, *session);
    }

    /// Quit and open `file` of the project in a new editor.
    fn reopen(&mut self, file: &str) {
        let path = self.sibling(file);
        let session = ComponentSession::open(&path).unwrap();
        let mut next = ComponentWorkspace::new(path, session);
        let preferences = self.folder.path().join("editor.json");
        next.adopt_workspace(Workspace::at_for_test(preferences));
        self.editor = next;
        self.editor.command(Action::Tutorials);
        self.settle();
    }

    fn cube(&self) -> String {
        let mut objects = self.editor.session.scene().objects.iter();
        let cube = objects.find(|object| object.name == "Cube").unwrap();
        cube.id.clone()
    }

    /// Select the Cube and give it what the step "add-controller" asks for.
    fn add_controller(&mut self) {
        self.select("Cube");
        self.editor.add_component(AddComponent::CharacterController);
        self.frame(vec![]);
        self.frame(vec![]);
    }
}

/// At "add-controller" in the first of two Basic 3D scenes.
fn two_scenes() -> Window {
    let mut window = Window::new();
    let second = window.sibling(SECOND);
    std::fs::copy(&window.editor.path, &second).unwrap();
    window.start();
    window.select("Cube");
    window.frame(vec![]);
    window.click("Skip");
    window.click("Skip");
    assert_eq!(here(&window), (Some("add-controller"), State::Open));
    assert_eq!(origin(&window), Some("scene.json"));
    window
}

fn assert_paused(window: &Window) {
    assert_eq!(here(window), (Some("add-controller"), State::Elsewhere));
    let status = window.status();
    assert!(status.contains("goes on in scene.json."), "{status}");
    assert!(!status.contains("Character Controller"), "{status}");
    assert!(strokes(window).is_empty());
    for name in ["Show Me", "Skip", "Next", "Back", "Start Again"] {
        assert!(window.button(name).is_none(), "{name}");
    }
}

#[test]
fn a_sibling_scene_with_the_same_ids_does_not_go_on() {
    let mut window = two_scenes();
    let first = window.cube();
    window.open_sibling(SECOND);
    assert_eq!(window.cube(), first, "both templates use this ID");
    assert_paused(&window);
    window.add_controller();
    assert!(window.editor.session.is_dirty());
    assert_paused(&window);

    // The next session opens the second scene, where the place is the same.
    window.editor.command(Action::Save);
    window.reopen(SECOND);
    window.click("Resume");
    assert_paused(&window);
    window.select("Cube");
    window.frame(vec![]);
    assert_paused(&window);
    window.editor.command(Action::Duplicate);
    window.frame(vec![]);
    assert!(window.editor.session.is_dirty());

    // Back through Open, which asks about the unsaved changes.
    window.click("Return to Scene");
    window.until("the question", |window| {
        window.button("Discard and Open").is_some()
    });
    window.click("Cancel");
    assert!(window.opened.is_none());
    assert_paused(&window);
    window.click("Return to Scene");
    window.until("the question", |window| {
        window.button("Discard and Open").is_some()
    });
    window.click("Discard and Open");
    window.take_opened();
    assert!(window.editor.path.ends_with("scene.json"));
    assert!(!window.editor.path.ends_with(SECOND));
    assert_eq!(here(&window), (Some("add-controller"), State::Open));
    window.add_controller();
    assert_eq!(here(&window).0, Some("shape-cube"));

    // And reopened in the first scene, it goes on at once.
    window.editor.command(Action::Save);
    window.reopen("scene.json");
    window.click("Resume");
    assert_eq!(here(&window), (Some("shape-cube"), State::Open));
}

/// Both scenes are open: the tutorial turns to its own, and nothing is asked.
#[test]
fn return_turns_to_a_scene_that_is_open_beside() {
    let mut window = two_scenes();
    let second = window.sibling(SECOND);
    let session = ComponentSession::open(&second).unwrap();
    window.editor.open_beside(second, session).unwrap();
    window.editor.go_to_scene(&window.ctx.clone(), SECOND);
    window.until("the second scene", |window| {
        window.editor.path.ends_with(SECOND)
    });
    window.frame(vec![]);
    assert_paused(&window);
    window.add_controller();
    assert_paused(&window);
    window.click("Return to Scene");
    window.until("the first scene", |window| {
        !window.editor.path.ends_with(SECOND)
    });
    window.frame(vec![]);
    assert!(window.opened.is_none());
    assert_eq!(here(&window), (Some("add-controller"), State::Open));
}

#[test]
fn without_its_scene_a_tutorial_starts_again_where_it_is() {
    // Gone before the second scene opens, and while it is open.
    for before in [true, false] {
        let mut window = two_scenes();
        let first = window.editor.path.clone();
        if before {
            std::fs::remove_file(&first).unwrap();
        }
        window.open_sibling(SECOND);
        if !before {
            assert_paused(&window);
            std::fs::remove_file(&first).unwrap();
            window.click("Return to Scene");
        }
        assert_eq!(here(&window), (Some("add-controller"), State::Lost));
        let status = window.status();
        assert!(status.contains("scene.json is gone."), "{status}");
        assert!(window.button("Return to Scene").is_none());
        assert!(strokes(&window).is_empty());
        window.add_controller();
        assert_eq!(here(&window), (Some("add-controller"), State::Lost));
        window.click("Start Again");
        assert_eq!(here(&window).0, Some("select-cube"));
        assert_eq!(origin(&window), Some(SECOND));
        assert!(window.opened.is_none());
    }
}

/// A place of before the scene was kept could be that of any scene.
#[test]
fn an_old_place_is_not_bound_to_the_scene_that_is_open() {
    let mut window = two_scenes();
    window.click("Leave");
    let root = window.editor.path.parent().unwrap().to_owned();
    let root = root.canonicalize().unwrap();
    let mut old = window.editor.tutorial_left_at(&WALK).unwrap().clone();
    old.scene = None;
    window.editor.workspace.remember_tutorial(&root, old);
    window.reopen("scene.json");
    window.click("Resume");
    assert_eq!(here(&window), (Some("add-controller"), State::Lost));
    assert_eq!(origin(&window), None);
    let status = window.status();
    assert!(status.contains("is not known."), "{status}");
    window.add_controller();
    assert_eq!(here(&window), (Some("add-controller"), State::Lost));
    window.click("Leave");
    let left = window.editor.tutorial_left_at(&WALK).unwrap();
    assert_eq!(left.scene, None);
    window.click("Resume");
    window.click("Start Again");
    assert_eq!(here(&window).0, Some("select-cube"));
    assert_eq!(origin(&window), Some("scene.json"));
}

#[test]
fn the_first_step_follows_the_object_it_found() {
    let mut window = Window::new();
    window.start();
    let status = window.status();
    assert!(status.contains("Choose Cube in the"), "{status}");
    let cube = window.cube();
    window.select("Cube");
    window.frame(vec![]);
    let put = |window: &mut Window, id: &str, name: &str| {
        let scene = window.editor.session.scene();
        let mut objects = scene.objects.iter();
        let mut object = objects.find(|object| object.id == cube).unwrap().clone();
        if id != cube {
            for part in &mut object.components {
                part.id = format!("{id}-{}", part.id);
            }
        }
        (object.id, object.name) = (id.into(), name.into());
        let revision = window.editor.session.revision();
        window.editor.session.put_object(revision, object).unwrap();
        window.editor.refresh();
        window.frame(vec![]);
    };
    // Renamed, with another object that has the old name.
    put(&mut window, &cube, "{asset:script} Hero");
    put(&mut window, "another", "Cube");
    window.editor.select(None);
    window.click("Back");
    assert_eq!(here(&window), (Some("select-cube"), State::Open));
    let status = window.status();
    assert!(
        status.contains("Choose {asset:script} Hero in the"),
        "{status}"
    );
    put(&mut window, &cube, "Hero");
    let status = window.status();
    assert!(status.contains("Choose Hero in the"), "{status}");
    window.frame(vec![]);
    assert_on(&window, "Hero");
    window.editor.select(Some("another".into()));
    window.frame(vec![]);
    window.frame(vec![]);
    assert_eq!(here(&window), (Some("select-cube"), State::Open));
    window.click("Show Me");
    window.frame(vec![]);
    window.frame(vec![]);
    assert_eq!(window.focused(), Some("Hero"));
    window.key(Key::Enter);
    window.frame(vec![]);
    assert_eq!(here(&window).0, Some("create-script"));
    let found = |window: &Window| {
        let progress = window.editor.tutorial.as_ref().unwrap();
        progress.found()["cube"].clone()
    };
    assert_eq!(found(&window), cube);

    // Deleted, the template's name is what there is to go by.
    window.editor.command(Action::Delete);
    window.editor.select(None);
    window.click("Back");
    window.frame(vec![]);
    assert_eq!(here(&window), (Some("select-cube"), State::Open));
    let status = window.status();
    assert!(status.contains("Choose Cube in the"), "{status}");
    assert_on(&window, "Cube");
    window.click("Show Me");
    window.frame(vec![]);
    window.frame(vec![]);
    assert_eq!(window.focused(), Some("Cube"));
    window.key(Key::Enter);
    window.frame(vec![]);
    assert_eq!(here(&window).0, Some("create-script"));
    assert_eq!(found(&window), "another");
}
