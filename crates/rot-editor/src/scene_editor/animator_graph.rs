//! Window → Animator: the inspected object's Animator state machine as a
//! graph on the shared canvas. A box for each state of the Base Layer with
//! the default state filled, an Any State box and an arrow for each
//! transition; an overlay layer shows its one clip as one box. A group of
//! states is one box, and a double-click opens it with its path above the
//! graph.
//!
//! The graph edits the same object draft as the Inspector and commits it
//! the same way, so each graph edit is one scene Undo step and the lists
//! show it at once. Moving boxes writes the states' positions on release.
//! In Play it is read only: the running state is lit with its progress, a
//! cross-fade shows on the arrow it came by, and the side lists the
//! parameters' live values.
use super::component_dock::Pane;
use super::ComponentWorkspace;
#[path = "animator_graph_groups.rs"]
mod groups;
use crate::scene_editor::component_animator_rows as rows;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::sanitize_animator_name;
use crate::scene_editor::graph_canvas::{self, Canvas, Event, Hit, Source};
use crate::{editor_theme, strings::Text, ui_kit, ui_kit::tokens::*};
use eframe::egui::{self, Pos2, Rect, Vec2};
use groups::{transition_between, Level, Place};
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

#[derive(Default)]
pub(in crate::scene_editor) struct AnimatorGraph {
    canvas: Canvas,
    /// The Animator component Edit Graph… was chosen on.
    component: Option<String>,
    /// The layer shown: 0 is the Base Layer, then the Animator's layers.
    pub(in crate::scene_editor) layer: usize,
    /// The group whose states are shown, or `None` for the top.
    open: Option<String>,
    /// The state or group being renamed in place, and its text.
    renaming: Option<(String, String, bool)>,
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
    /// The box lit as running: the state, or the group it is in.
    pub(in crate::scene_editor) lit: Option<String>,
    /// The transition a cross-fade shows on, and how far along it is.
    pub(in crate::scene_editor) blend: Option<(usize, f32)>,
    /// Each parameter and the value shown.
    pub(in crate::scene_editor) parameters: Vec<(String, String)>,
    /// The transition whose fields are beside the graph.
    pub(in crate::scene_editor) transition_fields: Option<usize>,
    /// The state whose fields are beside the graph.
    pub(in crate::scene_editor) state_fields: Option<String>,
    /// The group whose fields are beside the graph.
    pub(in crate::scene_editor) group_fields: Option<String>,
    /// The path above the graph, the top first.
    pub(in crate::scene_editor) path: Vec<String>,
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

/// The boxes and arrows of `level`, with the boxes at `positions`.
fn scene(
    machine: &AnimatorStateMachine,
    level: &Level,
    positions: &[Pos2],
    editable: bool,
) -> graph_canvas::Scene {
    let mut scene = graph_canvas::Scene::default();
    for (index, (place, position)) in level.places.iter().zip(positions).enumerate() {
        scene.nodes.push(graph_canvas::Node {
            rect: Rect::from_min_size(*position, STATE_SIZE),
            name: level.label(machine, index),
            edge_wires: editable && *place != Place::Up,
            movable: matches!(place, Place::Member(_)),
        });
    }
    for (index, arrow) in level.arrows.iter().enumerate() {
        // Transitions between the same two boxes, either way, side by side.
        let ends = |arrow: &groups::Arrow| (arrow.from.min(arrow.to), arrow.from.max(arrow.to));
        let pair = ends(arrow);
        let beside: Vec<_> = (0..level.arrows.len())
            .filter(|&other| ends(&level.arrows[other]) == pair)
            .collect();
        let slot = beside.iter().position(|&other| other == index).unwrap_or(0);
        // As many as there are stay within the boxes' height.
        let gap = PARALLEL_GAP.min(STATE_SIZE.y * 0.9 / beside.len() as f32);
        let offset = slot as f32 - (beside.len() - 1) as f32 * 0.5;
        let (a, b) = (
            scene.nodes[pair.0].rect.center(),
            scene.nodes[pair.1].rect.center(),
        );
        let side = (b - a).normalized().rot90() * offset * gap;
        // From edge to edge, so the arrow is not hidden under the boxes.
        let (from_rect, to_rect) = (scene.nodes[arrow.from].rect, scene.nodes[arrow.to].rect);
        let direction = (to_rect.center() - from_rect.center()).normalized();
        let (start, end) = (
            edge_point(from_rect, direction) + side,
            edge_point(to_rect, -direction) + side,
        );
        let transition = &machine.transitions[arrow.transition];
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
        let same = machine.transitions[..arrow.transition]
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

impl AnimatorGraph {
    /// Add a state named after `clip` with its box at `at`, in group
    /// `open` when one is opened. Returns its name.
    fn add_state(
        machine: &mut AnimatorStateMachine,
        open: Option<&str>,
        at: Pos2,
        clip: (String, String),
    ) -> String {
        let (clip, name) = clip;
        let name = machine.unique_name(&sanitize_animator_name(
            &name,
            Text::AnimatorGraphNewState.plain(),
        ));
        let at = at - STATE_SIZE * 0.5;
        machine.states.push(AnimatorState {
            name: name.clone(),
            clip,
            blend: None,
            events: Vec::new(),
            looping: true,
            speed: 1.0,
            position: Some([at.x.round(), at.y.round()]),
        });
        if let Some(group) = machine
            .groups
            .iter_mut()
            .find(|group| Some(group.name.as_str()) == open)
        {
            group.members.push(name.clone());
        }
        name
    }

    /// Add a transition between two boxes of `level`. Returns its index.
    fn connect(
        machine: &mut AnimatorStateMachine,
        level: &Level,
        from: usize,
        to: usize,
    ) -> Option<usize> {
        if machine.transitions.len() >= MAX_ANIMATOR_TRANSITIONS {
            return None;
        }
        let (from, to) = level.ends(machine, from, to)?;
        // A transition from any state with only an exit time would fire
        // every time a state ends; it starts on the first parameter instead.
        let one_state = from
            .as_deref()
            .is_some_and(|from| machine.group(from).is_none());
        let condition = machine
            .parameters
            .iter()
            .next()
            .filter(|_| !one_state)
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

    /// Show the states of group `open`, or the top.
    fn show_level(&mut self, open: Option<String>) {
        self.open = open;
        self.canvas = Canvas::default();
        self.renaming = None;
    }

    /// The path to the opened group. A click on a step shows it.
    fn path(&mut self, ui: &mut egui::Ui, machine: &AnimatorStateMachine) {
        let Some(open) = self.open.clone() else {
            return;
        };
        let mut steps: Vec<Option<String>> = vec![None];
        steps.extend(
            machine
                .groups_around(&open)
                .into_iter()
                .rev()
                .map(|group| Some(group.to_owned())),
        );
        let mut chosen = None;
        for step in steps {
            let name = step.as_deref().unwrap_or(Text::AnimatorBaseLayer.plain());
            #[cfg(test)]
            self.drawn.path.push(name.to_owned());
            if ui_kit::button(ui, name)
                .on_hover_text(Text::AnimatorGroupPathTip.plain())
                .clicked()
            {
                chosen = Some(step);
            }
            ui.label("/");
        }
        ui.label(&open);
        #[cfg(test)]
        self.drawn.path.push(open);
        if let Some(step) = chosen {
            self.show_level(step);
        }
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
            // An opened group that was renamed or removed shows the top.
            let gone = |open: &String| original.group(open).is_none();
            if graph.open.as_ref().is_some_and(gone) {
                graph.show_level(None);
            }
            if graph.layer == 0 {
                graph.path(ui, &original);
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
        let open = self.open.clone();
        let open = open.as_deref();
        let level = Level::new(machine, open);
        let moved = |level: &Level, canvas: &Canvas| {
            let mut positions = level.positions.clone();
            if let Some(by) = canvas.moving() {
                for &index in &canvas.nodes {
                    if level.member(index).is_some() {
                        positions[index] += by;
                    }
                }
            }
            positions
        };
        let before = scene(machine, &level, &moved(&level, &self.canvas), editable);
        let (rect, response, events) =
            self.canvas
                .begin(ui, size, &before, Text::AnimatorGraphTitle.plain());
        let mut edit: Option<Edit> = None;
        // Enter opens the selected group.
        let mut opened = (self.renaming.is_none()
            && response.has_focus()
            && self
                .canvas
                .selected
                .and_then(|index| level.member(index))
                .is_some_and(|name| machine.group(name).is_some())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)))
        .then_some(self.canvas.selected)
        .flatten();
        for event in events {
            if let Event::DoubleClick {
                over: Some(Hit::Node(index)),
                ..
            } = event
            {
                opened = Some(index);
            }
            if !editable {
                continue;
            }
            match event {
                Event::MoveEnd(by) if by != Vec2::ZERO => {
                    let selected = self.canvas.nodes.clone();
                    change(&mut edit, machine, Text::AnimatorGraphMoveStates, |next| {
                        for index in selected {
                            let to = level.positions.get(index).map(|start| *start + by);
                            let (Some(name), Some(to)) =
                                (level.member(index), to.filter(|to| to.is_finite()))
                            else {
                                continue;
                            };
                            let to = Some([to.x.round(), to.y.round()]);
                            if let Some(state) = next.states.iter_mut().find(|s| s.name == name) {
                                state.position = to;
                            } else if let Some(group) =
                                next.groups.iter_mut().find(|g| g.name == name)
                            {
                                group.position = to;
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
                        added = AnimatorGraph::connect(next, &level, from, to);
                    });
                    match added {
                        Some(transition) => {
                            let after =
                                Level::new(&edit.as_ref().expect("changed").machine, open).arrows;
                            self.canvas.select_link(
                                after
                                    .iter()
                                    .position(|arrow| arrow.transition == transition),
                            );
                        }
                        None => edit = None,
                    }
                }
                Event::DoubleClick { at, over: None }
                    if machine.states.len() < MAX_ANIMATOR_STATES =>
                {
                    let clip = first_clip(clips, machine);
                    let mut name = String::new();
                    change(&mut edit, machine, Text::AnimatorAddState, |next| {
                        name = AnimatorGraph::add_state(next, open, at, clip);
                    });
                    self.select_named(edit.as_ref().map_or(machine, |edit| &edit.machine), &name);
                }
                Event::Delete => {
                    let selection = level.members(&self.canvas.nodes);
                    let link = self
                        .canvas
                        .link
                        .and_then(|link| Some(level.arrows.get(link)?.transition));
                    change(&mut edit, machine, Text::AnimatorGraphDelete, |next| {
                        delete(next, &selection, link);
                    });
                    self.canvas.select_only(None);
                }
                _ => {}
            }
        }
        // F2 renames the selected state or group.
        if editable
            && response.has_focus()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F2))
        {
            if let Some(name) = self.canvas.selected.and_then(|i| level.member(i)) {
                self.renaming = Some((name.to_owned(), name.to_owned(), true));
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
                if let Some((label, chosen)) =
                    self.menu(ui, machine, &level, target, clips, &mut opened)
                {
                    change(&mut edit, machine, label, |next| *next = chosen);
                }
            });
        }

        // Paint from the machine as edited this frame.
        let shown = edit.as_ref().map_or(machine, |edit| &edit.machine);
        let level = Level::new(shown, open);
        let after = scene(shown, &level, &moved(&level, &self.canvas), editable);
        self.paint(ui, rect, shown, &level, &after, live);
        let next_level = match opened.and_then(|index| level.places.get(index)) {
            Some(Place::Member(name)) if shown.group(name).is_some() => Some(Some(name.clone())),
            Some(Place::Up) => Some(
                open.and_then(|open| shown.group_of(open))
                    .map(str::to_owned),
            ),
            _ => None,
        };
        let renamed = self.rename_in_place(ui, rect, &level, &after);
        self.canvas.finish(ui, rect, &after);
        if let Some((old, name)) = renamed {
            change(&mut edit, machine, Text::AnimatorGraphRename, |next| {
                let name = sanitize_animator_name(&name, &old);
                next.rename(&old, &name);
            });
        }
        if let Some(next_level) = next_level {
            self.show_level(next_level);
        }
        #[cfg(test)]
        {
            self.drawn.boxes = after.nodes.iter().map(|node| node.name.clone()).collect();
        }
        edit
    }

    /// Select the box of state or group `name` of `machine`.
    fn select_named(&mut self, machine: &AnimatorStateMachine, name: &str) {
        let index = Level::new(machine, self.open.as_deref()).index_of(name);
        self.canvas.select_only(index);
    }

    /// Put the selected boxes in a new group and select it.
    fn group_selected(
        &mut self,
        machine: &AnimatorStateMachine,
        level: &Level,
    ) -> Option<AnimatorStateMachine> {
        let members = level.members(&self.canvas.nodes);
        let next = grouped(machine, level, &self.canvas.nodes)?;
        let name = next.group_of(members.first()?)?.to_owned();
        self.select_named(&next, &name);
        Some(next)
    }

    /// Take group `name` apart, with its states selected.
    fn ungroup(&mut self, machine: &AnimatorStateMachine, name: &str) -> AnimatorStateMachine {
        let mut next = machine.clone();
        let members = machine
            .group(name)
            .map_or_else(Vec::new, |group| group.members.clone());
        if next.ungroup(name) {
            let level = Level::new(&next, self.open.as_deref());
            self.canvas.select_only(None);
            self.canvas.nodes = members
                .iter()
                .filter_map(|member| level.index_of(member))
                .collect();
            self.canvas.selected = self.canvas.nodes.first().copied();
        }
        next
    }

    /// The context menu over `target`; returns the edit chosen.
    fn menu(
        &mut self,
        ui: &mut egui::Ui,
        machine: &AnimatorStateMachine,
        level: &Level,
        target: Option<Hit>,
        clips: &[(String, String, f32)],
        opened: &mut Option<usize>,
    ) -> Option<(Text, AnimatorStateMachine)> {
        let mut next = machine.clone();
        let item = |ui: &mut egui::Ui, text: Text, tip: Text, enabled: bool| {
            ui.add_enabled(enabled, egui::Button::new(text.plain()))
                .on_hover_text(tip.plain())
                .clicked()
        };
        match target {
            Some(Hit::Node(index)) => {
                let Some(name) = level.member(index).map(str::to_owned) else {
                    ui.close();
                    return None;
                };
                let group = machine.group(&name);
                if group.is_some() {
                    if item(ui, Text::ComponentOpen, Text::AnimatorGroupOpenTip, true) {
                        *opened = Some(index);
                        ui.close();
                    }
                } else if item(
                    ui,
                    Text::AnimatorGraphSetDefault,
                    Text::AnimatorGraphSetDefaultTip,
                    machine.entry_state != name,
                ) {
                    next.entry_state = name;
                    return Some((Text::AnimatorGraphSetDefault, next));
                }
                if let Some(around) = level.open.as_deref() {
                    let around = next
                        .groups
                        .iter_mut()
                        .find(|group| group.name == around)
                        .expect("the opened group");
                    if item(
                        ui,
                        Text::AnimatorGroupSetEntry,
                        Text::AnimatorGroupEntryTip,
                        around.entry != name,
                    ) {
                        around.entry = name;
                        return Some((Text::AnimatorGroupSetEntry, next));
                    }
                }
                if item(
                    ui,
                    Text::AnimatorGraphRename,
                    if group.is_some() {
                        Text::AnimatorGroupRenameTip
                    } else {
                        Text::AnimatorGraphRenameTip
                    },
                    true,
                ) {
                    self.renaming = Some((name.clone(), name.clone(), true));
                    ui.close();
                }
                if self.group_button(ui, machine, level) {
                    if let Some(next) = self.group_selected(machine, level) {
                        return Some((Text::AnimatorGroupSelected, next));
                    }
                }
                if group.is_some()
                    && item(ui, Text::AnimatorUngroup, Text::AnimatorUngroupTip, true)
                {
                    let next = self.ungroup(machine, &name);
                    return Some((Text::AnimatorUngroup, next));
                }
                if item(
                    ui,
                    Text::AnimatorGraphDelete,
                    if group.is_some() {
                        Text::AnimatorGroupDeleteTip
                    } else {
                        Text::AnimatorGraphDeleteStateTip
                    },
                    machine.states.len() > 1,
                ) {
                    delete(&mut next, &[name], None);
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
                    let transition = level.arrows.get(link).map(|arrow| arrow.transition);
                    delete(&mut next, &[], transition);
                    self.canvas.select_only(None);
                    return Some((Text::AnimatorGraphDelete, next));
                }
            }
            None => {
                if item(
                    ui,
                    Text::AnimatorAddState,
                    Text::AnimatorGraphAddStateTip,
                    machine.states.len() < MAX_ANIMATOR_STATES,
                ) {
                    let clip = first_clip(clips, machine);
                    let name = AnimatorGraph::add_state(
                        &mut next,
                        level.open.as_deref(),
                        self.menu_at,
                        clip,
                    );
                    self.select_named(&next, &name);
                    return Some((Text::AnimatorAddState, next));
                }
            }
        }
        None
    }

    /// Group Selected, off when the group would nest too deep.
    fn group_button(
        &self,
        ui: &mut egui::Ui,
        machine: &AnimatorStateMachine,
        level: &Level,
    ) -> bool {
        ui.add_enabled(
            grouped(machine, level, &self.canvas.nodes).is_some(),
            egui::Button::new(Text::AnimatorGroupSelected.plain()),
        )
        .on_hover_text(Text::AnimatorGroupSelectedTip.plain())
        .on_disabled_hover_text(Text::AnimatorGroupTooDeep.plain())
        .clicked()
    }

    /// A text field over the box being renamed. Enter or a click elsewhere
    /// returns the old and the new name; Escape keeps the name.
    fn rename_in_place(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        level: &Level,
        scene: &graph_canvas::Scene,
    ) -> Option<(String, String)> {
        let view = self.canvas.view(rect);
        let (old, text, first) = self.renaming.as_mut()?;
        let Some(node) = level.index_of(old).and_then(|index| scene.nodes.get(index)) else {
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
            let renamed = (old.clone(), text.clone());
            self.renaming = None;
            return (!escape).then_some(renamed);
        }
        None
    }

    fn paint(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        machine: &AnimatorStateMachine,
        level: &Level,
        scene: &graph_canvas::Scene,
        live: Option<&AnimatorRuntimeSnapshot>,
    ) {
        let painter = ui.painter_at(rect);
        let colors = editor_theme::colors(ui);
        let view = self.canvas.view(rect);
        let blend = live.and_then(|live| {
            let from = live.blend_from.as_deref()?;
            let transition = transition_between(machine, from, &live.current_state)?;
            Some((transition, live.blend_progress))
        });
        for (link, path) in scene.links.iter().enumerate() {
            let graph_canvas::Path::Line(start, end) = path.path else {
                continue;
            };
            let (start, end) = (view.point(start), view.point(end));
            let transition = level.arrows.get(link).map(|arrow| arrow.transition);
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
        // The box the machine, or the opened group, is entered at.
        let start = match level.open.as_deref().and_then(|open| machine.group(open)) {
            Some(group) => level.index_of(&group.entry),
            None => level.holding(machine, &machine.entry_state),
        };
        let lit = live.and_then(|live| level.holding(machine, &live.current_state));
        let sizes = machine.group_sizes();
        for (index, node) in scene.nodes.iter().enumerate() {
            let bounds = view.rect(node.rect);
            if !bounds.intersects(rect) {
                continue;
            }
            let member = level.member(index);
            let inside = member.and_then(|name| sizes.get(name).copied());
            let default = start == Some(index);
            let running = live.filter(|_| lit == Some(index));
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
            // A group is a stack of boxes with its number of states.
            if inside.is_some() {
                let behind = bounds.translate(Vec2::splat(4.0 * self.canvas.zoom));
                let edge = egui::Stroke::new(1.0, colors.control_border);
                painter.rect(
                    behind,
                    RADIUS_CONTROL,
                    colors.raised,
                    edge,
                    egui::StrokeKind::Inside,
                );
            }
            painter.rect(
                bounds,
                RADIUS_CONTROL,
                fill,
                border,
                egui::StrokeKind::Inside,
            );
            let label = match inside {
                Some(states) => format!("{} ({states})", node.name),
                None => node.name.clone(),
            };
            painter.text(
                bounds.center(),
                egui::Align2::CENTER_CENTER,
                label,
                font.clone(),
                if member.is_some() {
                    text
                } else {
                    colors.secondary
                },
            );
            if let Some(live) = running {
                let progress = live.normalized_time.fract().clamp(0.0, 1.0);
                let bar = Rect::from_min_max(
                    bounds.left_bottom() - egui::vec2(0.0, SPACE_XS),
                    egui::pos2(bounds.left() + bounds.width() * progress, bounds.bottom()),
                );
                painter.rect_filled(bar, 0.0, colors.success);
                #[cfg(test)]
                {
                    self.drawn.lit = Some(node.name.clone());
                }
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

    /// A selected group's name, entry and commands. Returns the Undo label
    /// of a command.
    fn group_fields(
        &mut self,
        ui: &mut egui::Ui,
        next: &mut AnimatorStateMachine,
        name: &str,
    ) -> Option<Text> {
        #[cfg(test)]
        {
            self.drawn.group_fields = Some(name.to_owned());
        }
        ui_kit::section_title(ui, Text::AnimatorGroups.plain());
        let mut typed = name.to_owned();
        ui_kit::property_row(ui, Text::AnimatorGroupName.plain(), |ui| {
            component_field::text(ui, &mut typed, |edit| edit)
                .on_hover_text(Text::AnimatorGroupRenameTip.plain());
        });
        let typed = sanitize_animator_name(&typed, name);
        let machine = next.clone();
        let group = machine.group(name)?;
        ui_kit::property_row_with_label(ui, Text::AnimatorGroupEntry.plain(), |ui, label| {
            let mut entry = group.entry.clone();
            egui::ComboBox::from_id_salt("animator_group_entry")
                .selected_text(&group.entry)
                .show_ui(ui, |ui| {
                    for member in &group.members {
                        ui.selectable_value(&mut entry, member.clone(), member);
                    }
                })
                .response
                .labelled_by(label)
                .on_hover_text(Text::AnimatorGroupEntryTip.plain());
            if let Some(group) = next.groups.iter_mut().find(|group| group.name == name) {
                group.entry = entry;
            }
        });
        if typed != name {
            next.rename(name, &typed);
        }
        let mut label = None;
        if ui_kit::button(ui, Text::AnimatorUngroup.plain())
            .on_hover_text(Text::AnimatorUngroupTip.plain())
            .clicked()
        {
            *next = self.ungroup(&machine, name);
            label = Some(Text::AnimatorUngroup);
        }
        label
    }

    /// The selected state's, group's or transition's fields, the same
    /// controls as the Inspector's lists, then the parameters.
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
            let level = Level::new(machine, self.open.as_deref());
            let selected = self.canvas.selected.and_then(|index| level.member(index));
            let transition = self
                .canvas
                .link
                .and_then(|link| Some(level.arrows.get(link)?.transition));
            ui.add_enabled_ui(editable, |ui| {
                if let Some(transition) = transition {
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
                        machine,
                        &param_list,
                    );
                    if remove {
                        next.transitions.remove(transition);
                        self.canvas.select_only(None);
                        label = Some(Text::AnimatorGraphDelete);
                    }
                } else if self.canvas.nodes.len() > 1 {
                    if self.group_button(ui, machine, &level) {
                        if let Some(grouped) = self.group_selected(machine, &level) {
                            next = grouped;
                            label = Some(Text::AnimatorGroupSelected);
                        }
                    }
                } else if let Some(name) = selected.filter(|name| machine.group(name).is_some()) {
                    label = self.group_fields(ui, &mut next, name);
                } else if let Some(state) = selected
                    .and_then(|name| machine.states.iter().position(|state| state.name == name))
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
            // Opening a group is not an edit: it works during Play too.
            let group = selected
                .filter(|name| transition.is_none() && machine.group(name).is_some())
                .filter(|_| self.canvas.nodes.len() < 2);
            if let Some(name) = group {
                if ui_kit::button(ui, Text::ComponentOpen.plain())
                    .on_hover_text(Text::AnimatorGroupOpenTip.plain())
                    .clicked()
                {
                    self.show_level(Some(name.to_owned()));
                }
            }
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

/// `machine` with the boxes `selected` in a new group, its box where theirs
/// are on average; `None` when they cannot be grouped.
fn grouped(
    machine: &AnimatorStateMachine,
    level: &Level,
    selected: &std::collections::BTreeSet<usize>,
) -> Option<AnimatorStateMachine> {
    let members = level.members(selected);
    let places = selected
        .iter()
        .filter(|&&index| level.member(index).is_some())
        .map(|&index| level.positions[index].to_vec2());
    let middle = places.fold(Vec2::ZERO, |sum, at| sum + at) / members.len().max(1) as f32;
    let mut next = machine.clone();
    let name = machine.unique_name(Text::AnimatorNewGroup.plain());
    next.group_members(&members, &name, Some([middle.x.round(), middle.y.round()]))
        .then_some(next)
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

/// Delete transition `link`, or the states and groups `names` with their
/// transitions, keeping at least one state.
fn delete(machine: &mut AnimatorStateMachine, names: &[String], link: Option<usize>) {
    if let Some(link) = link.filter(|&link| link < machine.transitions.len()) {
        machine.transitions.remove(link);
        return;
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    if !names.is_empty() && !machine.remove_named(&names) {
        machine.remove_named(&names[1..]);
    }
}

#[cfg(test)]
#[path = "animator_graph_tests.rs"]
mod tests;
