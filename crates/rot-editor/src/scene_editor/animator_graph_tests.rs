//! Window → Animator on the Runner Wave sample: transitions dragged and
//! deleted, states added, renamed, made the default, moved and deleted, each
//! one Undo step; the lists and the graph in step; the layers; and Play's
//! running state and cross-fade.
use super::*;
use crate::scene_editor::graph_canvas::tests::{named, press, Rig};
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::collections::BTreeMap;
use std::path::Path;

const ANIMATOR: &str = "runner-rig-animator";

fn project() -> (tempfile::TempDir, ComponentWorkspace) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("animator-graph-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/runner-wave");
    std::fs::create_dir(folder.path().join("Assets")).unwrap();
    for file in [
        "run-and-wave.scene.json",
        "Assets/Runner.glb",
        "Assets/Runner.glb.rotmeta",
    ] {
        std::fs::copy(sample.join(file), folder.path().join(file)).unwrap();
    }
    let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
    store
        .import_glb_at(store.revision(), "runner", "Assets/Runner.glb")
        .unwrap();
    let path = folder.path().join("run-and-wave.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.assets = Some(store);
    editor.select(Some("runner-rig".into()));
    (folder, editor)
}

fn machine(editor: &ComponentWorkspace) -> AnimatorStateMachine {
    editor
        .session
        .scene()
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::Animator {
                state_machine: Some(machine),
                ..
            } if component.id == ANIMATOR => Some(machine.clone()),
            _ => None,
        })
        .unwrap()
}

fn steps(editor: &ComponentWorkspace) -> usize {
    editor.session.history_position().0
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Frames of the pane alone.
struct Pane {
    rig: Rig,
    labels: Vec<(String, Rect)>,
}

impl Pane {
    fn new(editor: &mut ComponentWorkspace) -> Self {
        let mut pane = Self {
            rig: Rig::new(),
            labels: Vec::new(),
        };
        crate::editor_theme::configure(&pane.rig.ctx);
        editor.open_animator_graph(ANIMATOR.into());
        pane.frame(editor, Vec::new());
        pane.frame(editor, Vec::new());
        pane
    }

    fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        self.labels = self
            .rig
            .frame(events, |ui| editor.animator_graph_pane(ui, false));
    }

    fn at(&self, name: &str) -> Rect {
        named(&self.labels, name)
    }

    fn has(&self, name: &str) -> bool {
        self.labels.iter().any(|(label, _)| label == name)
    }

    fn drag(&mut self, editor: &mut ComponentWorkspace, from: Pos2, to: Pos2) {
        for step in [
            vec![egui::Event::PointerMoved(from)],
            vec![press(from, true, egui::Modifiers::NONE)],
            vec![egui::Event::PointerMoved(from.lerp(to, 0.5))],
            vec![egui::Event::PointerMoved(to)],
            vec![press(to, false, egui::Modifiers::NONE)],
            vec![],
        ] {
            self.frame(editor, step);
        }
    }

    fn click(&mut self, editor: &mut ComponentWorkspace, at: Pos2) {
        self.drag(editor, at, at);
    }

    fn double_click(&mut self, editor: &mut ComponentWorkspace, at: Pos2) {
        self.frame(editor, vec![egui::Event::PointerMoved(at)]);
        for _ in 0..2 {
            self.frame(editor, vec![press(at, true, egui::Modifiers::NONE)]);
            self.frame(editor, vec![press(at, false, egui::Modifiers::NONE)]);
        }
        self.frame(editor, vec![]);
    }

    /// Right-click `at` and choose the menu item `item`.
    fn menu(&mut self, editor: &mut ComponentWorkspace, at: Pos2, item: &str) {
        let secondary = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(editor, vec![egui::Event::PointerMoved(at)]);
        self.frame(editor, vec![secondary(true)]);
        self.frame(editor, vec![secondary(false)]);
        self.frame(editor, vec![]);
        let item = self.at(item).center();
        self.click(editor, item);
    }

    /// Ctrl+A, `text` and Enter into the focused field.
    fn type_text(&mut self, editor: &mut ComponentWorkspace, text: &str) {
        self.frame(editor, vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
        self.frame(editor, vec![egui::Event::Text(text.into())]);
        self.frame(editor, vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        self.frame(editor, vec![]);
    }

    /// The point just inside the right edge of box `name`.
    fn edge(&self, name: &str) -> Pos2 {
        let rect = self.at(name);
        egui::pos2(rect.right() - 3.0, rect.center().y)
    }

    /// An empty point of the canvas below the boxes.
    fn empty(&self) -> Pos2 {
        let canvas = self.at(Text::AnimatorGraphTitle.plain());
        egui::pos2(canvas.center().x, canvas.bottom() - 30.0)
    }
}

#[test]
fn animator_graph_drags_and_deletes_transitions_and_edits_states_one_undo_step_each() {
    let (_folder, mut editor) = project();
    let mut pane = Pane::new(&mut editor);
    // The sample's one state, marked as the default, and Any State.
    assert_eq!(
        editor.animator_graph.drawn.boxes,
        ["Run", Text::AnimatorAnyState.plain()]
    );
    let start = steps(&editor);

    // A double-click on empty space adds a state where it was clicked.
    let empty = pane.empty();
    pane.double_click(&mut editor, empty);
    assert_eq!(steps(&editor), start + 1);
    let added = machine(&editor).states[1].clone();
    assert!(added.position.is_some());
    assert!(pane.has(&added.name), "{:?}", pane.labels);
    // Selecting its box shows its fields beside the graph.
    let box_at = pane.at(&added.name).center();
    pane.click(&mut editor, box_at);
    assert_eq!(
        editor.animator_graph.drawn.state_fields.as_deref(),
        Some(added.name.as_str())
    );
    assert_eq!(steps(&editor), start + 1, "selecting is not an edit");

    // A drag from Run's edge to the new state adds a transition.
    let to = pane.at(&added.name).center();
    let edge = pane.edge("Run");
    pane.drag(&mut editor, edge, to);
    assert_eq!(steps(&editor), start + 2);
    let transitions = machine(&editor).transitions;
    assert_eq!(transitions.len(), 1);
    assert_eq!(
        (transitions[0].from.as_deref(), transitions[0].to.as_str()),
        (Some("Run"), added.name.as_str())
    );
    // A second one, back, draws beside it with its own name.
    let to = pane.at("Run").center();
    let edge = pane.edge(&added.name);
    pane.drag(&mut editor, edge, to);
    assert_eq!(machine(&editor).transitions.len(), 2);
    let there = format!("Run to {}", added.name);
    let back = format!("{} to Run", added.name);
    assert!(pane.at(&there).center().distance(pane.at(&back).center()) > 4.0);

    // Selecting the arrow shows its fields; Delete removes it.
    let arrow = pane.at(&back).center();
    pane.click(&mut editor, arrow);
    assert_eq!(editor.animator_graph.drawn.transition_fields, Some(1));
    pane.frame(
        &mut editor,
        vec![key(egui::Key::Delete, egui::Modifiers::NONE)],
    );
    pane.frame(&mut editor, vec![]);
    assert_eq!(steps(&editor), start + 4);
    assert_eq!(machine(&editor).transitions.len(), 1);
    assert!(!pane.has(&back));

    // Rename from the context menu, in place.
    let box_at = pane.at(&added.name).center();
    pane.menu(&mut editor, box_at, Text::AnimatorGraphRename.plain());
    pane.type_text(&mut editor, "Stroll");
    assert_eq!(steps(&editor), start + 5);
    let renamed = machine(&editor);
    assert_eq!(renamed.states[1].name, "Stroll");
    assert_eq!(renamed.transitions[0].to, "Stroll");
    assert!(pane.has("Stroll") && pane.has("Run to Stroll"));

    // Set as Default State, then delete the state with its transitions.
    let box_at = pane.at("Stroll").center();
    pane.menu(&mut editor, box_at, Text::AnimatorGraphSetDefault.plain());
    assert_eq!(steps(&editor), start + 6);
    assert_eq!(machine(&editor).entry_state, "Stroll");
    let box_at = pane.at("Stroll").center();
    pane.menu(&mut editor, box_at, Text::AnimatorGraphDelete.plain());
    assert_eq!(steps(&editor), start + 7);
    let deleted = machine(&editor);
    assert_eq!(deleted.states.len(), 1);
    assert!(deleted.transitions.is_empty());
    assert_eq!(deleted.entry_state, "Run");
    assert!(!pane.has("Stroll"));

    // Each was one step: Undo walks back through them in order.
    for expected in [
        (2, 1, "Stroll"),
        (2, 1, "Run"),
        (2, 1, "Run"),
        (2, 2, "Run"),
        (2, 1, "Run"),
        (2, 0, "Run"),
        (1, 0, "Run"),
    ] {
        editor.command(Action::Undo);
        pane.frame(&mut editor, vec![]);
        let machine = machine(&editor);
        assert_eq!(
            (
                machine.states.len(),
                machine.transitions.len(),
                machine.entry_state.as_str()
            ),
            expected
        );
    }
    assert_eq!(steps(&editor), start);
}

#[test]
fn animator_graph_moves_states_as_one_step_saves_the_place_and_undo_restores_it() {
    let (folder, mut editor) = project();
    let path = folder.path().join("run-and-wave.scene.json");
    let original = std::fs::read(&path).unwrap();
    let mut pane = Pane::new(&mut editor);
    // Saving without a move writes no position.
    editor.command(Action::Save);
    let saved = std::fs::read(&path).unwrap();
    assert!(!String::from_utf8_lossy(&saved).contains("\"position\""));
    let unmoved = ComponentScene::read_json(&original[..]).unwrap();
    let mut bytes = Vec::new();
    unmoved.write_json(&mut bytes).unwrap();
    assert_eq!(saved, bytes, "the sample saves the same bytes");

    // Add a second state, then box-select both and move them together.
    let empty = pane.empty();
    pane.double_click(&mut editor, empty);
    let before = machine(&editor);
    let start = steps(&editor);
    let canvas = pane.at(Text::AnimatorGraphTitle.plain());
    let corner = canvas.left_top() + egui::vec2(4.0, 4.0);
    let far = canvas.right_bottom() - egui::vec2(4.0, 4.0);
    pane.drag(&mut editor, corner, far);
    let run = pane.at("Run").center();
    pane.drag(&mut editor, run, run + egui::vec2(60.0, 40.0));
    assert_eq!(steps(&editor), start + 1, "one step for both states");
    let moved = machine(&editor);
    let zoom = editor.animator_graph.canvas.zoom;
    let run_at = state_positions(&before.states)[0] + egui::vec2(60.0, 40.0) / zoom;
    let other_at = state_positions(&before.states)[1] + egui::vec2(60.0, 40.0) / zoom;
    let near = |a: [f32; 2], b: Pos2| (egui::pos2(a[0], a[1]) - b).length() < 1.0;
    assert!(near(moved.states[0].position.unwrap(), run_at), "{moved:?}");
    assert!(
        near(moved.states[1].position.unwrap(), other_at),
        "{moved:?}"
    );

    // The place is saved and read back.
    editor.command(Action::Save);
    let reopened = ComponentScene::read_json(&std::fs::read(&path).unwrap()[..]).unwrap();
    let state = reopened
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::Animator {
                state_machine: Some(machine),
                ..
            } => Some(machine.states[0].clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(state.position, moved.states[0].position);

    // Undo puts both back where they were.
    editor.command(Action::Undo);
    pane.frame(&mut editor, vec![]);
    assert_eq!(machine(&editor), before);
    assert_eq!(machine(&editor).states[0].position, None);
}

#[test]
fn animator_graph_shows_each_layer() {
    let (_folder, mut editor) = project();
    let mut pane = Pane::new(&mut editor);
    assert!(pane.has("Run") && pane.has(Text::AnimatorAnyState.plain()));
    editor.animator_graph.layer = 1;
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    assert_eq!(editor.animator_graph.drawn.boxes, ["Wave"]);
    assert!(pane.has("Wave") && !pane.has("Run"));
    editor.animator_graph.layer = 0;
    pane.frame(&mut editor, vec![]);
    assert_eq!(
        editor.animator_graph.drawn.boxes,
        ["Run", Text::AnimatorAnyState.plain()]
    );
}

/// A snapshot of the Animator running `state`, blending from `from`.
fn running(state: &str, from: Option<&str>, progress: f32, wave: f32) -> AnimatorRuntimeSnapshot {
    AnimatorRuntimeSnapshot {
        object_id: "runner-rig".into(),
        component_id: ANIMATOR.into(),
        has_state_machine: true,
        current_state: state.into(),
        normalized_time: 0.25,
        is_transitioning: from.is_some(),
        blend_from: from.map(str::to_owned),
        blend_progress: progress,
        playback_speed: 1.0,
        states: Vec::new(),
        params: BTreeMap::from([("wave".to_owned(), RuntimeParamValue::Float(wave))]),
    }
}

#[test]
fn animator_graph_lights_the_running_state_and_the_blend_arrow() {
    let (_folder, mut editor) = project();
    let mut pane = Pane::new(&mut editor);
    let empty = pane.empty();
    pane.double_click(&mut editor, empty);
    let other = machine(&editor).states[1].name.clone();
    let edge = pane.edge("Run");
    let to = pane.at(&other).center();
    pane.drag(&mut editor, edge, to);
    assert_eq!(editor.animator_graph.drawn.lit, None);
    assert_eq!(
        editor.animator_graph.drawn.parameters,
        [("wave".to_owned(), "0.00".to_owned())]
    );

    // The runtime's state is lit and the parameters show live values.
    editor.animator_graph.live = Some(running("Run", None, 0.0, 0.75));
    pane.frame(&mut editor, vec![]);
    assert_eq!(editor.animator_graph.drawn.lit.as_deref(), Some("Run"));
    assert_eq!(editor.animator_graph.drawn.blend, None);
    assert_eq!(
        editor.animator_graph.drawn.parameters,
        [("wave".to_owned(), "0.75".to_owned())]
    );
    // A cross-fade to the other state lights it and shows on the arrow.
    editor.animator_graph.live = Some(running(&other, Some("Run"), 0.4, 0.75));
    pane.frame(&mut editor, vec![]);
    assert_eq!(
        editor.animator_graph.drawn.lit.as_deref(),
        Some(other.as_str())
    );
    assert_eq!(editor.animator_graph.drawn.blend, Some((0, 0.4)));
    editor.animator_graph.live = Some(running(&other, None, 0.0, 0.75));
    pane.frame(&mut editor, vec![]);
    assert_eq!(editor.animator_graph.drawn.blend, None);
}

#[test]
fn animator_graph_and_inspector_lists_stay_in_step() {
    let (_folder, mut editor) = project();
    let mut pane = Pane::new(&mut editor);
    let empty = pane.empty();
    pane.double_click(&mut editor, empty);
    let other = machine(&editor).states[1].name.clone();
    // A graph edit is in the draft the Inspector's lists draw.
    let listed =
        |editor: &ComponentWorkspace| match &editor.draft.as_ref().unwrap().components[0].kind {
            Component::Animator {
                state_machine: Some(machine),
                ..
            } => machine.clone(),
            _ => unreachable!(),
        };
    assert_eq!(listed(&editor).states[1].name, other);

    // The Inspector's list adds a transition: the graph draws its arrow.
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut workspace = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 2400.0))),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let b = node.bounds()?;
                        Some((
                            node.label()?.to_owned(),
                            Rect::from_min_max(
                                egui::pos2(b.x0 as f32, b.y0 as f32),
                                egui::pos2(b.x1 as f32, b.y1 as f32),
                            ),
                        ))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    // Edit Graph… beside Entry State opens the pane on this Animator.
    editor.hide_pane(super::Pane::Animator);
    editor.animator_graph = AnimatorGraph::default();
    for _ in 0..3 {
        workspace(&mut editor, vec![]);
    }
    let labels = workspace(&mut editor, vec![]);
    let graph = Text::AnimatorGraphTitle.plain();
    assert!(!labels.iter().any(|(label, _)| label == graph));
    let at = named(&labels, Text::AnimatorEditGraph.plain()).center();
    workspace(&mut editor, vec![egui::Event::PointerMoved(at)]);
    workspace(&mut editor, vec![press(at, true, egui::Modifiers::NONE)]);
    workspace(&mut editor, vec![press(at, false, egui::Modifiers::NONE)]);
    for _ in 0..3 {
        workspace(&mut editor, vec![]);
    }
    assert_eq!(editor.animator_graph.component.as_deref(), Some(ANIMATOR));
    let labels = workspace(&mut editor, vec![]);
    named(&labels, graph);
    named(&labels, &other);
    let add = format!("+ {}", Text::AnimatorAddTransition.plain());
    let at = named(&labels, &add).center();
    workspace(&mut editor, vec![egui::Event::PointerMoved(at)]);
    workspace(&mut editor, vec![press(at, true, egui::Modifiers::NONE)]);
    workspace(&mut editor, vec![press(at, false, egui::Modifiers::NONE)]);
    workspace(&mut editor, vec![]);
    let labels = workspace(&mut editor, vec![]);
    assert_eq!(machine(&editor).transitions.len(), 1);
    let arrow = format!("Run to {other}");
    named(&labels, &arrow);
}
