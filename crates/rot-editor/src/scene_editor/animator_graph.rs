//! Window → Animator: the inspected object's Animator state machine as a
//! graph on the shared canvas. A box for each state of the Base Layer with
//! the default state filled, an Any State box and an arrow for each
//! transition; an overlay layer shows its one clip as one box.
//!
//! The graph edits the same object draft as the Inspector and commits it
//! the same way, so each graph edit is one scene Undo step and the lists
//! show it at once. Moving boxes writes the states' positions on release.
//! In Play it is read only: the running state is lit with its progress, a
//! cross-fade shows on the arrow it came by, and the side lists the
//! parameters' live values.
use super::component_dock::Pane;
use super::ComponentWorkspace;
use crate::scene_editor::component_animator_rows as rows;
use crate::scene_editor::component_inspector::{sanitize_animator_name, unique_state_name};
use crate::scene_editor::graph_canvas::{self, Canvas, Event, Hit, Source};
use crate::{editor_theme, strings::Text, ui_kit, ui_kit::tokens::*};
use eframe::egui::{self, Pos2, Rect, Vec2};
use rot_behavior::{AnimatorRuntimeSnapshot, RuntimeParamValue};
use rot_scene::component_scene::Component;
use rot_scene::{
    AnimatorParam, AnimatorState, AnimatorStateMachine, AnimatorTransition, MAX_ANIMATOR_STATES,
    MAX_ANIMATOR_TRANSITIONS,
};

/// A state's box, in graph units.
const STATE_SIZE: Vec2 = egui::vec2(168.0, 40.0);
/// The grid that states without a position are laid out on.
const GRID: Vec2 = egui::vec2(216.0, 96.0);
/// Where the Any State box sits, left of the grid's first row.
const ANY_STATE: Pos2 = egui::pos2(-GRID.x, 0.0);
/// The gap between transitions drawn side by side, in graph units.
const PARALLEL_GAP: f32 = 10.0;
const SIDE_WIDTH: f32 = 300.0;

/// The place of state `index` of `count` that has no position of its own.
pub(in crate::scene_editor) fn grid_position(index: usize, count: usize) -> [f32; 2] {
    let columns = (count as f32).sqrt().ceil().max(1.0) as usize;
    [
        (index % columns) as f32 * GRID.x,
        (index / columns) as f32 * GRID.y,
    ]
}

/// Where each state's box starts, in graph units.
pub(in crate::scene_editor) fn state_positions(states: &[AnimatorState]) -> Vec<Pos2> {
    states
        .iter()
        .enumerate()
        .map(|(index, state)| {
            let [x, y] = state
                .position
                .unwrap_or_else(|| grid_position(index, states.len()));
            egui::pos2(x, y)
        })
        .collect()
}

#[derive(Default)]
pub(in crate::scene_editor) struct AnimatorGraph {
    canvas: Canvas,
    /// The Animator component Edit Graph… was chosen on.
    component: Option<String>,
    /// The layer shown: 0 is the Base Layer, then the Animator's layers.
    pub(in crate::scene_editor) layer: usize,
    /// The state being renamed in place, and its text.
    renaming: Option<(usize, String, bool)>,
    /// Where the context menu was opened, in graph units.
    menu_at: Pos2,
    /// What the last frame showed, for tests.
    #[cfg(test)]
    pub(in crate::scene_editor) drawn: Drawn,
    /// Stands in for the Play frame's snapshot in tests.
    #[cfg(test)]
    pub(in crate::scene_editor) live: Option<AnimatorRuntimeSnapshot>,
}

#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub(in crate::scene_editor) struct Drawn {
    /// The boxes, in order.
    pub(in crate::scene_editor) boxes: Vec<String>,
    /// The state lit as running.
    pub(in crate::scene_editor) lit: Option<String>,
    /// The transition a cross-fade shows on, and how far along it is.
    pub(in crate::scene_editor) blend: Option<(usize, f32)>,
    /// Each parameter and the value shown.
    pub(in crate::scene_editor) parameters: Vec<(String, String)>,
    /// The transition whose fields are beside the graph.
    pub(in crate::scene_editor) transition_fields: Option<usize>,
    /// The state whose fields are beside the graph.
    pub(in crate::scene_editor) state_fields: Option<String>,
}

/// One edit's Undo label and the state machine after it.
struct Edit {
    label: Option<Text>,
    machine: AnimatorStateMachine,
}

/// Apply `apply` to the machine as edited so far this frame.
fn change(
    edit: &mut Option<Edit>,
    machine: &AnimatorStateMachine,
    label: Text,
    apply: impl FnOnce(&mut AnimatorStateMachine),
) {
    let mut next = edit
        .take()
        .map_or_else(|| machine.clone(), |edit| edit.machine);
    apply(&mut next);
    *edit = Some(Edit {
        label: Some(label),
        machine: next,
    });
}

/// The transition a cross-fade into `snapshot`'s state came by.
fn blending_transition(
    machine: &AnimatorStateMachine,
    snapshot: &AnimatorRuntimeSnapshot,
) -> Option<usize> {
    let from = snapshot.blend_from.as_deref()?;
    let to = snapshot.current_state.as_str();
    machine
        .transitions
        .iter()
        .position(|t| t.to == to && t.from.as_deref() == Some(from))
        .or_else(|| {
            machine
                .transitions
                .iter()
                .position(|t| t.to == to && t.from.is_none())
        })
}

fn param_text(value: &RuntimeParamValue) -> String {
    match value {
        RuntimeParamValue::Bool(value) => value.to_string(),
        RuntimeParamValue::Float(value) => format!("{value:.2}"),
        RuntimeParamValue::Int(value) => value.to_string(),
        RuntimeParamValue::Trigger(value) => if *value { "●" } else { "○" }.to_owned(),
    }
}

fn default_text(param: &AnimatorParam) -> String {
    match param {
        AnimatorParam::Bool { default } => default.to_string(),
        AnimatorParam::Float { default } => format!("{default:.2}"),
        AnimatorParam::Int { default } => default.to_string(),
        AnimatorParam::Trigger {} => "○".to_owned(),
    }
}

/// The boxes, the Any State box (last) and the transitions' arrows, with
/// the states at `positions`.
fn scene(
    machine: &AnimatorStateMachine,
    positions: &[Pos2],
    editable: bool,
) -> graph_canvas::Scene {
    let mut scene = graph_canvas::Scene::default();
    for (state, position) in machine.states.iter().zip(positions) {
        scene.nodes.push(graph_canvas::Node {
            rect: Rect::from_min_size(*position, STATE_SIZE),
            name: state.name.clone(),
            edge_wires: editable,
            movable: true,
        });
    }
    scene.nodes.push(graph_canvas::Node {
        rect: Rect::from_min_size(ANY_STATE, STATE_SIZE),
        name: Text::AnimatorAnyState.plain().to_owned(),
        edge_wires: editable,
        movable: false,
    });
    let any = machine.states.len();
    let index_of = |name: Option<&str>| match name {
        None => Some(any),
        Some(name) => machine.states.iter().position(|state| state.name == name),
    };
    let ends: Vec<_> = machine
        .transitions
        .iter()
        .map(|t| index_of(t.from.as_deref()).zip(index_of(Some(&t.to))))
        .collect();
    for (index, transition) in machine.transitions.iter().enumerate() {
        let Some((from, to)) = ends[index] else {
            continue;
        };
        // Transitions between the same two boxes, either way, side by side.
        let pair = (from.min(to), from.max(to));
        let group: Vec<_> = (0..ends.len())
            .filter(|&other| ends[other].is_some_and(|(a, b)| (a.min(b), a.max(b)) == pair))
            .collect();
        let slot = group.iter().position(|&other| other == index).unwrap_or(0);
        let offset = slot as f32 - (group.len() - 1) as f32 * 0.5;
        let (a, b) = (
            scene.nodes[pair.0].rect.center(),
            scene.nodes[pair.1].rect.center(),
        );
        let side = (b - a).normalized().rot90() * offset * PARALLEL_GAP;
        // From edge to edge, so the arrow is not hidden under the boxes.
        let (from_rect, to_rect) = (scene.nodes[from].rect, scene.nodes[to].rect);
        let direction = (to_rect.center() - from_rect.center()).normalized();
        let (start, end) = (
            edge_point(from_rect, direction) + side,
            edge_point(to_rect, -direction) + side,
        );
        let base = Text::GraphLinkName
            .plain()
            .replace(
                "{from}",
                transition
                    .from
                    .as_deref()
                    .unwrap_or(Text::AnimatorAnyState.plain()),
            )
            .replace("{to}", &transition.to);
        // A second transition between the same states gets a number.
        let same = machine.transitions[..index]
            .iter()
            .filter(|other| other.from == transition.from && other.to == transition.to)
            .count();
        scene.links.push(graph_canvas::Link {
            path: graph_canvas::Path::Line(start, end),
            name: if same == 0 {
                base
            } else {
                format!("{base} ({})", same + 1)
            },
        });
    }
    scene
}

/// Where a ray from the centre of `rect` along `direction` leaves it.
fn edge_point(rect: Rect, direction: Vec2) -> Pos2 {
    let half = rect.size() * 0.5;
    let reach = |half: f32, d: f32| {
        if d.abs() > f32::EPSILON {
            half / d.abs()
        } else {
            f32::INFINITY
        }
    };
    let t = reach(half.x, direction.x).min(reach(half.y, direction.y));
    if t.is_finite() {
        rect.center() + direction * t
    } else {
        rect.center()
    }
}

/// The transitions that `scene.links` draws, in its order.
fn drawn_transitions(machine: &AnimatorStateMachine) -> Vec<usize> {
    let known = |name: Option<&str>| {
        name.is_none_or(|name| machine.states.iter().any(|state| state.name == name))
    };
    machine
        .transitions
        .iter()
        .enumerate()
        .filter(|(_, t)| known(t.from.as_deref()) && known(Some(&t.to)))
        .map(|(index, _)| index)
        .collect()
}

impl AnimatorGraph {
    /// Add a state named after `clip` with its box at `at`.
    fn add_state(machine: &mut AnimatorStateMachine, at: Pos2, clip: (String, String)) {
        let (clip, name) = clip;
        let name = unique_state_name(&machine.states, &name);
        let at = at - STATE_SIZE * 0.5;
        machine.states.push(AnimatorState {
            name,
            clip,
            blend: None,
            events: Vec::new(),
            looping: true,
            speed: 1.0,
            position: Some([at.x.round(), at.y.round()]),
        });
    }

    /// Add a transition from box `from` (the Any State box is last) to
    /// state `to`. Returns its index.
    fn connect(machine: &mut AnimatorStateMachine, from: usize, to: usize) -> Option<usize> {
        let any = machine.states.len();
        if to >= any || from == to || machine.transitions.len() >= MAX_ANIMATOR_TRANSITIONS {
            return None;
        }
        let from = (from < any).then(|| machine.states[from].name.clone());
        let to = machine.states[to].name.clone();
        // An Any State transition with only an exit time would fire every
        // time the state ends; it starts on the first parameter instead.
        let condition = machine
            .parameters
            .iter()
            .next()
            .filter(|_| from.is_none())
            .map(|(name, param)| rows::default_condition_for(name, param));
        machine.transitions.push(AnimatorTransition {
            has_exit_time: condition.is_none(),
            conditions: condition.into_iter().collect(),
            from,
            to,
            duration: 0.2,
            exit_time: 1.0,
        });
        Some(machine.transitions.len() - 1)
    }
}

impl ComponentWorkspace {
    /// Show the Animator pane on Animator `component`.
    pub(in crate::scene_editor) fn open_animator_graph(&mut self, component: String) {
        self.animator_graph = AnimatorGraph {
            component: Some(component),
            ..Default::default()
        };
        self.show_pane(Pane::Animator, true);
    }

    /// The inspected object's Animator the pane shows: the one chosen with
    /// Edit Graph…, else its first.
    fn animator_graph_target(&self) -> Option<usize> {
        let components = &self.draft.as_ref()?.components;
        let animator = |c: &&rot_scene::component_scene::ComponentInstance| {
            matches!(c.kind, Component::Animator { .. })
        };
        components
            .iter()
            .position(|c| animator(&c) && Some(&c.id) == self.animator_graph.component.as_ref())
            .or_else(|| components.iter().position(|c| animator(&c)))
    }

    pub(in crate::scene_editor) fn animator_graph_pane(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) {
        #[cfg(test)]
        {
            self.animator_graph.drawn = Drawn::default();
        }
        let target = self.animator_graph_target();
        let Some(index) = target else {
            ui_kit::empty_state(ui, Text::AnimatorGraphNoAnimator.plain(), None);
            return;
        };
        let component = &self.draft.as_ref().expect("target").components[index];
        let component_id = component.id.clone();
        let Component::Animator {
            binding,
            state_machine: Some(machine),
            ..
        } = &component.kind
        else {
            ui_kit::empty_state(ui, Text::AnimatorGraphNoStateMachine.plain(), None);
            return;
        };
        let binding = binding.clone();
        let original = machine.clone();
        let playing = self.runtime.in_play_mode();
        let editable = !blocked && !playing;
        let live = self.animator_graph_live(&component_id, playing);
        let clips = rows::compatible_clips(&binding, self.assets.as_ref());
        let mut edit = None;

        ui.horizontal(|ui| {
            let graph = &mut self.animator_graph;
            graph.layer = graph.layer.min(original.layers.len());
            let name = |layer: usize| match layer {
                0 => Text::AnimatorBaseLayer.plain().to_owned(),
                n => original.layers[n - 1].name.clone(),
            };
            ui_kit::property_row_with_label(ui, Text::AnimatorLayers.plain(), |ui, label| {
                let mut chosen = graph.layer;
                egui::ComboBox::from_id_salt("animator_graph_layer")
                    .selected_text(name(graph.layer))
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        for layer in 0..=original.layers.len() {
                            ui.selectable_value(&mut chosen, layer, name(layer));
                        }
                    })
                    .response
                    .labelled_by(label)
                    .on_hover_text(Text::AnimatorGraphLayerTip.plain());
                if chosen != graph.layer {
                    graph.layer = chosen;
                    graph.canvas = Canvas::default();
                    graph.renaming = None;
                }
            });
            if ui_kit::button(ui, Text::AnimatorGraphFrameAll.plain())
                .on_hover_text(Text::AnimatorGraphFrameAllTip.plain())
                .clicked()
            {
                graph.canvas.fit = true;
            }
        });

        let height = ui.available_height().max(200.0);
        let wide = ui.available_width() >= SIDE_WIDTH * 2.0;
        let canvas_size = if wide {
            egui::vec2(ui.available_width() - SIDE_WIDTH - SPACE_M, height)
        } else {
            egui::vec2(ui.available_width(), height * 0.6)
        };
        let mut draw = |ui: &mut egui::Ui, this: &mut Self| {
            if this.animator_graph.layer == 0 {
                edit = this.animator_graph.base_layer(
                    ui,
                    canvas_size,
                    &original,
                    live.as_ref(),
                    editable,
                    &clips,
                );
            } else {
                this.animator_graph
                    .overlay_layer(ui, canvas_size, &original);
            }
        };
        let mut side_edit = None;
        let mut side = |ui: &mut egui::Ui, this: &mut Self| {
            ui.push_id("animator_graph_side", |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        side_edit = this.animator_graph.side(
                            ui,
                            &component_id,
                            &original,
                            live.as_ref(),
                            editable,
                            &clips,
                        );
                    });
            });
        };
        if wide {
            ui.horizontal_top(|ui| {
                draw(ui, self);
                ui.allocate_ui_with_layout(
                    egui::vec2(SIDE_WIDTH, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(SIDE_WIDTH);
                        side(ui, self);
                    },
                );
            });
        } else {
            draw(ui, self);
            side(ui, self);
        }
        if let Some(error) = &self.inspector_error {
            let error = error.clone();
            ui_kit::status_warning(ui, &error);
        }
        let Some(Edit { label, machine }) = edit.or(side_edit) else {
            return;
        };
        if !editable || machine == original {
            return;
        }
        let revision = self.material_asset_revision();
        let Some(Component::Animator { state_machine, .. }) = self
            .draft
            .as_mut()
            .and_then(|draft| draft.components.get_mut(index))
            .map(|component| &mut component.kind)
        else {
            return;
        };
        *state_machine = Some(machine);
        self.animator_draft_revisions.insert(component_id, revision);
        self.commit_inspector(ui, label);
    }

    /// The running Animator's snapshot from the Play frame.
    fn animator_graph_live(
        &self,
        component_id: &str,
        playing: bool,
    ) -> Option<AnimatorRuntimeSnapshot> {
        #[cfg(test)]
        if let Some(live) = &self.animator_graph.live {
            return Some(live.clone());
        }
        if !playing {
            return None;
        }
        self.live_inspector_frame()?
            .component_animators
            .as_deref()?
            .iter()
            .find(|snapshot| snapshot.component_id == component_id && snapshot.has_state_machine)
            .cloned()
    }
}

impl AnimatorGraph {
    fn base_layer(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        machine: &AnimatorStateMachine,
        live: Option<&AnimatorRuntimeSnapshot>,
        editable: bool,
        clips: &[(String, String, f32)],
    ) -> Option<Edit> {
        let count = machine.states.len();
        let mut positions = state_positions(&machine.states);
        let moved = |positions: &mut Vec<Pos2>, canvas: &Canvas| {
            if let Some(by) = canvas.moving() {
                for &index in &canvas.nodes {
                    if let Some(position) = positions.get_mut(index) {
                        *position += by;
                    }
                }
            }
        };
        moved(&mut positions, &self.canvas);
        let before = scene(machine, &positions, editable);
        let (rect, response, events) =
            self.canvas
                .begin(ui, size, &before, Text::AnimatorGraphTitle.plain());
        let links = drawn_transitions(machine);
        let mut edit: Option<Edit> = None;
        for event in events {
            if !editable {
                continue;
            }
            match event {
                Event::MoveEnd(by) if by != Vec2::ZERO => {
                    let start = state_positions(&machine.states);
                    let selected: Vec<_> = self.canvas.nodes.iter().copied().collect();
                    change(&mut edit, machine, Text::AnimatorGraphMoveStates, |next| {
                        for &index in &selected {
                            let Some(state) = next.states.get_mut(index) else {
                                continue;
                            };
                            let to = start[index] + by;
                            if to.is_finite() {
                                state.position = Some([to.x.round(), to.y.round()]);
                            }
                        }
                    });
                }
                Event::Connect {
                    from: Source::Edge(from),
                    over: Some(to),
                    ..
                } => {
                    let mut added = None;
                    change(&mut edit, machine, Text::AnimatorAddTransition, |next| {
                        added = AnimatorGraph::connect(next, from, to);
                    });
                    match added {
                        Some(link) => {
                            let order = drawn_transitions(&edit.as_ref().expect("changed").machine);
                            self.canvas
                                .select_link(order.iter().position(|&t| t == link));
                        }
                        None => edit = None,
                    }
                }
                Event::DoubleClick { at, over: None } if count < MAX_ANIMATOR_STATES => {
                    let clip = first_clip(clips, machine);
                    change(&mut edit, machine, Text::AnimatorAddState, |next| {
                        AnimatorGraph::add_state(next, at, clip);
                    });
                    self.canvas.select_only(Some(count));
                }
                Event::Delete => {
                    let selection = self.canvas.nodes.clone();
                    let link = self.canvas.link.and_then(|link| links.get(link).copied());
                    change(&mut edit, machine, Text::AnimatorGraphDelete, |next| {
                        delete(next, &selection, link);
                    });
                    self.canvas.select_only(None);
                }
                _ => {}
            }
        }
        // F2 renames the selected state.
        if editable
            && response.has_focus()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F2))
        {
            if let Some(state) = self.canvas.selected.filter(|&i| i < count) {
                self.renaming = Some((state, machine.states[state].name.clone(), true));
            }
        }
        if response.secondary_clicked() {
            if let Some(pointer) = response.interact_pointer_pos() {
                self.menu_at = self.canvas.view(rect).graph(pointer);
            }
        }
        if editable {
            response.context_menu(|ui| {
                let target = self.canvas.context_target();
                if let Some((label, chosen)) = self.menu(ui, machine, target, &links, clips) {
                    change(&mut edit, machine, label, |next| *next = chosen);
                }
            });
        }

        // Paint from the machine as edited this frame.
        let shown = edit.as_ref().map_or(machine, |edit| &edit.machine);
        let mut positions = state_positions(&shown.states);
        moved(&mut positions, &self.canvas);
        let after = scene(shown, &positions, editable);
        let links = drawn_transitions(shown);
        self.paint(ui, rect, shown, &after, &links, live);
        let renamed = self.rename_in_place(ui, rect, shown, &after);
        self.canvas.finish(ui, rect, &after);
        if let Some((state, name)) = renamed {
            change(&mut edit, machine, Text::AnimatorGraphRename, |next| {
                let name = sanitize_animator_name(&name, &next.states[state].name);
                rows::rename_state(next, state, &name);
            });
        }
        #[cfg(test)]
        {
            self.drawn.boxes = after.nodes.iter().map(|node| node.name.clone()).collect();
        }
        edit
    }

    /// The context menu over `target`; returns the edit chosen.
    fn menu(
        &mut self,
        ui: &mut egui::Ui,
        machine: &AnimatorStateMachine,
        target: Option<Hit>,
        links: &[usize],
        clips: &[(String, String, f32)],
    ) -> Option<(Text, AnimatorStateMachine)> {
        let count = machine.states.len();
        let mut next = machine.clone();
        let item = |ui: &mut egui::Ui, text: Text, tip: Text, enabled: bool| {
            ui.add_enabled(enabled, egui::Button::new(text.plain()))
                .on_hover_text(tip.plain())
                .clicked()
        };
        match target {
            Some(Hit::Node(state)) if state < count => {
                let name = machine.states[state].name.clone();
                if item(
                    ui,
                    Text::AnimatorGraphSetDefault,
                    Text::AnimatorGraphSetDefaultTip,
                    machine.entry_state != name,
                ) {
                    next.entry_state = name;
                    return Some((Text::AnimatorGraphSetDefault, next));
                }
                if item(
                    ui,
                    Text::AnimatorGraphRename,
                    Text::AnimatorGraphRenameTip,
                    true,
                ) {
                    self.renaming = Some((state, machine.states[state].name.clone(), true));
                    ui.close();
                }
                if item(
                    ui,
                    Text::AnimatorGraphDelete,
                    Text::AnimatorGraphDeleteStateTip,
                    count > 1,
                ) {
                    delete(&mut next, &[state].into(), None);
                    self.canvas.select_only(None);
                    return Some((Text::AnimatorGraphDelete, next));
                }
            }
            Some(Hit::Link(link)) => {
                if item(
                    ui,
                    Text::AnimatorGraphDelete,
                    Text::AnimatorGraphDeleteTransitionTip,
                    true,
                ) {
                    delete(&mut next, &Default::default(), links.get(link).copied());
                    self.canvas.select_only(None);
                    return Some((Text::AnimatorGraphDelete, next));
                }
            }
            Some(Hit::Node(_)) => {
                ui.close();
            }
            None => {
                if item(
                    ui,
                    Text::AnimatorAddState,
                    Text::AnimatorGraphAddStateTip,
                    count < MAX_ANIMATOR_STATES,
                ) {
                    AnimatorGraph::add_state(&mut next, self.menu_at, first_clip(clips, machine));
                    self.canvas.select_only(Some(count));
                    return Some((Text::AnimatorAddState, next));
                }
            }
        }
        None
    }

    /// A text field over the box being renamed. Enter or a click elsewhere
    /// returns the state and its new name; Escape keeps the name.
    fn rename_in_place(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        machine: &AnimatorStateMachine,
        scene: &graph_canvas::Scene,
    ) -> Option<(usize, String)> {
        let view = self.canvas.view(rect);
        let (state, text, first) = self.renaming.as_mut()?;
        let state = *state;
        let Some(node) = scene
            .nodes
            .get(state)
            .filter(|_| state < machine.states.len())
        else {
            self.renaming = None;
            return None;
        };
        let area = view.rect(node.rect).intersect(rect);
        let id = ui.make_persistent_id("animator_graph_rename");
        let response = ui.put(
            area,
            egui::TextEdit::singleline(text)
                .id(id)
                .char_limit(rot_scene::MAX_ANIMATOR_NAME_LEN),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::TextInput,
                true,
                Text::AnimatorGraphRename.plain(),
            )
        });
        if std::mem::take(first) {
            response.request_focus();
            return None;
        }
        let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
        if response.lost_focus() || !response.has_focus() {
            let name = text.clone();
            self.renaming = None;
            return (!escape).then_some((state, name));
        }
        None
    }

    fn paint(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        machine: &AnimatorStateMachine,
        scene: &graph_canvas::Scene,
        links: &[usize],
        live: Option<&AnimatorRuntimeSnapshot>,
    ) {
        let painter = ui.painter_at(rect);
        let colors = editor_theme::colors(ui);
        let view = self.canvas.view(rect);
        let blend = live.and_then(|live| {
            let transition = blending_transition(machine, live)?;
            Some((transition, live.blend_progress))
        });
        for (link, path) in scene.links.iter().enumerate() {
            let graph_canvas::Path::Line(start, end) = path.path else {
                continue;
            };
            let (start, end) = (view.point(start), view.point(end));
            let transition = links.get(link).copied();
            let color = if self.canvas.link == Some(link) {
                colors.accent
            } else {
                colors.secondary
            };
            graph_canvas::arrow(&painter, start, end, egui::Stroke::new(2.0, color));
            if let Some((_, progress)) = blend.filter(|(t, _)| Some(*t) == transition) {
                painter.line_segment(
                    [start, start.lerp(end, progress.clamp(0.0, 1.0))],
                    egui::Stroke::new(4.0, colors.success),
                );
                #[cfg(test)]
                {
                    self.drawn.blend = transition.map(|t| (t, progress));
                }
            }
        }
        let font = egui::FontId::proportional((TEXT_BODY * self.canvas.zoom).max(6.0));
        let count = machine.states.len();
        for (index, node) in scene.nodes.iter().enumerate() {
            let bounds = view.rect(node.rect);
            if !bounds.intersects(rect) {
                continue;
            }
            let state = machine.states.get(index);
            let default = state.is_some_and(|state| state.name == machine.entry_state);
            let running = state
                .zip(live)
                .filter(|(state, live)| state.name == live.current_state);
            let (fill, text) = if default {
                (colors.primary, colors.on_primary)
            } else {
                (colors.raised, colors.text)
            };
            let border = if self.canvas.is_selected(index) {
                egui::Stroke::new(2.0, colors.accent)
            } else if running.is_some() {
                egui::Stroke::new(2.0, colors.success)
            } else {
                egui::Stroke::new(1.0, colors.control_border)
            };
            painter.rect(
                bounds,
                RADIUS_CONTROL,
                fill,
                border,
                egui::StrokeKind::Inside,
            );
            painter.text(
                bounds.center(),
                egui::Align2::CENTER_CENTER,
                &node.name,
                font.clone(),
                if index == count {
                    colors.secondary
                } else {
                    text
                },
            );
            if let Some((state, live)) = running {
                let progress = live.normalized_time.fract().clamp(0.0, 1.0);
                let bar = Rect::from_min_max(
                    bounds.left_bottom() - egui::vec2(0.0, SPACE_XS),
                    egui::pos2(bounds.left() + bounds.width() * progress, bounds.bottom()),
                );
                painter.rect_filled(bar, 0.0, colors.success);
                #[cfg(test)]
                {
                    self.drawn.lit = Some(state.name.clone());
                }
                #[cfg(not(test))]
                let _ = state;
            }
        }
        if let (Some(Source::Edge(from)), Some(pointer)) = (
            self.canvas.pending_wire(),
            ui.input(|input| input.pointer.interact_pos()),
        ) {
            if let Some(node) = scene.nodes.get(from) {
                graph_canvas::arrow(
                    &painter,
                    view.rect(node.rect).center(),
                    pointer,
                    egui::Stroke::new(2.0, colors.accent),
                );
            }
        }
        // The edge starts a transition: show it under the pointer.
        if let Some(pointer) = ui.input(|input| input.pointer.hover_pos()) {
            let on_edge = scene.nodes.iter().any(|node| {
                let bounds = view.rect(node.rect);
                node.edge_wires
                    && bounds.contains(pointer)
                    && !bounds.shrink(SPACE_S).contains(pointer)
            });
            if on_edge && rect.contains(pointer) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
    }

    /// An overlay layer: its one clip as one box.
    fn overlay_layer(&mut self, ui: &mut egui::Ui, size: Vec2, machine: &AnimatorStateMachine) {
        let Some(layer) = machine.layers.get(self.layer - 1) else {
            return;
        };
        let scene = graph_canvas::Scene {
            nodes: vec![graph_canvas::Node {
                rect: Rect::from_min_size(Pos2::ZERO, STATE_SIZE),
                name: layer.name.clone(),
                edge_wires: false,
                movable: false,
            }],
            ..Default::default()
        };
        let (rect, _, _) = self
            .canvas
            .begin(ui, size, &scene, Text::AnimatorGraphTitle.plain());
        let painter = ui.painter_at(rect);
        let colors = editor_theme::colors(ui);
        let bounds = self.canvas.view(rect).rect(scene.nodes[0].rect);
        painter.rect(
            bounds,
            RADIUS_CONTROL,
            colors.raised,
            egui::Stroke::new(1.0, colors.control_border),
            egui::StrokeKind::Inside,
        );
        painter.text(
            bounds.center(),
            egui::Align2::CENTER_CENTER,
            &layer.name,
            egui::FontId::proportional((TEXT_BODY * self.canvas.zoom).max(6.0)),
            colors.text,
        );
        self.canvas.finish(ui, rect, &scene);
        #[cfg(test)]
        {
            self.drawn.boxes = vec![layer.name.clone()];
        }
    }

    /// The selected state's or transition's fields, the same controls as
    /// the Inspector's lists, then the parameters.
    fn side(
        &mut self,
        ui: &mut egui::Ui,
        component_id: &str,
        machine: &AnimatorStateMachine,
        live: Option<&AnimatorRuntimeSnapshot>,
        editable: bool,
        clips: &[(String, String, f32)],
    ) -> Option<Edit> {
        let mut next = machine.clone();
        let mut label = None;
        if self.layer == 0 {
            let links = drawn_transitions(machine);
            ui.add_enabled_ui(editable, |ui| {
                if let Some(transition) = self.canvas.link.and_then(|link| links.get(link).copied())
                {
                    ui_kit::section_title(ui, Text::AnimatorTransitions.plain());
                    #[cfg(test)]
                    {
                        self.drawn.transition_fields = Some(transition);
                    }
                    let param_list: Vec<_> = next
                        .parameters
                        .iter()
                        .map(|(name, param)| (name.clone(), param.clone()))
                        .collect();
                    let remove = rows::transition_row(
                        ui,
                        &format!("graph-{component_id}"),
                        transition,
                        &mut next.transitions[transition],
                        &machine.states,
                        &machine.parameters,
                        &param_list,
                    );
                    if remove {
                        next.transitions.remove(transition);
                        self.canvas.select_only(None);
                        label = Some(Text::AnimatorGraphDelete);
                    }
                } else if let Some(state) =
                    self.canvas.selected.filter(|&s| s < machine.states.len())
                {
                    ui_kit::section_title(ui, Text::AnimatorStates.plain());
                    #[cfg(test)]
                    {
                        self.drawn.state_fields = Some(machine.states[state].name.clone());
                    }
                    let (floats, defaults) = rows::float_parameters(machine);
                    let row = ui
                        .push_id(("graph_state", state), |ui| {
                            rows::state_row(
                                ui,
                                &mut next.states[state],
                                machine.states.len() > 1,
                                &floats,
                                &defaults,
                                clips,
                            )
                        })
                        .inner;
                    if let Some(name) = row.rename {
                        next.states[state].name = machine.states[state].name.clone();
                        rows::rename_state(&mut next, state, &name);
                    }
                    if row.remove {
                        rows::remove_state(&mut next, state);
                        self.canvas.select_only(None);
                        label = Some(Text::AnimatorGraphDelete);
                    }
                }
            });
        }
        ui.add_space(SPACE_S);
        ui_kit::section_title(ui, Text::AnimatorParameters.plain());
        for (name, param) in &machine.parameters {
            let value = match live.and_then(|live| live.params.get(name)) {
                Some(value) => param_text(value),
                None => default_text(param),
            };
            ui_kit::property_row(ui, name, |ui| {
                ui.label(&value);
            });
            #[cfg(test)]
            self.drawn.parameters.push((name.clone(), value));
        }
        (next != *machine).then_some(Edit {
            label,
            machine: next,
        })
    }
}

/// The clip a new state plays: the first the model offers, else the first
/// state's.
fn first_clip(clips: &[(String, String, f32)], machine: &AnimatorStateMachine) -> (String, String) {
    clips
        .first()
        .map(|(name, id, _)| (id.clone(), name.clone()))
        .unwrap_or_else(|| {
            (
                machine.states[0].clip.clone(),
                Text::AnimatorGraphNewState.plain().to_owned(),
            )
        })
}

/// Delete transition `link`, or the states in `states` and their
/// transitions, keeping at least one state.
fn delete(
    machine: &mut AnimatorStateMachine,
    states: &std::collections::BTreeSet<usize>,
    link: Option<usize>,
) {
    if let Some(link) = link.filter(|&link| link < machine.transitions.len()) {
        machine.transitions.remove(link);
        return;
    }
    for &state in states.iter().rev() {
        if state < machine.states.len() && machine.states.len() > 1 {
            rows::remove_state(machine, state);
        }
    }
}

#[cfg(test)]
#[path = "animator_graph_tests.rs"]
mod tests;
