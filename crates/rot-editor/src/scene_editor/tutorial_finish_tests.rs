//! The walk tutorial from its first step to its last, in a new project that
//! runs in Play.
use super::pane_tests::Window;
use super::pointing_tests::assert_on;
use super::progress::State;
use super::*;
use crate::input_ui::{Next, Side};
use crate::{scene_editor::component_inspector::AddComponent, workspace::Action};
use eframe::egui::{self, accesskit::Role, Key};
use rot_scene::{
    component_scene::{Component, ComponentSession, ObjectNode},
    input::{ActionDefinition, ActionKind, InputKey},
};

impl Window {
    fn step(&self) -> Option<&'static str> {
        let progress = self.editor.tutorial.as_ref().unwrap();
        progress.step().map(|step| step.id.as_str())
    }

    fn state(&self) -> State {
        self.editor.tutorial.as_ref().unwrap().state()
    }

    /// The step `id` is shown and was not done before.
    fn at_open(&mut self, id: &str) {
        self.until(id, |window| window.step() == Some(id));
        self.frame(vec![]);
        assert_eq!((self.step(), self.state()), (Some(id), State::Open));
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
        self.frame(vec![]);
    }

    /// Give the selected object's settings as the Inspector does.
    fn edit(&mut self, change: impl FnOnce(&mut ObjectNode)) {
        change(self.editor.draft.as_mut().expect("a selected object"));
        assert!(self.editor.apply(), "{:?}", self.editor.inspector_error);
        self.frame(vec![]);
    }

    fn walk_script(&self) -> Option<String> {
        let assets = self.editor.assets.as_ref()?;
        let info = assets.infos().find(|info| info.source.ends_with(".lua"))?;
        Some(info.id.clone())
    }

    /// Hold W in the running game until the tutorial sees a metre of way.
    fn walk(&mut self) {
        let key = |pressed| {
            vec![egui::Event::Key {
                key: Key::W,
                physical_key: Some(Key::W),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        self.until("the game's controls", |window| {
            window.editor.runtime.input_owned()
        });
        assert_eq!(self.step(), Some("walk"));
        // A change that the editor sees late restarts Play. The new run has
        // no keyboard until the game is clicked, and no key that is held.
        let run = |window: &Self| window.editor.tutorial_snapshot().run.map(|run| run.key);
        while self.step() == Some("walk") {
            self.until("the game's controls", |window| {
                window.editor.runtime.input_owned() && run(window).is_some()
            });
            let pressed = run(self);
            self.frame(key(true));
            self.until("one metre", |window| {
                let now = run(window);
                window.step() != Some("walk") || now.is_some() && now != pressed
            });
            self.frame(key(false));
            if self.step() == Some("walk") {
                self.until("the restarted Play", |window| {
                    window.editor.runtime.is_playing()
                });
                self.editor.command(Action::FocusRuntime);
            }
        }
    }

    fn finished(&mut self) {
        self.until("the end", |window| window.step().is_none());
        assert!(!self.editor.session.is_dirty());
        let saved = ComponentSession::open(&self.editor.path).unwrap();
        assert_eq!(saved.scene().objects, self.editor.session.scene().objects);
        for lead in &WALK.next {
            assert!(self.button(&lead.title).is_some(), "{}", lead.title);
        }
    }
}

/// The tutorial after its second step, with the walk script saved as `name`.
fn with_script(name: &str) -> Window {
    let mut window = Window::new();
    window.start();
    window.at_open("select-cube");
    window.select("Cube");

    window.at_open("create-script");
    let project = window.editor.startup_project.as_ref().unwrap();
    let folder = window.editor.asset_browser.import_folder();
    let template = crate::scene_editor::project_assets::ScriptTemplate::WalkController;
    window
        .editor
        .asset_browser
        .queue_new_script(project, folder, template);
    window.frame(vec![]);
    window.frame(vec![]);
    window.type_text(name);
    window.key(Key::Enter);
    window.at_open("add-script");
    window
}

/// The tutorial at its walk step, with all that comes before done.
fn ready_to_walk() -> Window {
    let mut window = with_script("Walk");
    window.select("Cube");
    let owner = window.editor.draft.as_ref().unwrap().id.clone();
    let source = window.walk_script().unwrap();
    window
        .editor
        .add_component(AddComponent::Script { source, owner });

    window.at_open("add-controller");
    window
        .editor
        .add_component(AddComponent::CharacterController);

    window.at_open("shape-cube");
    window.edit(|cube| {
        cube.transform.translation[1] = 0.55;
        cube.transform.scale = [0.4, 1.0, 0.4];
    });

    window.at_open("size-controller");
    window.edit(|cube| {
        let sizes = cube
            .components
            .iter_mut()
            .find_map(|part| match &mut part.kind {
                Component::CharacterController { radius, height, .. } => Some((radius, height)),
                _ => None,
            });
        let (radius, height) = sizes.unwrap();
        (*radius, *height) = (0.3, 1.0);
    });

    window.at_open("solid-ground");
    window.select("Ground");
    window.editor.add_component(AddComponent::Collider);

    for (step, id, negative, positive) in [
        ("sideways-keys", "move_x", InputKey::A, InputKey::D),
        ("forward-keys", "move_z", InputKey::W, InputKey::S),
    ] {
        window.at_open(step);
        let action = ActionDefinition {
            kind: ActionKind::Axis1d {
                negative: vec![negative],
                positive: vec![positive],
                mouse: None,
                gamepad: None,
                sensitivity: 1.0,
            },
            ..ActionDefinition::default()
        };
        let revision = window.editor.session.revision();
        let editor = &mut window.editor;
        editor.set_input_action(revision, id, Some(action)).unwrap();
        window.editor.refresh();
    }

    window.at_open("walk");
    window
}

#[test]
fn the_walk_tutorial_can_be_finished() {
    let mut window = ready_to_walk();
    window.editor.command(Action::Play);
    window.until("Play", |window| window.editor.runtime.in_play_mode());
    window.editor.command(Action::FocusRuntime);
    window.walk();

    // An edit restarts Play by itself. That is no Stop.
    window.at_open("stop");
    let run = |window: &Window| {
        let run = window.editor.tutorial_snapshot().run;
        run.map(|run| run.key)
    };
    let first = run(&window).expect("a running game");
    let revision = window.editor.session.revision();
    let mut added = {
        let mut objects = window.editor.session.scene().objects.iter();
        objects
            .find(|object| object.name == "Ground")
            .unwrap()
            .clone()
    };
    added.id = "second-ground".into();
    for part in &mut added.components {
        part.id = format!("second-{}", part.id);
    }
    added.transform.translation[0] += 50.0;
    window.editor.session.put_object(revision, added).unwrap();
    window.editor.refresh();
    window.until("Play to restart", |window| {
        assert_eq!(window.step(), Some("stop"));
        window.editor.runtime.is_playing() && run(window).is_some_and(|key| key != first)
    });
    window.at_open("stop");

    window.click("Stop");
    window.at_open("save");
    window.editor.command(Action::Save);
    window.finished();
}

/// The step names the script the creator made, whatever it is called.
#[test]
fn a_walk_script_of_another_name_is_the_one_to_add() {
    let mut window = with_script("Mover");
    let status = window.status().to_owned();
    assert!(status.contains("then Mover.lua."), "{status}");
    window.select("Cube");
    window.frame(vec![]);
    window.click("Add Component");
    window.type_text("Script");
    window.key(Key::Enter);
    window.until("the list of scripts", |window| {
        let seen = window.way().1;
        seen.is_some_and(|mark| mark.place == super::pointing::Place::Asset)
    });
    window.frame(vec![]);
    // The one in the list, not the file in Assets.
    let listed = window.way().1.unwrap().rect;
    let mut nodes = window.nodes.iter().map(|(_, node)| node);
    assert!(nodes.any(|node| {
        node.label() == Some("Mover.lua") && listed.contains(super::pane_tests::center(node))
    }));
    window.click_at(listed.center());
    window.at_open("add-controller");

    // Another of this name: both are listed by their paths.
    let project = window.editor.startup_project.as_ref().unwrap();
    let root = project.root().to_path_buf();
    let mover = window.walk_script().unwrap();
    let source = |window: &Window, id: &str| {
        let mut infos = window.editor.assets.as_ref().unwrap().infos();
        infos.find(|info| info.id == id).unwrap().source.clone()
    };
    let path = source(&window, &mover);
    std::fs::create_dir_all(root.join("Assets/Other")).unwrap();
    std::fs::write(root.join("Assets/Other/Mover.lua"), "-- empty").unwrap();
    let assets = window.editor.assets.as_mut().unwrap();
    assets.import("other", "Assets/Other/Mover.lua").unwrap();
    window.click("Back");
    let status = window.status().to_owned();
    assert!(status.contains(&format!("then {path}.")), "{status}");

    // Without the file the way leads back to making one.
    std::fs::remove_file(root.join(&path)).unwrap();
    let assets = window.editor.assets.as_mut().unwrap();
    let _ = assets.refresh(&mover);
    window.until("the lost script", |window| {
        matches!(window.state(), State::Missing(1))
    });
    let status = window.status().to_owned();
    assert!(status.contains("walk script"), "{status}");
    window.click("Back");
    assert_eq!(
        (window.step(), window.state()),
        (Some("create-script"), State::Open)
    );
}

/// A maximized Game covers the Tutorials panel while the cube walks.
#[test]
fn the_walk_counts_while_the_game_is_maximized() {
    for by_hand in [false, true] {
        let mut window = ready_to_walk();
        window.editor.workspace.prefs.maximize_on_play = !by_hand;
        window.editor.show_pane(Pane::Game, true);
        window.frame(vec![]);
        window.editor.command(Action::Play);
        window.until("Play", |window| window.editor.runtime.in_play_mode());
        if by_hand {
            window.editor.maximize_pane(Pane::Game);
        }
        window.editor.command(Action::FocusRuntime);
        window.until("a maximized Game", |window| {
            !window.editor.pane_drawn(Pane::Tutorials)
        });
        window.walk();
        assert!(!window.editor.pane_drawn(Pane::Tutorials), "{by_hand}");
        assert!(window.editor.covered_by_game(Pane::Tutorials));
        // A panel that the arrangement behind it does not show is not covered.
        assert!(!window.editor.covered_by_game(Pane::Profiler));

        window.at_open("stop");
        window.click("Stop");
        if by_hand {
            window.editor.restore_pane();
        }
        window.at_open("save");
    }
}

/// The Game view in its own window covers nothing in the main one.
#[test]
fn a_popped_out_game_does_not_cover_the_tutorial() {
    let mut window = Window::new();
    window.start();
    window.at_open("select-cube");
    window.editor.command(Action::Play);
    window.until("Play", |window| window.editor.runtime.in_play_mode());
    window.editor.pop_out(Pane::Game);
    window.frame(vec![]);
    window.editor.maximize_pane(Pane::Inspector);
    window.frame(vec![]);
    assert!(window.editor.pane_drawn(Pane::Game));
    assert!(window.editor.pane_drawn(Pane::Inspector));
    assert!(!window.editor.pane_drawn(Pane::Tutorials));
    assert!(!window.editor.covered_by_game(Pane::Tutorials));
    window.select("Cube");
    window.frame(vec![]);
    assert!(window.editor.runtime.in_play_mode());
    assert_eq!(window.step(), Some("select-cube"));

    window.editor.restore_pane();
    window.frame(vec![]);
    let now = (window.step(), window.state());
    assert_eq!(now, (Some("select-cube"), State::Done));
}

fn tab(pressed: bool) -> egui::Event {
    egui::Event::Key {
        key: Key::Tab,
        physical_key: Some(Key::Tab),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

impl Window {
    /// Go to the control with Tab, as far as it takes.
    fn reach(&mut self, name: &str) {
        // A menu's command names its shortcut too.
        let prefix = format!("{name} ");
        let is_named = |label: &str| label == name || label.starts_with(&prefix);
        // A number loses its name while it has focus and can be typed in.
        let named = self.nodes.iter().filter(|(_, node)| {
            node.role() == Role::SpinButton && node.label().is_some_and(is_named)
        });
        let numbers = named.map(|(id, _)| *id).collect::<Vec<_>>();
        for _ in 0..300 {
            if numbers.contains(&self.focus) || self.focused().is_some_and(is_named) {
                return;
            }
            self.frame([true, false].map(tab).into());
            self.frame(vec![]);
        }
        panic!("Tab does not reach {name}: {:?}", self.names());
    }

    fn press(&mut self, name: &str) {
        self.reach(name);
        self.key(Key::Enter);
        self.frame(vec![]);
    }

    fn show_me(&mut self) {
        self.press(Text::TutorialShowMe.plain());
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn select_all_and_type(&mut self, text: &str) {
        let modifiers = egui::Modifiers {
            ctrl: true,
            ..egui::Modifiers::COMMAND
        };
        self.key_with(modifiers, Key::A);
        self.type_text(text);
    }

    fn tab_back(&mut self) {
        self.key_with(egui::Modifiers::SHIFT, Key::Tab);
    }

    /// From the focused **Add Key**: a key that is captured.
    fn add_key(&mut self, key: Key) {
        self.reach(Text::AddKey.plain());
        self.key(Key::Enter);
        self.tab_back();
        self.tab_back();
        assert_eq!(self.focused(), Some(Text::Capture.plain()));
        self.key(Key::Enter);
        assert_eq!(self.focused(), Some(Text::CancelKeyCapture.plain()));
        self.key(key);
        // Past this row's own Add Key.
        self.reach(Text::AddKey.plain());
        self.key(Key::Tab);
    }

    fn add(&mut self, name: &str) {
        self.show_me();
        assert_eq!(self.focused(), Some(Text::ComponentAdd.plain()));
        self.key(Key::Enter);
        self.frame(vec![]);
        self.type_text(name);
        self.key(Key::Enter);
        self.frame(vec![]);
    }
}

/// The project has both actions, not as the walk needs them: each is edited,
/// as its ID cannot be given a second time.
#[test]
fn an_action_that_exists_is_edited() {
    let mut window = Window::new();
    window.size = egui::vec2(1280.0, 720.0);
    let button = |key| ActionKind::Button {
        keys: vec![key],
        mouse_buttons: vec![],
        gamepad_buttons: vec![],
    };
    let empty = ActionKind::Axis1d {
        negative: vec![],
        positive: vec![],
        mouse: None,
        gamepad: None,
        sensitivity: 1.0,
    };
    // Others before, between and after them, so the page scrolls.
    let after = ["open", "pause", "quit", "run", "sit", "talk", "use", "view"];
    let after = after.map(|id| (id, button(InputKey::E)));
    for (id, kind) in [
        ("fire", button(InputKey::F)),
        ("jump", button(InputKey::Space)),
        ("move_x", button(InputKey::D)),
        ("move_y", button(InputKey::Q)),
        ("move_z", empty),
    ]
    .into_iter()
    .chain(after)
    {
        let action = ActionDefinition {
            kind,
            ..ActionDefinition::default()
        };
        let revision = window.editor.session.revision();
        let editor = &mut window.editor;
        editor.set_input_action(revision, id, Some(action)).unwrap();
        window.editor.refresh();
    }
    window.start();
    window.at_open("select-cube");
    window.select("Cube");
    window.at_open("create-script");
    let index = |id| WALK.steps.iter().position(|step| step.id == id).unwrap();
    let progress = window.editor.tutorial.as_mut().unwrap();
    progress.show(index("sideways-keys"));
    window.at_open("sideways-keys");
    window.show_me();
    window.key(Key::Enter);
    window.press(Text::LabelProjectSettings.plain());
    window.press(Text::InputUiInputActions.plain());
    for (step, id, missing) in [
        ("sideways-keys", "move_x", &[Key::A][..]),
        ("forward-keys", "move_z", &[Key::W, Key::S][..]),
    ] {
        window.at_open(step);
        let progress = window.editor.tutorial.as_ref().unwrap();
        let (text, _) = progress
            .step()
            .unwrap()
            .way(&window.editor.input_action_map);
        assert!(text.contains(&format!("Choose Edit under {id}.")), "{text}");
        assert!(!text.contains("Add Axis"), "{text}");
        // Show Me is on the Edit button under this action's name.
        window.show_me();
        assert_eq!(window.focused(), Some(Text::ComponentEditMenu.plain()));
        window.frame(vec![]);
        let mark = window.way().1.expect("an outline");
        assert_eq!(mark.place, super::pointing::Place::EditAction);
        let bounds = |is: &dyn Fn(&egui::accesskit::Node) -> bool| {
            let nodes = window.nodes.iter().filter(|(_, node)| is(node));
            nodes
                .map(|(_, node)| super::pane_tests::center(node))
                .collect::<Vec<_>>()
        };
        let focused = window.focus;
        let nodes = window.nodes.iter().find(|(id, _)| *id == focused).unwrap();
        assert!(mark.rect.contains(super::pane_tests::center(&nodes.1)));
        let text = |node: &egui::accesskit::Node| {
            let text = node.label().or(node.value()).unwrap_or_default();
            text.to_owned()
        };
        let above = |name: &str| {
            let named = bounds(&|node| text(node).ends_with(&format!(" · {name}")));
            named.first().map(|at| at.y)
        };
        let edit = mark.rect.center().y;
        let own = above(id).expect("the action's name");
        assert!(own < edit, "{id}");
        for other in ["fire", "jump", "move_x", "move_y", "move_z", "open"] {
            // No other name is between them.
            let other = above(other).filter(|y| *y > own);
            assert!(other.is_none_or(|y| y > edit), "{id}");
        }

        // Out of sight nothing else is outlined, and Show Me finds it again.
        window.frame(vec![egui::Event::PointerMoved(mark.rect.center())]);
        for _ in 0..200 {
            window.frame(vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                source: egui::MouseWheelSource::Unknown,
                delta: egui::vec2(0.0, -40.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
            }]);
            if window.way().1.is_none() {
                break;
            }
        }
        assert!(window.way().1.is_none(), "{id} stays in sight");
        window.show_me();
        assert_eq!(window.focus, focused, "{id}");
        window.frame(vec![]);
        assert!(window.way().1.is_some(), "{id}");

        window.key(Key::Enter);
        window.frame(vec![]);
        if id == "move_x" {
            let mut nodes = window.nodes.iter().map(|(_, node)| node);
            let kind = nodes
                .find(|node| node.role() == Role::ComboBox && text(node) == Text::Button.plain());
            let kind = super::pane_tests::center(kind.expect("the kind"));
            assert_eq!(
                window.way().1.map(|mark| mark.place),
                Some(super::pointing::Place::Form(Next::Kind))
            );
            window.click_at(kind);
            window.click(Text::InputAxis.plain());
        }
        let keys = missing.iter();
        keys.for_each(|key| window.add_key(*key));
        window.press(Text::ApplyAction.plain());
        let action = &window.editor.input_action_map[id];
        assert!(matches!(action.kind, ActionKind::Axis1d { .. }), "{id}");
    }
    window.frame(vec![]);
    assert_eq!((window.step(), window.state()), (Some("walk"), State::Open));
}

impl Window {
    /// The form of `step`, opened in Project Settings.
    fn open_form(&mut self, step: &str, button: &str) {
        self.start();
        self.at_open("select-cube");
        self.select("Cube");
        self.at_open("create-script");
        let index = WALK.steps.iter().position(|one| one.id == step).unwrap();
        self.editor.tutorial.as_mut().unwrap().show(index);
        self.at_open(step);
        self.show_me();
        self.key(Key::Enter);
        self.press(Text::LabelProjectSettings.plain());
        self.press(Text::InputUiInputActions.plain());
        self.show_me();
        assert_eq!(self.focused(), Some(button));
        self.key(Key::Enter);
        self.frame(vec![]);
    }

    fn outlined_next(&self) -> Option<Next> {
        match self.way().1?.place {
            super::pointing::Place::Form(next) => Some(next),
            _ => None,
        }
    }

    /// What the form lacks next.
    fn next(&self) -> Next {
        match self.way().0 {
            super::pointing::End::Control(super::pointing::Place::Form(next)) => next,
            end => panic!("no form at {end:?}"),
        }
    }
}

/// Apply Action in sight is not where an unfinished form goes on.
#[test]
fn an_unfinished_action_is_not_applied() {
    let mut window = Window::new();
    window.size = egui::vec2(1280.0, 720.0);
    window.open_form("sideways-keys", Text::AddAxis.plain());
    assert_eq!(window.next(), Next::Id);
    let field = window.way().1.unwrap().rect.center();
    window.frame(vec![egui::Event::PointerMoved(field)]);
    for _ in 0..40 {
        window.frame(vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            source: egui::MouseWheelSource::Unknown,
            delta: egui::vec2(0.0, -60.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    let apply = window.button(Text::ApplyAction.plain()).unwrap();
    let apply = super::pane_tests::center(apply);
    assert!(apply.y < window.size.y, "{apply:?}");
    let strokes = super::pointing_tests::strokes(&window);
    assert!(!strokes.iter().any(|at| at.contains(apply)));
    assert_eq!(window.next(), Next::Id);
    window.show_me();
    let focus = window.focus;
    let field = window.nodes.iter().find(|(id, _)| *id == focus).unwrap();
    assert_eq!(field.1.value(), Some("action-1"));
    assert_eq!(window.outlined_next(), Some(Next::Id));
    window.select_all_and_type("move_x");
    window.frame(vec![]);
    assert_eq!(window.outlined_next(), Some(Next::Add(Side::Negative)));
    window.show_me();
    assert_eq!(window.focused(), Some(Text::AddKey.plain()));
}

/// Each key is on the other side, where the lists do not offer it a second
/// time. Show Me and Enter lead through, and the creator's own key stays.
#[test]
fn an_axis_with_its_keys_the_wrong_way_round_can_be_put_right() {
    let mut window = Window::new();
    let action = ActionDefinition {
        kind: ActionKind::Axis1d {
            negative: vec![InputKey::ArrowLeft, InputKey::D],
            positive: vec![InputKey::A],
            mouse: None,
            gamepad: None,
            sensitivity: 1.0,
        },
        ..ActionDefinition::default()
    };
    let revision = window.editor.session.revision();
    let editor = &mut window.editor;
    editor
        .set_input_action(revision, "move_x", Some(action))
        .unwrap();
    window.editor.refresh();
    window.open_form("sideways-keys", Text::ComponentEditMenu.plain());
    let mut way = Vec::new();
    loop {
        let next = window.next();
        way.push(next);
        assert!(way.len() < 10, "{way:?}");
        window.show_me();
        window.key(Key::Enter);
        match next {
            Next::Capture(Side::Negative, _) => window.key(Key::A),
            Next::Capture(..) => window.key(Key::D),
            _ => {}
        }
        window.frame(vec![]);
        if next == Next::Apply {
            break;
        }
    }
    assert_eq!(way[0], Next::Remove(Side::Positive, 0));
    assert!(way.contains(&Next::Remove(Side::Negative, 1)), "{way:?}");
    let ActionKind::Axis1d {
        negative, positive, ..
    } = &window.editor.input_action_map["move_x"].kind
    else {
        panic!("an axis");
    };
    assert_eq!(negative, &[InputKey::ArrowLeft, InputKey::A]);
    assert_eq!(positive, &[InputKey::D]);
    window.at_open("forward-keys");
}

/// From the first step to the last without a pointer.
#[test]
fn the_tutorial_works_with_keys_alone() {
    let mut window = Window::new();
    window.editor.command(Action::Tutorials);
    window.frame(vec![]);
    window.frame(vec![]);
    window.press(Text::TutorialStart.plain());

    window.at_open("select-cube");
    window.show_me();
    window.key(Key::Enter);

    window.at_open("create-script");
    window.show_me();
    window.key(Key::Enter);
    window.press(Text::ComponentCreate.plain());
    window.press(Text::AssetNewWalkController.plain());
    window.frame(vec![]);
    window.type_text("Walk");
    window.key(Key::Enter);

    window.at_open("add-script");
    // The Inspector shows the new script, so the cube is to be chosen again.
    window.show_me();
    assert_eq!(window.focused(), Some("Cube"));
    window.key(Key::Enter);
    window.add(Text::ComponentScript.plain());
    window.type_text("Walk");
    window.key(Key::Enter);

    window.at_open("add-controller");
    window.add(Text::ComponentCharacterController.plain());

    window.at_open("shape-cube");
    // Position Y, Scale X and Scale Z: each time the next that is not right.
    for number in ["0.55", "0.4", "0.4"] {
        window.show_me();
        window.select_all_and_type(number);
        window.key(Key::Enter);
    }

    window.at_open("size-controller");
    // Radius, then Height.
    for number in ["0.3", "1"] {
        window.show_me();
        window.select_all_and_type(number);
        window.key(Key::Enter);
    }

    window.at_open("solid-ground");
    window.show_me();
    window.key(Key::Enter);
    window.add(Text::ComponentCollider.plain());

    window.at_open("sideways-keys");
    window.show_me();
    window.key(Key::Enter);
    window.press(Text::LabelProjectSettings.plain());
    window.press(Text::InputUiInputActions.plain());
    for (step, id, negative, positive) in [
        ("sideways-keys", "move_x", Key::A, Key::D),
        ("forward-keys", "move_z", Key::W, Key::S),
    ] {
        window.at_open(step);
        window.press(Text::AddAxis.plain());
        window.select_all_and_type(id);
        window.add_key(negative);
        window.add_key(positive);
        window.press(Text::ApplyAction.plain());
    }
    window.frame(vec![]);
    assert_eq!((window.step(), window.state()), (Some("walk"), State::Open));
    assert!(window.editor.project_settings.is_some());
    assert_on(&window, "Close Settings");
    window.show_me();
    assert_eq!(window.focused(), Some("Close Settings"));
    window.key(Key::Enter);
    window.frame(vec![]);
    assert!(window.editor.project_settings.is_none());

    window.at_open("walk");
    window.show_me();
    assert_eq!(window.focused(), Some(Text::LabelPlay.plain()));
    window.key(Key::Enter);
    window.until("Play", |window| window.editor.runtime.in_play_mode());
    // Play gives the game the keyboard.
    window.walk();

    window.at_open("stop");
    window.key(Key::Escape);
    window.show_me();
    window.key(Key::Enter);

    window.at_open("save");
    window.show_me();
    window.key(Key::Enter);
    window.press(Text::LabelSave.plain());
    window.finished();
}
