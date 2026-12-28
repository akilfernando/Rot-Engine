//! Window → Behavior Tree: the inspected object's Behavior Tree as a graph
//! on the shared canvas. The root is at the top and each node's children
//! sit below it, left to right in the order they run.
//!
//! Boxes are placed from the tree every frame; no position is saved, so a
//! scene opened in the graph saves the same bytes. A box is dragged only to
//! move it: onto a Selector or Sequence to make it that node's last child,
//! or left or right past a sibling to reorder. The pin under a Selector or
//! Sequence, dragged to empty space, opens the add menu.
//!
//! The graph edits the same object draft as the Inspector's list and commits
//! it the same way, so each edit is one scene Undo step and the list shows it
//! at once. Nodes have no IDs; the selection is kept as a path with the node
//! it named, and follows that node through edits. In Play the graph is read
//! only and the running node's box is lit, with the path to it marked.
use super::component_dock::Pane;
use super::ComponentWorkspace;
use crate::scene_editor::component_ai_controller::Tags;
use crate::scene_editor::component_behavior_tree::{self as card, node_label, Context};
use crate::scene_editor::graph_canvas::{self, Canvas, Event, Hit, Source};
use crate::{editor_theme, strings::Text, ui_kit, ui_kit::tokens::*};
use eframe::egui::{self, Pos2, Rect, Vec2};
use rot_behavior::BehaviorTreeSnapshot;
use rot_scene::behavior_tree::{
    BehaviorTree, BlackboardValue, BtNode, FULL_ANGLE, MAX_DEPTH, MAX_NODES,
};
use rot_scene::component_scene::Component;

/// A node's box, in graph units.
const BOX: Vec2 = egui::vec2(176.0, 52.0);
/// The width each leaf takes, and the height of each level.
const SLOT: f32 = 196.0;
const ROW: f32 = 104.0;
const SIDE_WIDTH: f32 = 300.0;

/// One node's place in the drawn tree.
#[derive(Clone, Debug)]
pub(in crate::scene_editor) struct Placed {
    /// Child indices from the root; empty for the root.
    pub(in crate::scene_editor) indices: Vec<usize>,
    /// The path the scene and Play name it by, such as `root.children[0]`.
    pub(in crate::scene_editor) path: String,
    pub(in crate::scene_editor) rect: Rect,
    /// The box of its parent, by place in this list.
    pub(in crate::scene_editor) parent: Option<usize>,
    pub(in crate::scene_editor) composite: bool,
}

/// The tree's boxes in walk order (a node, then its children in order).
/// Leaves take one slot each from the left; a parent is centred over its
/// first and last child.
pub(in crate::scene_editor) fn layout(root: &BtNode) -> Vec<Placed> {
    fn place(
        node: &BtNode,
        indices: Vec<usize>,
        parent: Option<usize>,
        leaves: &mut f32,
        placed: &mut Vec<Placed>,
    ) -> f32 {
        let me = placed.len();
        let depth = indices.len();
        placed.push(Placed {
            path: path_text(&indices),
            indices,
            rect: Rect::NOTHING,
            parent,
            composite: node.children().is_some(),
        });
        let children = node.children().unwrap_or_default();
        let x = if children.is_empty() {
            let x = *leaves * SLOT;
            *leaves += 1.0;
            x
        } else {
            let mut first = None;
            let mut last = 0.0;
            for (index, child) in children.iter().enumerate() {
                let mut indices = placed[me].indices.clone();
                indices.push(index);
                last = place(child, indices, Some(me), leaves, placed);
                first.get_or_insert(last);
            }
            (first.unwrap_or(last) + last) * 0.5
        };
        placed[me].rect = Rect::from_center_size(egui::pos2(x, depth as f32 * ROW), BOX);
        x
    }
    let mut placed = Vec::new();
    place(root, Vec::new(), None, &mut 0.0, &mut placed);
    placed
}

/// `root.children[1].children[0]` for `[1, 0]`.
pub(in crate::scene_editor) fn path_text(indices: &[usize]) -> String {
    let mut path = String::from("root");
    for index in indices {
        path.push_str(&format!(".children[{index}]"));
    }
    path
}

/// The node at `indices`.
pub(in crate::scene_editor) fn node_at<'a>(
    root: &'a BtNode,
    indices: &[usize],
) -> Option<&'a BtNode> {
    indices
        .iter()
        .try_fold(root, |node, &index| node.children()?.get(index))
}

fn node_at_mut<'a>(root: &'a mut BtNode, indices: &[usize]) -> Option<&'a mut BtNode> {
    indices
        .iter()
        .try_fold(root, |node, &index| node.children_mut()?.get_mut(index))
}

/// Move the node at `from`, with its children, into the Selector or
/// Sequence at `to` at child `at` (the end when `None`). Returns the tree
/// and the node's new place, or `None` when `to` is `from` or inside it.
pub(in crate::scene_editor) fn move_node(
    root: &BtNode,
    from: &[usize],
    to: &[usize],
    at: Option<usize>,
) -> Option<(BtNode, Vec<usize>)> {
    let (&last, parent) = from.split_last()?;
    if to.starts_with(from) {
        return None;
    }
    let mut root = root.clone();
    let node = node_at_mut(&mut root, parent)?.children_mut()?.remove(last);
    // Taking the node out shifts its later siblings, and their subtrees,
    // one place to the left.
    let mut target = to.to_vec();
    if target.len() > parent.len() && target.starts_with(parent) && target[parent.len()] > last {
        target[parent.len()] -= 1;
    }
    let children = node_at_mut(&mut root, &target)?.children_mut()?;
    let index = at.unwrap_or(children.len()).min(children.len());
    children.insert(index, node);
    target.push(index);
    Some((root, target))
}

/// The one line under a box's kind.
pub(in crate::scene_editor) fn summary(node: &BtNode) -> String {
    let number = |value: f64| {
        let text = format!("{value:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let within = |tag: &str, distance: f64| {
        Text::BtGraphWithin
            .plain()
            .replace("{tag}", tag)
            .replace("{distance}", &number(distance))
    };
    match node {
        BtNode::Selector { children } | BtNode::Sequence { children } => match children.len() {
            1 => Text::BtGraphOneChild.plain().to_owned(),
            count => Text::BtGraphChildren
                .plain()
                .replace("{count}", &count.to_string()),
        },
        BtNode::TargetWithin { tag, distance } => within(tag, *distance),
        BtNode::CanSee {
            tag,
            distance,
            angle,
            store,
            ..
        } => {
            // A cone is named after the distance; all round is not.
            let cone = if *angle < FULL_ANGLE {
                Text::BtGraphCone
                    .plain()
                    .replace("{angle}", &number(*angle))
            } else {
                String::new()
            };
            let stored = store
                .as_ref()
                .map_or_else(String::new, |key| format!(" → {key}"));
            format!("{}{cone}{stored}", within(tag, *distance))
        }
        BtNode::HeardNoise { tag, memory, store } => {
            let noise = tag.as_deref().unwrap_or(Text::BtGraphAnyNoise.plain());
            let stored = store
                .as_ref()
                .map_or_else(String::new, |key| format!(" → {key}"));
            format!(
                "{noise}, {}{stored}",
                Text::BtGraphSeconds
                    .plain()
                    .replace("{seconds}", &number(*memory))
            )
        }
        BtNode::BlackboardIsSet { key } | BtNode::MoveTo { key } => key.clone(),
        BtNode::MoveToTag { tag } => tag.clone(),
        BtNode::FindSpot {
            store,
            radius,
            rules,
            ..
        } => {
            let rules = match rules.len() {
                1 => Text::BtGraphOneRule.plain().to_owned(),
                count => Text::BtGraphRules
                    .plain()
                    .replace("{count}", &count.to_string()),
            };
            Text::BtGraphSpot
                .plain()
                .replace("{rules}", &rules)
                .replace("{radius}", &number(*radius))
                .replace("{key}", store)
        }
        BtNode::Wait { seconds } => Text::BtGraphSeconds
            .plain()
            .replace("{seconds}", &number(*seconds)),
        BtNode::SetBlackboard { key, value } => match value {
            Some(value) => format!("{key} = {}", value_text(value)),
            None => Text::BtGraphClear.plain().replace("{key}", key),
        },
        BtNode::ScriptTask { function } | BtNode::ScriptCheck { function } => function.clone(),
    }
}

fn value_text(value: &BlackboardValue) -> String {
    card::show(value)
}

/// A box's accessible name: its kind and path, as Play Values names it.
fn box_name(node: &BtNode, path: &str) -> String {
    format!("{} ({path})", node_label(node).plain())
}

/// What dropping the dragged box where it is now would do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Landing {
    /// Make it the last child of this box.
    Into(usize),
    /// Put it at this place among its siblings.
    Reorder(usize),
    /// Refused: this box is inside the dragged one.
    IntoItself(usize),
    Nothing,
}

/// Where box `dragged` lands when moved `by` graph units.
fn drop_target(placed: &[Placed], dragged: usize, by: Vec2) -> Landing {
    let me = &placed[dragged];
    if me.parent.is_none() || by == Vec2::ZERO {
        return Landing::Nothing;
    }
    let center = me.rect.center() + by;
    // Over a Selector or Sequence, or over its own subtree; a drop on any
    // other box places the node among its siblings.
    if let Some(target) = placed.iter().enumerate().position(|(index, other)| {
        index != dragged
            && (other.composite || other.indices.starts_with(&me.indices))
            && other.rect.contains(center)
    }) {
        return if placed[target].indices.starts_with(&me.indices) {
            Landing::IntoItself(target)
        } else {
            Landing::Into(target)
        };
    }
    if (center.y - me.rect.center().y).abs() > ROW * 0.5 {
        return Landing::Nothing;
    }
    let place = placed
        .iter()
        .enumerate()
        .filter(|(index, other)| *index != dragged && other.parent == me.parent)
        .filter(|(_, other)| other.rect.center().x < center.x)
        .count();
    if Some(&place) == me.indices.last() {
        Landing::Nothing
    } else {
        Landing::Reorder(place)
    }
}

#[derive(Default)]
pub(in crate::scene_editor) struct BehaviorTreeGraph {
    canvas: Canvas,
    /// The selected node: its path and the node as it was, so the selection
    /// can find it again after an edit moves it.
    selected: Option<(Vec<usize>, BtNode)>,
    /// The add menu: the Selector or Sequence it adds to and where it
    /// opened, in screen points.
    adding: Option<(Vec<usize>, Pos2)>,
    /// What the last edit was refused for.
    refusal: Option<String>,
    /// What the last frame showed, for tests.
    #[cfg(test)]
    pub(in crate::scene_editor) drawn: Drawn,
    /// Stands in for the Play frame's snapshot in tests.
    #[cfg(test)]
    pub(in crate::scene_editor) live: Option<BehaviorTreeSnapshot>,
}

#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(in crate::scene_editor) struct Drawn {
    /// Each box's accessible name and its summary, in walk order.
    pub(in crate::scene_editor) boxes: Vec<(String, String)>,
    /// The path whose fields are beside the graph.
    pub(in crate::scene_editor) fields: Option<String>,
    /// The path of the box lit as running.
    pub(in crate::scene_editor) lit: Option<String>,
    /// The boxes on the way from the root to it.
    pub(in crate::scene_editor) marked: Vec<String>,
}

/// One edit's Undo label and the tree after it, with where the selection
/// goes.
struct Edit {
    label: Option<Text>,
    root: BtNode,
    select: Option<Vec<usize>>,
}

/// What the canvas and the side need to know about the tree.
struct Shown<'a> {
    tree: &'a BehaviorTree,
    context: Context<'a>,
    editable: bool,
    live: Option<&'a BehaviorTreeSnapshot>,
}

impl Shown<'_> {
    fn count(&self) -> usize {
        let mut count = 0;
        self.tree.root.walk("root", 1, &mut |_, _, _| count += 1);
        count
    }

    /// Add a node of kind `choice` as the last child of `parent`.
    fn add(&self, parent: &[usize], choice: Text) -> Result<Edit, String> {
        if self.count() >= MAX_NODES || parent.len() + 2 > MAX_DEPTH {
            return Err(Text::BtNodeLimit.plain().to_owned());
        }
        let mut root = self.tree.root.clone();
        let children = node_at_mut(&mut root, parent)
            .and_then(BtNode::children_mut)
            .ok_or_else(|| Text::BtNodeLimit.plain().to_owned())?;
        children.push(card::new_node(choice, &self.context));
        let mut select = parent.to_vec();
        select.push(children.len() - 1);
        Ok(Edit {
            label: Some(Text::BtAddNode),
            root,
            select: Some(select),
        })
    }

    /// Remove the node at `indices` and its children.
    fn remove(&self, indices: &[usize]) -> Result<Edit, String> {
        let Some((&last, parent)) = indices.split_last() else {
            return Err(Text::BtGraphRootStays.plain().to_owned());
        };
        let mut root = self.tree.root.clone();
        if let Some(children) = node_at_mut(&mut root, parent).and_then(BtNode::children_mut) {
            children.remove(last);
        }
        Ok(Edit {
            label: Some(Text::BtRemoveNode),
            root,
            select: Some(parent.to_vec()),
        })
    }
}

impl BehaviorTreeGraph {
    /// Find the selected node in `root`: where it was if it is still there,
    /// else the one place an identical node is, else a node of the same
    /// kind where it was.
    fn follow(&mut self, root: &BtNode) {
        let Some((indices, node)) = &self.selected else {
            return;
        };
        let at = node_at(root, indices);
        if at == Some(node) {
            return;
        }
        let mut found = Vec::new();
        for placed in layout(root) {
            if node_at(root, &placed.indices) == Some(node) {
                found.push(placed.indices);
            }
        }
        let same_kind =
            at.is_some_and(|at| std::mem::discriminant(at) == std::mem::discriminant(node));
        let indices = match (found.len(), same_kind) {
            (1, _) => found.pop(),
            (_, true) => Some(indices.clone()),
            _ => None,
        };
        self.select(root, indices);
    }

    fn select(&mut self, root: &BtNode, indices: Option<Vec<usize>>) {
        self.selected = indices.and_then(|indices| {
            let node = node_at(root, &indices)?.clone();
            Some((indices, node))
        });
    }
}

impl ComponentWorkspace {
    /// Show the Behavior Tree pane on the inspected object's tree.
    pub(in crate::scene_editor) fn open_behavior_tree_graph(&mut self) {
        self.behavior_tree_graph = BehaviorTreeGraph::default();
        self.show_pane(Pane::BehaviorTree, true);
    }

    pub(in crate::scene_editor) fn behavior_tree_graph_pane(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) {
        #[cfg(test)]
        {
            self.behavior_tree_graph.drawn = Drawn::default();
        }
        let found = self.draft.as_ref().and_then(|draft| {
            draft
                .components
                .iter()
                .enumerate()
                .find_map(|(index, component)| match &component.kind {
                    Component::BehaviorTree(tree) => {
                        Some((index, tree.clone(), component.id.clone(), draft.id.clone()))
                    }
                    _ => None,
                })
        });
        let Some((index, tree, component_id, owner)) = found else {
            ui_kit::empty_state(ui, Text::BtGraphNoTree.plain(), None);
            return;
        };
        let playing = self.runtime.in_play_mode();
        let editable = !blocked && !playing;
        let live = self.behavior_tree_graph_live(&component_id, playing);
        self.behavior_tree_graph.follow(&tree.root);

        if ui_kit::button(ui, Text::BtGraphFrameAll.plain())
            .on_hover_text(Text::BtGraphFrameAllTip.plain())
            .clicked()
        {
            self.behavior_tree_graph.canvas.fit = true;
        }
        let height = ui.available_height().max(200.0);
        let wide = ui.available_width() >= SIDE_WIDTH * 2.0;
        let canvas_size = if wide {
            egui::vec2(ui.available_width() - SIDE_WIDTH - SPACE_M, height)
        } else {
            egui::vec2(ui.available_width(), height * 0.6)
        };
        let objects = self.session.scene().objects.clone();
        let layers = self.physics_settings.clone();
        let tags = Tags {
            objects: &objects,
            owner: &owner,
        };
        let mut shown = Shown {
            tree: &tree,
            context: Context {
                tags: &tags,
                keys: &tree.blackboard,
                room: true,
                layers: &layers,
            },
            editable,
            live: live.as_ref(),
        };
        shown.context.room = shown.count() < MAX_NODES;
        let mut edit = None;
        let mut side_edit = None;
        {
            let graph = &mut self.behavior_tree_graph;
            if wide {
                ui.horizontal_top(|ui| {
                    edit = graph.canvas_ui(ui, canvas_size, &shown);
                    ui.allocate_ui_with_layout(
                        egui::vec2(SIDE_WIDTH, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(SIDE_WIDTH);
                            side_edit = graph.side_ui(ui, &shown);
                        },
                    );
                });
            } else {
                edit = graph.canvas_ui(ui, canvas_size, &shown);
                side_edit = graph.side_ui(ui, &shown);
            }
        }
        if let Some(refusal) = &self.behavior_tree_graph.refusal {
            let refusal = refusal.clone();
            ui_kit::status_warning(ui, &refusal);
        } else if let Some(error) = &self.inspector_error {
            let error = error.clone();
            ui_kit::status_warning(ui, &error);
        }
        let edit = match edit.or(side_edit) {
            Some(Ok(edit)) => edit,
            Some(Err(refusal)) => {
                self.behavior_tree_graph.refusal = Some(refusal);
                return;
            }
            None => return,
        };
        if !editable || edit.root == tree.root {
            return;
        }
        let candidate = BehaviorTree {
            blackboard: tree.blackboard.clone(),
            root: edit.root,
        };
        // The scene's own check, so a limit is refused with its message
        // before anything is committed.
        if let Err(error) = candidate.validate() {
            self.behavior_tree_graph.refusal = Some(error.to_string());
            return;
        }
        self.behavior_tree_graph.refusal = None;
        self.behavior_tree_graph
            .select(&candidate.root, edit.select);
        let Some(Component::BehaviorTree(target)) = self
            .draft
            .as_mut()
            .and_then(|draft| draft.components.get_mut(index))
            .map(|component| &mut component.kind)
        else {
            return;
        };
        *target = candidate;
        self.commit_inspector(ui, edit.label);
    }

    /// The running tree's snapshot from the Play frame.
    fn behavior_tree_graph_live(
        &self,
        component_id: &str,
        playing: bool,
    ) -> Option<BehaviorTreeSnapshot> {
        #[cfg(test)]
        if let Some(live) = &self.behavior_tree_graph.live {
            return Some(live.clone());
        }
        if !playing {
            return None;
        }
        self.live_inspector_frame()?
            .behavior_tree_state(component_id)
            .cloned()
    }
}

impl BehaviorTreeGraph {
    /// The canvas: boxes, their links and the gestures on them.
    fn canvas_ui(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        shown: &Shown<'_>,
    ) -> Option<Result<Edit, String>> {
        let root = &shown.tree.root;
        let placed = layout(root);
        let selected = self
            .selected
            .as_ref()
            .and_then(|(indices, _)| placed.iter().position(|p| p.indices == *indices));
        self.canvas.select_only(selected);
        let scene = scene(root, &placed);
        let (rect, response, events) =
            self.canvas
                .begin(ui, size, &scene, Text::BtGraphTitle.plain());
        // One node is selected at a time, and links are not selectable.
        if self.canvas.link.is_some() {
            self.canvas.select_link(None);
        }
        let chosen = self.canvas.selected;
        self.canvas.select_only(chosen);
        self.select(root, chosen.map(|index| placed[index].indices.clone()));
        let mut edit = None;
        for event in events {
            if !shown.editable {
                continue;
            }
            match event {
                Event::MoveEnd(by) => {
                    let Some(dragged) = chosen else {
                        continue;
                    };
                    let from = &placed[dragged].indices;
                    let parent = &from[..from.len().saturating_sub(1)];
                    edit = match drop_target(&placed, dragged, by) {
                        Landing::Into(target) => {
                            move_node(root, from, &placed[target].indices, None)
                                .map(|(root, select)| Edit {
                                    label: Some(Text::BtGraphMoveNode),
                                    root,
                                    select: Some(select),
                                })
                                .map(Ok)
                        }
                        Landing::Reorder(place) => move_node(root, from, parent, Some(place))
                            .map(|(root, select)| Edit {
                                label: Some(Text::BtGraphMoveNode),
                                root,
                                select: Some(select),
                            })
                            .map(Ok),
                        Landing::IntoItself(_) => Some(Err(Text::BtGraphIntoItself.plain().into())),
                        Landing::Nothing => edit,
                    };
                }
                Event::Connect {
                    from: Source::Pin(pin),
                    at,
                    over: None,
                } => {
                    let parent = placed[scene.pins[pin].node].indices.clone();
                    self.adding = Some((parent, at));
                }
                Event::Delete => {
                    if let Some(index) = chosen {
                        edit = Some(shown.remove(&placed[index].indices));
                    }
                }
                _ => {}
            }
        }
        if shown.editable {
            let target = self.canvas.context_target();
            response.context_menu(|ui| {
                if let Some(chosen) = self.menu(ui, shown, &placed, target) {
                    edit = Some(chosen);
                }
            });
            if let Some(chosen) = self.add_menu(ui, shown) {
                edit = Some(chosen);
            }
        } else {
            self.adding = None;
        }
        self.paint(ui, rect, shown, &placed, &scene);
        self.canvas.finish(ui, rect, &scene);
        #[cfg(test)]
        {
            self.drawn.boxes = placed
                .iter()
                .map(|placed| {
                    let node = node_at(root, &placed.indices).expect("placed node");
                    (box_name(node, &placed.path), summary(node))
                })
                .collect();
        }
        edit
    }

    /// The right-click menu on a box: Add Node on a Selector or Sequence,
    /// and Delete on any node but the root.
    fn menu(
        &mut self,
        ui: &mut egui::Ui,
        shown: &Shown<'_>,
        placed: &[Placed],
        target: Option<Hit>,
    ) -> Option<Result<Edit, String>> {
        let Some(Hit::Node(index)) = target else {
            ui.close();
            return None;
        };
        let item = &placed[index];
        let mut edit = None;
        if item.composite {
            ui.menu_button(Text::BtAddNode.plain(), |ui| {
                for choice in card::node_options(&shown.context) {
                    if ui
                        .button(choice.plain())
                        .on_hover_text(Text::BtGraphAddTip.plain())
                        .clicked()
                    {
                        edit = Some(shown.add(&item.indices, choice));
                        ui.close();
                    }
                }
            });
        }
        if ui
            .add_enabled(
                item.parent.is_some(),
                egui::Button::new(Text::AnimatorGraphDelete.plain()),
            )
            .on_hover_text(Text::BtGraphDeleteTip.plain())
            .on_disabled_hover_text(Text::BtGraphRootStays.plain())
            .clicked()
        {
            edit = Some(shown.remove(&item.indices));
            ui.close();
        }
        edit
    }

    /// The menu a pin dragged to empty space opens: one item a kind. Escape
    /// or a click elsewhere closes it.
    fn add_menu(&mut self, ui: &mut egui::Ui, shown: &Shown<'_>) -> Option<Result<Edit, String>> {
        let (parent, at) = self.adding.clone()?;
        let mut edit = None;
        let area = egui::Area::new(ui.make_persistent_id("behavior_tree_graph_add"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(160.0);
                    ui_kit::section_title(ui, Text::BtAddNode.plain());
                    for choice in card::node_options(&shown.context) {
                        if ui
                            .button(choice.plain())
                            .on_hover_text(Text::BtGraphAddTip.plain())
                            .clicked()
                        {
                            edit = Some(shown.add(&parent, choice));
                        }
                    }
                });
            });
        let (escape, pressed) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input
                    .pointer
                    .press_origin()
                    .filter(|_| input.pointer.any_pressed()),
            )
        });
        let outside = pressed.is_some_and(|at| !area.response.rect.contains(at));
        if edit.is_some() || escape || outside {
            self.adding = None;
        }
        edit
    }

    fn paint(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        shown: &Shown<'_>,
        placed: &[Placed],
        scene: &graph_canvas::Scene,
    ) {
        let painter = ui.painter_at(rect);
        let colors = editor_theme::colors(ui);
        let view = self.canvas.view(rect);
        let root = &shown.tree.root;
        // The running node and the boxes on the way to it.
        let lit = shown
            .live
            .and_then(|live| live.running.as_deref())
            .and_then(|path| placed.iter().position(|placed| placed.path == path));
        let mut marked = vec![false; placed.len()];
        let mut at = lit;
        while let Some(index) = at {
            marked[index] = true;
            at = placed[index].parent;
        }
        #[cfg(test)]
        {
            self.drawn.lit = lit.map(|index| placed[index].path.clone());
            self.drawn.marked = placed
                .iter()
                .zip(&marked)
                .filter(|(_, marked)| **marked)
                .map(|(placed, _)| placed.path.clone())
                .collect();
        }
        // While a box is dragged it follows the pointer and the place it
        // would land is outlined.
        let dragged = self.canvas.moving().zip(self.canvas.selected);
        let landing = dragged.map(|(by, index)| drop_target(placed, index, by));
        let mut links = scene.links.iter();
        for (index, item) in placed.iter().enumerate() {
            if item.parent.is_none() {
                continue;
            }
            let Some(link) = links.next() else {
                break;
            };
            let graph_canvas::Path::Line(start, end) = link.path else {
                continue;
            };
            let stroke = if marked[index] {
                egui::Stroke::new(3.0, colors.success)
            } else {
                egui::Stroke::new(1.5, colors.secondary)
            };
            painter.line_segment([view.point(start), view.point(end)], stroke);
        }
        let zoom = self.canvas.zoom;
        let font = |size: f32| egui::FontId::proportional((size * zoom).max(6.0));
        let mut order: Vec<usize> = (0..placed.len()).collect();
        // The dragged box is painted last, over the others.
        if let Some((_, index)) = dragged {
            order.retain(|&other| other != index);
            order.push(index);
        }
        for index in order {
            let item = &placed[index];
            let mut bounds = view.rect(item.rect);
            if let Some((by, _)) = dragged.filter(|(_, dragged)| *dragged == index) {
                if item.parent.is_some() {
                    bounds = bounds.translate(by * zoom);
                }
            }
            if !bounds.intersects(rect) {
                continue;
            }
            let node = node_at(root, &item.indices).expect("placed node");
            let border = match landing {
                Some(Landing::Into(target)) if target == index => {
                    egui::Stroke::new(3.0, colors.accent)
                }
                Some(Landing::IntoItself(target)) if target == index => {
                    egui::Stroke::new(3.0, colors.error)
                }
                _ if self.canvas.is_selected(index) => egui::Stroke::new(2.0, colors.accent),
                _ if Some(index) == lit => egui::Stroke::new(3.0, colors.success),
                _ if marked[index] => egui::Stroke::new(1.5, colors.success),
                _ => egui::Stroke::new(1.0, colors.control_border),
            };
            let fill = if Some(index) == lit {
                colors.success.gamma_multiply(0.25)
            } else if item.composite {
                colors.surface
            } else {
                colors.raised
            };
            painter.rect(
                bounds,
                RADIUS_CONTROL,
                fill,
                border,
                egui::StrokeKind::Inside,
            );
            painter.text(
                bounds.min + view.scaled(SPACE_S, SPACE_S),
                egui::Align2::LEFT_TOP,
                node_label(node).plain(),
                font(TEXT_BODY),
                colors.text,
            );
            painter.text(
                bounds.left_bottom() + view.scaled(SPACE_S, -SPACE_S),
                egui::Align2::LEFT_BOTTOM,
                truncate(&summary(node), 26),
                font(TEXT_SMALL),
                colors.secondary,
            );
        }
        // A reorder shows as a line where the box would go.
        if let (Some(Landing::Reorder(place)), Some((_, index))) = (landing, dragged) {
            let siblings: Vec<_> = placed
                .iter()
                .enumerate()
                .filter(|(other, item)| *other != index && item.parent == placed[index].parent)
                .map(|(_, item)| item.rect)
                .collect();
            let x = match (
                place.checked_sub(1).and_then(|i| siblings.get(i)),
                siblings.get(place),
            ) {
                (Some(left), Some(right)) => (left.right() + right.left()) * 0.5,
                (Some(left), None) => left.right() + (SLOT - BOX.x) * 0.5,
                (None, Some(right)) => right.left() - (SLOT - BOX.x) * 0.5,
                (None, None) => placed[index].rect.center().x,
            };
            let y = placed[index].rect.y_range();
            painter.line_segment(
                [
                    view.point(egui::pos2(x, y.min)),
                    view.point(egui::pos2(x, y.max)),
                ],
                egui::Stroke::new(2.0, colors.accent),
            );
        }
        for pin in &scene.pins {
            painter.circle_filled(
                view.point(pin.at),
                (SPACE_XS * zoom).max(2.0),
                colors.secondary,
            );
        }
        if let (Some(Source::Pin(pin)), Some(pointer)) = (
            self.canvas.pending_wire(),
            ui.input(|input| input.pointer.interact_pos()),
        ) {
            if let Some(pin) = scene.pins.get(pin) {
                painter.line_segment(
                    [view.point(pin.at), pointer],
                    egui::Stroke::new(2.0, colors.accent),
                );
            }
        }
    }

    /// The selected node's fields with the Inspector's controls, and Add
    /// Node and Remove Node for the keyboard.
    fn side_ui(&mut self, ui: &mut egui::Ui, shown: &Shown<'_>) -> Option<Result<Edit, String>> {
        ui.push_id("behavior_tree_graph_side", |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| self.side(ui, shown))
                .inner
        })
        .inner
    }

    fn side(&mut self, ui: &mut egui::Ui, shown: &Shown<'_>) -> Option<Result<Edit, String>> {
        let (indices, _) = self.selected.clone()?;
        let root = &shown.tree.root;
        let node = node_at(root, &indices)?;
        let path = path_text(&indices);
        #[cfg(test)]
        {
            self.drawn.fields = Some(path.clone());
        }
        ui_kit::section_title(ui, &box_name(node, &path));
        let mut next = node.clone();
        let mut edit = None;
        ui.add_enabled_ui(shown.editable, |ui| {
            ui.push_id(("behavior_tree_graph_node", &path), |ui| {
                card::node_editor(ui, &mut next, &shown.context);
            });
            ui.horizontal(|ui| {
                let room = shown.context.room && indices.len() + 2 <= MAX_DEPTH;
                if next.children().is_some()
                    && ui
                        .add_enabled(room, egui::Button::new(Text::BtAddNode.plain()))
                        .on_hover_text(Text::BtGraphAddTip.plain())
                        .on_disabled_hover_text(Text::BtNodeLimit.plain())
                        .clicked()
                {
                    edit = Some(shown.add(&indices, Text::AiWait));
                }
                if !indices.is_empty()
                    && ui
                        .button(Text::BtRemoveNode.plain())
                        .on_hover_text(Text::BtGraphDeleteTip.plain())
                        .clicked()
                {
                    edit = Some(shown.remove(&indices));
                }
            });
        });
        if edit.is_some() {
            return edit;
        }
        if next == *node {
            return None;
        }
        let mut root = root.clone();
        *node_at_mut(&mut root, &indices)? = next;
        Some(Ok(Edit {
            label: None,
            root,
            select: Some(indices),
        }))
    }
}

/// The canvas scene: a box per node in walk order, a line from each parent
/// to each child, and a pin under each Selector and Sequence that adds a
/// child when dragged to empty space.
fn scene(root: &BtNode, placed: &[Placed]) -> graph_canvas::Scene {
    let mut scene = graph_canvas::Scene::default();
    for (index, item) in placed.iter().enumerate() {
        let node = node_at(root, &item.indices).expect("placed node");
        let name = box_name(node, &item.path);
        scene.nodes.push(graph_canvas::Node {
            rect: item.rect,
            name: name.clone(),
            edge_wires: false,
            movable: true,
        });
        if item.composite {
            scene.pins.push(graph_canvas::Pin {
                node: index,
                at: item.rect.center_bottom(),
                name: Text::BtGraphAddChild.plain().replace("{node}", &name),
                starts_wire: true,
            });
        }
        if let Some(parent) = item.parent {
            scene.links.push(graph_canvas::Link {
                path: graph_canvas::Path::Line(
                    placed[parent].rect.center_bottom(),
                    item.rect.center_top(),
                ),
                name: Text::GraphLinkName
                    .plain()
                    .replace("{from}", &placed[parent].path)
                    .replace("{to}", &item.path),
            });
        }
    }
    scene
}

/// `text` cut to `chars` characters with an ellipsis.
fn truncate(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars {
        text.to_owned()
    } else {
        let mut cut: String = text.chars().take(chars.saturating_sub(1)).collect();
        cut.push('…');
        cut
    }
}

#[cfg(test)]
#[path = "behavior_tree_graph_tests.rs"]
mod tests;
