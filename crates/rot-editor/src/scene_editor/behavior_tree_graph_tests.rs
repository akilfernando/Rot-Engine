//! Window → Behavior Tree on the Guard Patrol Tree sample: a box for every
//! node in list order, the selected node's fields beside the graph, and a
//! scene opened and closed in the graph saving the same bytes.
use super::*;
use crate::scene_editor::graph_canvas::tests::{named, press, Rig};
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::path::Path;

const SCENE: &str = "guard-patrol-tree.scene.json";

fn project() -> (tempfile::TempDir, ComponentWorkspace) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let folder = tempfile::Builder::new()
        .prefix("behavior-tree-graph-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/guard-patrol");
    std::fs::copy(sample.join(SCENE), folder.path().join(SCENE)).unwrap();
    // The guard's Script, which offers the sample's Script Task.
    std::fs::create_dir_all(folder.path().join("Assets")).unwrap();
    for file in ["Rounds.lua", "Rounds.lua.rotmeta"] {
        std::fs::copy(
            sample.join("Assets").join(file),
            folder.path().join("Assets").join(file),
        )
        .unwrap();
    }
    let path = folder.path().join(SCENE);
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.select(Some("guard".into()));
    (folder, editor)
}

fn tree(editor: &ComponentWorkspace) -> BehaviorTree {
    editor
        .session
        .scene()
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::BehaviorTree(tree) => Some(tree.clone()),
            _ => None,
        })
        .unwrap()
}

/// The tree in the draft the Inspector's list draws.
fn listed(editor: &ComponentWorkspace) -> BehaviorTree {
    editor
        .draft
        .as_ref()
        .unwrap()
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::BehaviorTree(tree) => Some(tree.clone()),
            _ => None,
        })
        .unwrap()
}

fn steps(editor: &ComponentWorkspace) -> usize {
    editor.session.history_position().0
}

/// Frames of the pane alone.
struct Graph {
    rig: Rig,
    labels: Vec<(String, Rect)>,
}

impl Graph {
    fn new(editor: &mut ComponentWorkspace) -> Self {
        let mut graph = Self {
            rig: Rig::new(),
            labels: Vec::new(),
        };
        crate::editor_theme::configure(&graph.rig.ctx);
        editor.open_behavior_tree_graph();
        graph.frame(editor, Vec::new());
        graph.frame(editor, Vec::new());
        graph
    }

    fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        self.labels = self
            .rig
            .frame(events, |ui| editor.behavior_tree_graph_pane(ui, false));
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
}

/// The sample's nodes as the Inspector's list shows them, top to bottom.
fn list_order(root: &BtNode) -> Vec<String> {
    let mut names = Vec::new();
    root.walk("root", 1, &mut |node, path, _| {
        names.push(format!("{} ({path})", node_label(node).plain()));
    });
    names
}

#[test]
fn behavior_tree_graph_draws_a_box_for_every_sample_node_in_list_order() {
    let (_folder, mut editor) = project();
    let mut graph = Graph::new(&mut editor);
    let root = tree(&editor).root;
    let names: Vec<_> = editor
        .behavior_tree_graph
        .drawn
        .boxes
        .iter()
        .map(|(name, _)| name.clone())
        .collect();
    assert_eq!(names, list_order(&root));
    assert_eq!(names.len(), 10, "{names:?}");
    // Each box is a named control on the canvas, with a summary line.
    for name in &names {
        assert!(graph.has(name), "{name} in {:?}", graph.labels);
    }
    let summaries: Vec<_> = editor
        .behavior_tree_graph
        .drawn
        .boxes
        .iter()
        .map(|(_, summary)| summary.as_str())
        .collect();
    assert_eq!(
        summaries,
        [
            "2 children",
            "2 children",
            "visitor within 12 → target",
            "target",
            "5 children",
            "north-post",
            "1 s",
            "south-post",
            "1 s",
            "count_round",
        ]
    );
    // The root is on top; each level is lower and children run left to right.
    let rect = |path: &str| {
        graph.at(&names[list_order(&root)
            .iter()
            .position(|n| n.ends_with(&format!("({path})")))
            .unwrap()])
    };
    let top = rect("root");
    let chase = rect("root.children[0]");
    let patrol = rect("root.children[1]");
    assert!(top.bottom() < chase.top() && chase.top() == patrol.top());
    assert!(chase.right() < patrol.left());
    let posts: Vec<_> = (0..4)
        .map(|index| rect(&format!("root.children[1].children[{index}]")))
        .collect();
    assert!(posts
        .windows(2)
        .all(|pair| pair[0].right() < pair[1].left()));
    assert!(patrol.bottom() < posts[0].top());
    // Each Selector and Sequence has a pin, and each child a link.
    let pin = Text::BtGraphAddChild.plain().replace("{node}", &names[0]);
    assert!(graph.has(&pin));
    assert!(graph.has("root to root.children[1]"));
    assert!(graph.has("root.children[1] to root.children[1].children[3]"));

    // Selecting a box shows its fields beside the graph; it is not an edit.
    let start = steps(&editor);
    let wait = rect("root.children[1].children[1]").center();
    graph.click(&mut editor, wait);
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[1].children[1]")
    );
    assert_eq!(steps(&editor), start);
    // The fields sit beside the canvas, with the node's own buttons.
    let canvas = graph.at(Text::BtGraphTitle.plain());
    assert!(graph.at(Text::BtRemoveNode.plain()).left() > canvas.right());
    assert!(
        !graph.has(Text::BtAddNode.plain()),
        "a Wait has no children"
    );
    assert_eq!(listed(&editor), tree(&editor));
}

#[test]
fn behavior_tree_graph_opened_and_closed_saves_the_same_bytes() {
    let (folder, mut editor) = project();
    let path = folder.path().join(SCENE);
    let original = std::fs::read(&path).unwrap();
    let mut graph = Graph::new(&mut editor);
    let first = graph.at(&list_order(&tree(&editor).root)[1]).center();
    graph.click(&mut editor, first);
    graph.frame(&mut editor, vec![]);
    editor.hide_pane(Pane::BehaviorTree);
    editor.command(Action::Save);
    let saved = std::fs::read(&path).unwrap();
    let mut bytes = Vec::new();
    ComponentScene::read_json(&original[..])
        .unwrap()
        .write_json(&mut bytes)
        .unwrap();
    assert_eq!(saved, bytes, "the sample saves the same bytes");
    // The same as a save that never opened the graph.
    let (other, mut plain) = project();
    plain.command(Action::Save);
    assert_eq!(saved, std::fs::read(other.path().join(SCENE)).unwrap());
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

fn wait(seconds: f64) -> BtNode {
    BtNode::Wait { seconds }
}

fn sequence(children: Vec<BtNode>) -> BtNode {
    BtNode::Sequence { children }
}

/// The box named for the node now at `path`.
fn box_of(editor: &ComponentWorkspace, path: &str) -> String {
    let root = listed(editor).root;
    let indices = layout(&root)
        .into_iter()
        .find(|placed| placed.path == path)
        .unwrap_or_else(|| panic!("no node at {path}"))
        .indices;
    format!(
        "{} ({path})",
        node_label(node_at(&root, &indices).unwrap()).plain()
    )
}

impl Graph {
    fn center(&self, editor: &ComponentWorkspace, path: &str) -> Pos2 {
        self.at(&box_of(editor, path)).center()
    }

    /// An empty point of the canvas below the boxes.
    fn empty(&self) -> Pos2 {
        let canvas = self.at(Text::BtGraphTitle.plain());
        egui::pos2(canvas.center().x, canvas.bottom() - 12.0)
    }

    /// Drag the pin under `path` to empty space and choose `kind`.
    fn add(&mut self, editor: &mut ComponentWorkspace, path: &str, kind: Text) {
        let pin = Text::BtGraphAddChild
            .plain()
            .replace("{node}", &box_of(editor, path));
        let from = self.at(&pin).center();
        let to = self.empty();
        self.drag(editor, from, to);
        self.frame(editor, vec![]);
        // The menu's items come after the canvas's own names.
        let item = self
            .labels
            .iter()
            .rev()
            .find(|(label, _)| label == kind.plain())
            .unwrap_or_else(|| panic!("no {:?} in {:?}", kind.plain(), self.labels))
            .1
            .center();
        self.click(editor, item);
    }
}

/// Each graph edit: one Undo step and the list showing the same tree.
fn one_step(editor: &ComponentWorkspace, steps_before: usize, label: Text) {
    assert_eq!(
        steps(editor),
        steps_before + 1,
        "{:?} {:?}",
        editor.session.history_label(true),
        editor.behavior_tree_graph.refusal
    );
    assert_eq!(editor.session.history_label(true), Some(label.plain()));
    assert_eq!(
        listed(editor),
        tree(editor),
        "the Inspector's list draws the same tree"
    );
    assert!(editor.behavior_tree_graph.refusal.is_none());
}

#[test]
fn behavior_tree_graph_adds_moves_reorders_and_deletes_one_undo_step_each() {
    let (_folder, mut editor) = project();
    let mut graph = Graph::new(&mut editor);
    let sample = tree(&editor);
    let mut history = vec![sample.clone()];

    // Dragging the patrol Sequence's pin to empty space adds its last child.
    let start = steps(&editor);
    graph.add(&mut editor, "root.children[1]", Text::AiWait);
    one_step(&editor, start, Text::BtAddNode);
    let patrol = |editor: &ComponentWorkspace| {
        node_at(&tree(editor).root, &[1])
            .unwrap()
            .children()
            .unwrap()
            .to_vec()
    };
    assert_eq!(patrol(&editor).len(), 6);
    assert_eq!(patrol(&editor)[5], wait(1.0));
    // The new node is selected and its fields show.
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[1].children[5]")
    );
    history.push(tree(&editor));

    // Dropping the chase Sequence on the patrol Sequence moves it there,
    // with its children, as the last child; the selection follows it.
    let start = steps(&editor);
    let chase = node_at(&sample.root, &[0]).unwrap().clone();
    let from = graph.center(&editor, "root.children[0]");
    let to = graph.center(&editor, "root.children[1]");
    graph.drag(&mut editor, from, to);
    one_step(&editor, start, Text::BtGraphMoveNode);
    let root = tree(&editor).root;
    assert_eq!(root.children().unwrap().len(), 1);
    assert_eq!(
        node_at(&root, &[0, 6]),
        Some(&chase),
        "moved with its children"
    );
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[0].children[6]")
    );
    history.push(tree(&editor));

    // A node cannot move into its own child: refused with the reason.
    let start = steps(&editor);
    let from = graph.center(&editor, "root.children[0]");
    let to = graph.center(&editor, "root.children[0].children[6]");
    graph.drag(&mut editor, from, to);
    assert_eq!(steps(&editor), start, "refused");
    assert_eq!(
        editor.behavior_tree_graph.refusal.as_deref(),
        Some(Text::BtGraphIntoItself.plain())
    );
    assert_eq!(&tree(&editor), history.last().unwrap());

    // Dragging the first Wait right past the next Move To Tag reorders it.
    let start = steps(&editor);
    let first_wait = node_at(&tree(&editor).root, &[0, 1]).unwrap().clone();
    let from = graph.center(&editor, "root.children[0].children[1]");
    let past = graph.center(&editor, "root.children[0].children[2]") + egui::vec2(20.0, 0.0);
    graph.drag(&mut editor, from, past);
    one_step(&editor, start, Text::BtGraphMoveNode);
    let patrol_now = node_at(&tree(&editor).root, &[0])
        .unwrap()
        .children()
        .unwrap()
        .to_vec();
    assert_eq!(patrol_now[2], first_wait);
    assert!(matches!(patrol_now[1], BtNode::MoveToTag { .. }));
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[0].children[2]")
    );
    history.push(tree(&editor));

    // Delete removes the selected node and its children.
    let start = steps(&editor);
    let chase_box = graph.center(&editor, "root.children[0].children[6]");
    graph.click(&mut editor, chase_box);
    graph.frame(&mut editor, vec![key(egui::Key::Delete)]);
    graph.frame(&mut editor, vec![]);
    one_step(&editor, start, Text::BtRemoveNode);
    let root = tree(&editor).root;
    assert_eq!(node_at(&root, &[0]).unwrap().children().unwrap().len(), 6);
    let can_see = format!(
        "{} (root.children[0].children[6].children[0])",
        Text::BtCanSee.plain()
    );
    assert!(!graph.has(&can_see));
    history.push(tree(&editor));

    // The root stays.
    let start = steps(&editor);
    let top = graph.center(&editor, "root");
    graph.click(&mut editor, top);
    graph.frame(&mut editor, vec![key(egui::Key::Delete)]);
    graph.frame(&mut editor, vec![]);
    assert_eq!(steps(&editor), start);
    assert_eq!(
        editor.behavior_tree_graph.refusal.as_deref(),
        Some(Text::BtGraphRootStays.plain())
    );

    // Each was one step: Undo walks back through them in order.
    history.pop();
    for expected in history.iter().rev() {
        editor.command(Action::Undo);
        graph.frame(&mut editor, vec![]);
        assert_eq!(&tree(&editor), expected);
        assert_eq!(&listed(&editor), expected);
    }
}

/// The sample with the guard running `root`.
fn project_with(root: BtNode) -> (tempfile::TempDir, ComponentWorkspace) {
    let (folder, editor) = project();
    let path = folder.path().join(SCENE);
    drop(editor);
    let mut scene = ComponentScene::read_json(&std::fs::read(&path).unwrap()[..]).unwrap();
    for component in scene
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
    {
        if let Component::BehaviorTree(tree) = &mut component.kind {
            tree.root = root.clone();
        }
    }
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    editor.select(Some("guard".into()));
    (folder, editor)
}

#[test]
fn behavior_tree_graph_refuses_past_the_node_and_depth_limits() {
    // 256 nodes: a Sequence of 255 Waits. A 257th is refused.
    let (_folder, mut editor) = project_with(sequence(vec![wait(1.0); MAX_NODES - 1]));
    let mut graph = Graph::new(&mut editor);
    let start = steps(&editor);
    graph.add(&mut editor, "root", Text::AiWait);
    assert_eq!(steps(&editor), start);
    assert_eq!(
        editor.behavior_tree_graph.refusal.as_deref(),
        Some(Text::BtNodeLimit.plain())
    );
    assert_eq!(listed(&editor), tree(&editor));

    // 32 levels: a chain of Sequences from level 2 down to a Wait at 32,
    // and a Sequence beside it. Moving the chain into that Sequence would
    // put the Wait at level 33.
    let mut chain = wait(1.0);
    for _ in 0..30 {
        chain = sequence(vec![chain]);
    }
    let (_folder, mut editor) = project_with(sequence(vec![chain, sequence(vec![wait(2.0)])]));
    let mut graph = Graph::new(&mut editor);
    // The top two levels in view.
    editor.behavior_tree_graph.canvas.zoom = 1.0;
    editor.behavior_tree_graph.canvas.pan = egui::vec2(20.0, 20.0);
    graph.frame(&mut editor, vec![]);
    graph.frame(&mut editor, vec![]);
    let start = steps(&editor);
    let from = graph.center(&editor, "root.children[0]");
    let to = graph.center(&editor, "root.children[1]");
    graph.drag(&mut editor, from, to);
    assert_eq!(
        steps(&editor),
        start,
        "{from:?} {to:?} {:?}",
        list_order(&tree(&editor).root).last()
    );
    let refusal = editor
        .behavior_tree_graph
        .refusal
        .clone()
        .unwrap_or_default();
    assert!(refusal.contains("Nest at most 32 levels."), "{refusal}");
    assert_eq!(listed(&editor), tree(&editor));
}

#[test]
fn behavior_tree_graph_selection_follows_its_node_through_a_list_reorder() {
    let (_folder, mut editor) = project();
    let mut graph = Graph::new(&mut editor);
    let edit = |editor: &mut ComponentWorkspace, apply: &dyn Fn(&mut Vec<BtNode>)| {
        let draft = editor.draft.as_mut().unwrap();
        for component in &mut draft.components {
            if let Component::BehaviorTree(tree) = &mut component.kind {
                apply(tree.root.children_mut().unwrap()[1].children_mut().unwrap());
            }
        }
    };
    // Make the two Waits differ, then select the second.
    edit(&mut editor, &|patrol| patrol[3] = wait(3.0));
    graph.frame(&mut editor, vec![]);
    let second_wait = graph.center(&editor, "root.children[1].children[3]");
    graph.click(&mut editor, second_wait);
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[1].children[3]")
    );
    // Another edit, as the Inspector's list makes it, swaps it up: the
    // selection follows the node, not the path.
    edit(&mut editor, &|patrol| patrol.swap(1, 3));
    graph.frame(&mut editor, vec![]);
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[1].children[1]")
    );
    edit(&mut editor, &|patrol| patrol.swap(1, 3));
    graph.frame(&mut editor, vec![]);
    assert_eq!(
        editor.behavior_tree_graph.drawn.fields.as_deref(),
        Some("root.children[1].children[3]")
    );
}

#[test]
fn behavior_tree_graph_lights_the_running_node_from_the_snapshot() {
    let (_folder, mut editor) = project();
    let mut graph = Graph::new(&mut editor);
    assert_eq!(editor.behavior_tree_graph.drawn.lit, None);
    let running = |path: &str| BehaviorTreeSnapshot {
        spots: vec![],
        running: Some(path.to_owned()),
        blackboard: Vec::new(),
    };
    editor.behavior_tree_graph.live = Some(running("root.children[1].children[2]"));
    graph.frame(&mut editor, vec![]);
    let drawn = &editor.behavior_tree_graph.drawn;
    assert_eq!(drawn.lit.as_deref(), Some("root.children[1].children[2]"));
    assert_eq!(
        drawn.marked,
        ["root", "root.children[1]", "root.children[1].children[2]"]
    );
    // The lit box follows the snapshot as it changes.
    editor.behavior_tree_graph.live = Some(running("root.children[0].children[1]"));
    graph.frame(&mut editor, vec![]);
    let drawn = &editor.behavior_tree_graph.drawn;
    assert_eq!(drawn.lit.as_deref(), Some("root.children[0].children[1]"));
    assert_eq!(
        drawn.marked,
        ["root", "root.children[0]", "root.children[0].children[1]"]
    );
    editor.behavior_tree_graph.live = Some(BehaviorTreeSnapshot {
        spots: vec![],
        running: None,
        blackboard: Vec::new(),
    });
    graph.frame(&mut editor, vec![]);
    assert_eq!(editor.behavior_tree_graph.drawn.lit, None);
    assert!(editor.behavior_tree_graph.drawn.marked.is_empty());
}

/// The whole editor, with its accessible names.
struct Window {
    ctx: egui::Context,
    time: f64,
}

impl Window {
    fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::editor_theme::configure(&ctx);
        Self { ctx, time: 0.0 }
    }

    fn frame(
        &mut self,
        editor: &mut ComponentWorkspace,
        events: Vec<egui::Event>,
    ) -> Vec<(String, Rect)> {
        self.time += 1.0 / 60.0;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1600.0, 2400.0))),
                time: Some(self.time),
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
    }

    fn click(&mut self, editor: &mut ComponentWorkspace, at: Pos2) {
        self.frame(editor, vec![egui::Event::PointerMoved(at)]);
        self.frame(editor, vec![press(at, true, egui::Modifiers::NONE)]);
        self.frame(editor, vec![press(at, false, egui::Modifiers::NONE)]);
        for _ in 0..2 {
            self.frame(editor, vec![]);
        }
    }
}

#[test]
fn behavior_tree_graph_opens_from_the_card_and_stays_in_step_with_the_list() {
    let (_folder, mut editor) = project();
    let mut window = Window::new();
    editor.show_pane(Pane::Inspector, false);
    for _ in 0..3 {
        window.frame(&mut editor, vec![]);
    }
    let labels = window.frame(&mut editor, vec![]);
    let title = Text::BtGraphTitle.plain();
    assert!(!labels.iter().any(|(label, _)| label == title));
    // Edit Graph… on the Behavior Tree card opens the pane on its tree.
    let at = named(&labels, Text::BtEditGraph.plain()).center();
    window.click(&mut editor, at);
    let labels = window.frame(&mut editor, vec![]);
    named(&labels, title);
    named(&labels, &box_of(&editor, "root.children[1]"));
    // The list's Add Node adds a box to the graph in the same step.
    editor.show_pane(Pane::Inspector, false);
    for _ in 0..2 {
        window.frame(&mut editor, vec![]);
    }
    let start = steps(&editor);
    let labels = window.frame(&mut editor, vec![]);
    // The card has an Add Node for each Selector and Sequence, the labels
    // come in no fixed order, and the lowest button can sit below the
    // window's edge: take the highest one, which is always in view.
    let add = labels
        .iter()
        .filter(|(label, _)| label == Text::BtAddNode.plain())
        .map(|(_, rect)| rect.center())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap();
    window.click(&mut editor, add);
    assert_eq!(steps(&editor), start + 1);
    editor.show_pane(Pane::BehaviorTree, false);
    for _ in 0..2 {
        window.frame(&mut editor, vec![]);
    }
    let labels = window.frame(&mut editor, vec![]);
    let names: Vec<_> = labels.iter().map(|(label, _)| label.clone()).collect();
    let root = tree(&editor).root;
    assert_eq!(list_order(&root).len(), 11);
    for name in list_order(&root) {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
}

#[test]
fn behavior_tree_graph_lights_the_node_play_is_running() {
    let root: BtNode = serde_json::from_value(serde_json::json!(
        {"type":"sequence","children":[
            {"type":"wait","seconds":0.0},
            {"type":"wait","seconds":600.0}
        ]}
    ))
    .unwrap();
    let (_folder, mut editor) = project_with(root);
    let mut window = Window::new();
    editor.open_behavior_tree_graph();
    window.frame(&mut editor, vec![]);
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    loop {
        window.frame(&mut editor, vec![]);
        let running = editor
            .live_inspector_frame()
            .and_then(|frame| frame.behavior_tree_state("guard-tree"))
            .and_then(|state| state.running.clone());
        if running.is_some() && editor.behavior_tree_graph.drawn.lit.is_some() {
            assert_eq!(running.as_deref(), Some("root.children[1]"));
            assert_eq!(
                editor.behavior_tree_graph.drawn.lit.as_deref(),
                Some("root.children[1]")
            );
            assert_eq!(
                editor.behavior_tree_graph.drawn.marked,
                ["root", "root.children[1]"]
            );
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    editor.command(Action::Play);
    window.frame(&mut editor, vec![]);
}

#[test]
fn sense_nodes_say_what_they_do_in_one_line() {
    for (node, expected) in [
        (
            serde_json::json!({"type": "can_see", "tag": "visitor", "distance": 8.0}),
            "visitor within 8",
        ),
        (
            serde_json::json!({"type": "can_see", "tag": "visitor", "distance": 8.0,
                "angle": 90.0, "eye_height": 1.5, "store": "target"}),
            "visitor within 8, 90° → target",
        ),
        (serde_json::json!({"type": "heard_noise"}), "any noise, 5 s"),
        (
            serde_json::json!({"type": "heard_noise", "tag": "glass", "memory": 2.5,
                "store": "heard"}),
            "glass, 2.5 s → heard",
        ),
        (
            serde_json::json!({"type": "find_spot", "store": "cover", "radius": 7.5,
                "rules": [{"type": "agent_distance"}, {"type": "hidden_from", "tag": "a"}]}),
            "2 rules within 7.5 → cover",
        ),
        (
            serde_json::json!({"type": "find_spot", "store": "cover",
                "rules": [{"type": "agent_distance"}]}),
            "1 rule within 10 → cover",
        ),
    ] {
        let node: BtNode = serde_json::from_value(node).unwrap();
        assert_eq!(summary(&node), expected);
    }
}
