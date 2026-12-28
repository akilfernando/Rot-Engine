//! A view of the draft's ordered lists. A box's address only lasts until
//! the next structural change. Only a released drag enters Undo.
use super::*;
use crate::scene_editor::graph_canvas::{self as canvas, Canvas, Hit, Path, Scene};
use crate::ui_kit::tokens::*;
use egui::{pos2, vec2, Pos2, Rect, Vec2};
use rot_assets::visual_script::sentence;

const BOX: Vec2 = vec2(196.0, 56.0);
const STEP: Vec2 = vec2(BOX.x + 3.0 * SPACE_XL, BOX.y + SPACE_XL);
const SIDE_WIDTH: f32 = 356.0;

#[derive(Default)]
pub(super) struct Graph {
    pub(super) active: bool,
    canvas: Canvas,
    focused: Option<egui::Id>,
    clip_size: Vec2,
    add: Option<AddAction>,
    refusal: Option<Text>,
}

#[derive(Clone, Copy, PartialEq)]
enum Root {
    Event(usize),
    Function(usize),
    FunctionAction(usize, usize),
}

#[derive(Clone, PartialEq)]
struct Address {
    root: Root,
    // Index of an action-list field, then the action within it.
    steps: Vec<(usize, usize)>,
}

impl Address {
    fn new(root: Root) -> Self {
        Self {
            root,
            steps: Vec::new(),
        }
    }

    // Branch and entry outputs prepend to their own list. A normal
    // action output inserts before the old successor in the same list.
    fn destination(&self, field: Option<usize>) -> Self {
        let mut target = self.clone();
        if let Some(field) = field {
            target.steps.push((field, 0));
        } else if let Some((_, i)) = target.steps.last_mut() {
            *i += 1;
        } else {
            target.root = match self.root {
                Root::Function(index) => Root::FunctionAction(index, 0),
                Root::FunctionAction(index, i) => Root::FunctionAction(index, i + 1),
                Root::Event(_) => unreachable!("events have an actions field"),
            };
        }
        target
    }

    // An action takes its following siblings and all of their branches
    // with it. None of those boxes can own the destination output.
    fn chain_contains(&self, owner: &Self) -> bool {
        let Some((&(field, start), parents)) = self.steps.split_last() else {
            // Top-level function actions use the root index, not a field.
            return matches!((self.root, owner.root),
                (Root::FunctionAction(f, start), Root::FunctionAction(g, i))
                if f == g && i >= start);
        };
        self.root == owner.root
            && owner
                .steps
                .strip_prefix(parents)
                .and_then(|rest| rest.first())
                .is_some_and(|&(key, i)| key == field && i >= start)
    }

    // Resolve an action or an insertion point only when committing the
    // gesture. In particular, hovering over an absent Else never creates it.
    fn slot<'a>(&self, draft: &'a mut VisualScript) -> (&'a mut Vec<Node>, usize) {
        let mut node = match self.root {
            Root::Event(index) => &mut draft.events[index],
            Root::FunctionAction(index, i) => {
                let actions = &mut draft.functions[index].actions;
                if self.steps.is_empty() {
                    return (actions, i);
                }
                &mut actions[i]
            }
            Root::Function(_) => unreachable!("only actions have list slots"),
        };
        let (&(field, i), parents) = self.steps.split_last().expect("action address");
        for &(field, index) in parents {
            let Some(Arg::Actions(actions)) = &mut node.args[field] else {
                unreachable!("branch ancestors exist");
            };
            node = &mut actions[index];
        }
        let Arg::Actions(actions) = node.args[field].get_or_insert_with(|| Arg::Actions(vec![]))
        else {
            unreachable!("output targets an action list");
        };
        (actions, i)
    }

    fn entry(&self) -> bool {
        self.steps.is_empty() && !matches!(self.root, Root::FunctionAction(..))
    }
}

struct Card {
    address: Address,
    title: String,
    detail: String,
}

struct Output {
    field: Option<usize>,
    label: Option<&'static str>,
}

struct AddAction {
    target: Address,
    at: Pos2,
    position: [f32; 2],
}

enum GraphEdit {
    Add(AddAction, &'static Spec),
    Move { first: Address, target: Address },
    Delete(Vec<Address>),
}

impl GraphEdit {
    /// Return the new selection, if any, after a single draft edit.
    fn apply(self, draft: &mut VisualScript, games: &[GameVariable]) -> Option<Address> {
        match self {
            Self::Add(add, spec) => {
                let mut action =
                    new_action(spec, &draft.variables, games, &signatures(&draft.functions));
                action.position = Some(add.position);
                let (list, i) = add.target.slot(draft);
                list.insert(i, action);
                Some(add.target)
            }
            Self::Move { first, target } => {
                // The output owner is outside the suffix, so cutting it
                // never shifts the target, even within the same list.
                let (list, i) = first.slot(draft);
                let chain = list.split_off(i);
                let (list, i) = target.slot(draft);
                list.splice(i..i, chain);
                Some(target)
            }
            Self::Delete(actions) => {
                // Later siblings come first so earlier addresses stay valid.
                for address in actions.into_iter().rev() {
                    let (list, i) = address.slot(draft);
                    list.remove(i);
                }
                None
            }
        }
    }
}

#[derive(Default)]
struct Diagram {
    scene: Scene,
    cards: Vec<Card>,
    // One per canvas pin, including outputs that have no wire yet.
    outputs: Vec<Output>,
    // Output pin and destination box for each wire, to redraw during a drag.
    connections: Vec<(usize, usize)>,
    // First free row in each column of the automatic layout.
    rows: Vec<usize>,
    // Grid slots covered by saved boxes, including ones in later chains.
    reserved: std::collections::HashSet<(usize, usize)>,
}

impl Diagram {
    fn delete_selection(&self, canvas: &Canvas) -> Option<GraphEdit> {
        // Cards are in depth-first order and selection indices are sorted.
        // A selected branch takes its whole subtree, just as it does in List.
        let mut actions: Vec<Address> = Vec::new();
        for &index in &canvas.nodes {
            let address = &self.cards[index].address;
            if address.entry()
                || actions.last().is_some_and(|parent| {
                    address.root == parent.root && address.steps.starts_with(&parent.steps)
                })
            {
                continue;
            }
            actions.push(address.clone());
        }
        (!actions.is_empty()).then_some(GraphEdit::Delete(actions))
    }

    fn build(draft: &VisualScript) -> Self {
        let mut diagram = Self::default();
        let columns = ((draft.events.len() + draft.functions.len()) as f32)
            .sqrt()
            .ceil() as usize;
        diagram.rows.resize(columns, 0);
        diagram.reserve_nodes(&draft.events);
        for function in &draft.functions {
            diagram.reserve_box(function.position);
            diagram.reserve_nodes(&function.actions);
        }
        for (index, event) in draft.events.iter().enumerate() {
            let actions = match event.arg("actions") {
                Some(Arg::Actions(actions)) => actions.as_slice(),
                _ => &[],
            };
            let col = diagram.start_column(columns, actions);
            diagram.node(event, Address::new(Root::Event(index)), col, None);
        }
        for (index, function) in draft.functions.iter().enumerate() {
            let col = diagram.start_column(columns, &function.actions);
            let header = diagram.card(
                col,
                function.position,
                Card {
                    address: Address::new(Root::Function(index)),
                    title: Text::VisualScriptFunctionNamed
                        .plain()
                        .replace("{name}", &function_title(function, index)),
                    detail: function
                        .inputs
                        .iter()
                        .map(|input| input.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                },
            );
            let mut previous = diagram.output(header, None, None);
            for (i, action) in function.actions.iter().enumerate() {
                previous = diagram.node(
                    action,
                    Address::new(Root::FunctionAction(index, i)),
                    col,
                    Some(previous),
                );
            }
        }
        diagram.finish_scene();
        diagram
    }

    fn reserve_nodes(&mut self, nodes: &[Node]) {
        for node in nodes {
            self.reserve_box(node.position);
            for arg in &node.args {
                if let Some(Arg::Actions(children)) = arg {
                    self.reserve_nodes(children);
                }
            }
        }
    }

    fn reserve_box(&mut self, position: Option<[f32; 2]>) {
        let Some([x, y]) = position else { return };
        // A saved box can straddle two rows and two columns. Only block
        // nearby slots where the boxes would touch or crowd the wire pins.
        let saved = Rect::from_min_size(pos2(x, y), BOX).expand(SPACE_S);
        let col = x / STEP.x;
        let row = y / STEP.y;
        for c in col.floor() as usize..=col.ceil() as usize {
            for r in row.floor() as usize..=row.ceil() as usize {
                let at = pos2(c as f32 * STEP.x, r as f32 * STEP.y);
                if saved.intersects(Rect::from_min_size(at, BOX)) {
                    self.reserved.insert((c, r));
                }
            }
        }
    }

    fn start_column(&mut self, columns: usize, actions: &[Node]) -> usize {
        // Branches extend to the right. Break ties toward the left for
        // branching chains, leaving those lanes free when placing short ones.
        let branching = actions.iter().any(|node| {
            node.args
                .iter()
                .any(|arg| matches!(arg, Some(Arg::Actions(body)) if !body.is_empty()))
        });
        let col = (0..columns)
            .min_by_key(|&col| (self.rows[col], if branching { col } else { columns - col }))
            .unwrap_or(0);
        if self.rows[col] != 0 {
            self.rows[col] += 1;
        }
        col
    }

    fn card(&mut self, col: usize, position: Option<[f32; 2]>, card: Card) -> usize {
        let mut row = self.rows[col];
        if position.is_none() {
            while self.reserved.contains(&(col, row)) {
                row += 1;
            }
        }
        self.rows[col] = row + 1;
        let at = position.map_or_else(
            || pos2(col as f32 * STEP.x, row as f32 * STEP.y),
            Pos2::from,
        );
        let index = self.cards.len();
        self.scene.nodes.push(canvas::Node {
            rect: Rect::from_min_size(at, BOX),
            name: String::new(),
            movable: true,
            edge_wires: false,
        });
        self.cards.push(card);
        index
    }

    fn node(&mut self, node: &Node, address: Address, col: usize, from: Option<usize>) -> usize {
        let title = if address.entry() {
            Text::VisualScriptOnEvent
                .plain()
                .replace("{event}", node.spec.title)
        } else {
            node.spec.title.into()
        };
        let index = self.card(
            col,
            node.position,
            Card {
                address,
                title,
                detail: summary(node),
            },
        );
        let row = self.rows[col] - 1;
        if let Some(pin) = from {
            self.connections.push((pin, index));
        }
        let event = self.cards[index].address.entry();
        let entry = if event {
            node.spec
                .fields
                .iter()
                .position(|f| f.kind == FieldKind::Actions)
        } else {
            None
        };
        let next = self.output(index, entry, None);
        for (field, spec) in node.spec.fields.iter().enumerate() {
            if spec.kind != FieldKind::Actions {
                continue;
            }
            let mut previous = if event {
                next
            } else {
                let (label, y) = match spec.key {
                    "then" => (spec.label, 0.25),
                    "else" => (spec.label, 0.75),
                    _ => (Text::VisualScriptBody.plain(), 0.5),
                };
                self.output(index, Some(field), Some((label, y)))
            };
            let Some(Arg::Actions(actions)) = &node.args[field] else {
                continue;
            };
            if actions.is_empty() {
                continue;
            }
            let lane = if event { col } else { col + 1 };
            if !event {
                if self.rows.len() <= lane {
                    self.rows.push(0);
                }
                self.rows[lane] = self.rows[lane].max(row);
            }
            for (i, action) in actions.iter().enumerate() {
                let mut path = self.cards[index].address.clone();
                path.steps.push((field, i));
                previous = self.node(action, path, lane, Some(previous));
            }
        }
        next
    }

    fn output(
        &mut self,
        node: usize,
        field: Option<usize>,
        branch: Option<(&'static str, f32)>,
    ) -> usize {
        let rect = self.scene.nodes[node].rect;
        let (at, label) = match branch {
            Some((label, y)) => (rect.lerp_inside(vec2(1.0, y)), Some(label)),
            None => (rect.center_bottom(), None),
        };
        let pin = self.outputs.len();
        self.outputs.push(Output { field, label });
        self.scene.pins.push(canvas::Pin {
            node,
            at,
            name: String::new(),
            starts_wire: true,
        });
        pin
    }

    // Number repeated titles in keyboard order. Use the same short names at
    // both ends of each wire, even when two boxes have identical values.
    fn finish_scene(&mut self) {
        let mut titles = std::collections::HashMap::new();
        for card in &self.cards {
            titles.entry(&card.title).or_insert((0, 0)).0 += 1;
        }
        for (node, card) in self.scene.nodes.iter_mut().zip(&self.cards) {
            let (total, ordinal) = titles.get_mut(&card.title).unwrap();
            *ordinal += 1;
            node.name = if *total > 1 {
                format!("{} {ordinal}", card.title)
            } else {
                card.title.clone()
            };
        }
        for (pin, output) in self.scene.pins.iter_mut().zip(&self.outputs) {
            let label = output.label.unwrap_or(Text::VisualScriptNext.plain());
            pin.name = format!("{} → {label}", self.scene.nodes[pin.node].name);
        }
        for &(pin, to) in &self.connections {
            self.scene.links.push(canvas::Link {
                path: self.wire_path(pin, to),
                name: format!(
                    "{} → {}",
                    self.scene.pins[pin].name, self.scene.nodes[to].name
                ),
            });
        }
        for (node, card) in self.scene.nodes.iter_mut().zip(&self.cards) {
            if !card.detail.is_empty() {
                node.name.push_str(" · ");
                node.name.push_str(&card.detail);
            }
        }
    }

    fn wire_path(&self, pin: usize, to: usize) -> Path {
        let start = self.scene.pins[pin].at;
        let b = self.scene.nodes[to].rect;
        if self.outputs[pin].label.is_some() {
            let end = if b.center().x >= start.x {
                b.left_center()
            } else {
                b.right_center()
            };
            let mid = (start.x + end.x) * 0.5;
            Path::Curve([start, pos2(mid, start.y), pos2(mid, end.y), end])
        } else {
            Path::Line(start, b.center_top())
        }
    }

    // Move only this frame's diagram. The canvas reports the full offset
    // from the press, in graph units, even for a zoomed-out selection.
    fn translate(&mut self, canvas: &Canvas, by: Vec2) {
        for &i in &canvas.nodes {
            let rect = &mut self.scene.nodes[i].rect;
            *rect = rect.translate(by);
        }
        for pin in &mut self.scene.pins {
            if canvas.is_selected(pin.node) {
                pin.at += by;
            }
        }
        for (i, &(pin, to)) in self.connections.iter().enumerate() {
            self.scene.links[i].path = self.wire_path(pin, to);
        }
    }

    fn store_positions(&self, canvas: &Canvas, draft: &mut VisualScript) {
        for &i in &canvas.nodes {
            let address = &self.cards[i].address;
            let position = Some(self.scene.nodes[i].rect.min.into());
            match address.root {
                Root::Event(index) if address.entry() => draft.events[index].position = position,
                Root::Function(index) => draft.functions[index].position = position,
                _ => {
                    let (list, index) = address.slot(draft);
                    list[index].position = position;
                }
            }
        }
    }
}

fn summary(node: &Node) -> String {
    let mut parts = Vec::new();
    let property = node_name(node, "component")
        .zip(node_name(node, "field"))
        .and_then(|(component, field)| runtime_field(&component, &field));
    if let Some(row) = property {
        parts.push(format!("{} · {}", row.component_title, row.label));
    }
    for (field, arg) in node.spec.fields.iter().zip(&node.args) {
        let Some(arg) = arg else { continue };
        if property.is_some() && matches!(field.kind, FieldKind::Component | FieldKind::Property) {
            continue;
        }
        let value = match arg {
            Arg::Actions(_) => continue,
            Arg::Value(expr) | Arg::Condition(Condition::Value(expr)) => sentence(expr),
            Arg::Name(name) if name == CURRENT_OBJECT_TARGET => {
                Text::VisualScriptCurrentObject.plain().to_owned()
            }
            Arg::Name(name) => name.clone(),
            Arg::Condition(Condition::Compare { left, op, right }) => format!(
                "{} {} {}",
                sentence(left),
                op_text(Some(*op)).plain(),
                sentence(right)
            ),
            Arg::Inputs(inputs) => {
                parts.extend(
                    inputs
                        .iter()
                        .map(|input| format!("{} = {}", input.name, sentence(&input.value))),
                );
                continue;
            }
        };
        if !value.is_empty() {
            parts.push(
                if matches!(
                    field.key,
                    "message" | "condition" | "function" | "value" | "game" | "name"
                ) {
                    value
                } else {
                    format!("{} {value}", field.label)
                },
            );
        }
    }
    if parts.is_empty() {
        return match node.arg("actions") {
            Some(Arg::Actions(actions)) => {
                format!("{} · {}", Text::VisualScriptActions.plain(), actions.len())
            }
            _ => about(node.spec.about),
        };
    }
    parts.join(" · ").replace(['\n', '\r'], " ")
}

impl Graph {
    pub(super) fn clear_selection(&mut self) {
        self.add = None;
        self.refusal = None;
        self.canvas.cancel();
        self.canvas.select_only(None);
    }

    pub(super) fn toolbar_width(&self) -> f32 {
        if self.active {
            248.0
        } else {
            124.0
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui) {
        let before = self.active;
        for (graph, name, tip) in [
            (false, Text::List, Text::VisualScriptListTip),
            (true, Text::VisualScriptGraph, Text::VisualScriptGraphTip),
        ] {
            let button = ui
                .selectable_label(before == graph, name.plain())
                .on_hover_text(tip.plain());
            #[cfg(test)]
            remember(ui, name.plain(), button.id);
            if button.clicked() && before != graph {
                self.active = graph;
                self.clear_selection();
                self.canvas.fit = true;
                ui.ctx().request_repaint();
            }
        }
        if before {
            if ui_kit::button(ui, Text::VisualScriptGraphFit.plain())
                .on_hover_text(Text::VisualScriptGraphFitTip.plain())
                .clicked()
            {
                self.canvas.fit = true;
            }
            ui.weak(format!("{:.0}%", self.canvas.zoom * 100.0));
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        height: f32,
        draft: &mut VisualScript,
        inputs: &InputNames,
        games: &[GameVariable],
        owners: &[Owner],
    ) {
        let mut diagram = Diagram::build(draft);
        let size = vec2(ui.available_width(), height);
        let side = SIDE_WIDTH.min(size.x * 0.33);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
            let width = (size.x - side - ui.spacing().item_spacing.x).max(CONTROL_HEIGHT);
            // A text edit commits on blur. Draw its old inspector for the
            // press that moves focus, then show the newly selected node.
            let previous = self.canvas.selected;
            let edit = self.draw(ui, vec2(width, height), &mut diagram, draft);
            let selection =
                if previous != self.canvas.selected && component_field::owns_input(ui.ctx()) {
                    ui.ctx().request_repaint();
                    previous
                } else {
                    self.canvas.selected
                };
            let selected = selection.and_then(|i| diagram.cards.get(i));
            ui.allocate_ui_with_layout(
                vec2(side, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(side);
                    if let Some(reason) = self.refusal {
                        let warning = ui_kit::status_warning(ui, reason.plain())
                            .on_hover_text(reason.plain());
                        #[cfg(test)]
                        remember(ui, reason.plain(), warning.id);
                        let _ = warning;
                    }
                    let scroll = egui::ScrollArea::both()
                        .id_salt(("graph_fields", selection))
                        .max_height(ui.available_height().min(height))
                        .max_width(side)
                        .auto_shrink([false, false])
                        .animated(false);
                    ui_kit::visible_scrollbar(ui, scroll, |ui| {
                        if let Some(card) = selected {
                            ui.push_id(selection, |ui| {
                                ui_kit::section_title(ui, &card.title);
                                ui.separator();
                                card.inspect(ui, draft, inputs, games, owners);
                            });
                            dialog::reveal_focus(ui, &mut self.focused, &mut self.clip_size);
                        } else if !diagram.cards.is_empty() {
                            ui.weak(Text::VisualScriptGraphSelection.plain());
                        }
                    });
                },
            );
            // The inspector above still uses addresses from before the edit.
            if let Some(edit) = edit {
                if let Some(target) = edit.apply(draft, games) {
                    let inserted = Diagram::build(draft)
                        .cards
                        .iter()
                        .position(|card| card.address == target);
                    self.canvas.select_only(inserted);
                } else {
                    self.clear_selection();
                }
                ui.ctx().request_repaint();
            }
        });
    }

    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        diagram: &mut Diagram,
        draft: &mut VisualScript,
    ) -> Option<GraphEdit> {
        let scene = &diagram.scene;
        if ui.input(|i| i.pointer.any_pressed()) {
            self.refusal = None;
        }
        if self.canvas.fit && self.canvas.selected.is_none() && !scene.nodes.is_empty() {
            self.canvas.select_only(Some(0));
        }
        if (self.canvas.pending_wire().is_some() || self.canvas.moving().is_some())
            && ui.input_mut(|i| {
                !i.focused || i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
            })
        {
            self.canvas.cancel();
        }
        let (rect, response, events) =
            self.canvas
                .begin(ui, size, scene, Text::VisualScriptGraphCanvas.plain());
        let released = events.iter().find_map(|event| match event {
            canvas::Event::MoveEnd(by) => Some(*by),
            _ => None,
        });
        let movement = self.canvas.moving().or(released);
        if let Some(by) = movement {
            // Returning to the press can leave fractional rounding noise
            // after adding up zoomed deltas. Keep automatic positions unset.
            if by.is_finite() && by.length() * self.canvas.zoom > 0.01 {
                diagram.translate(&self.canvas, by);
                if released.is_some()
                    && response.enabled()
                    && ui.input(|i| i.pointer.primary_released())
                {
                    diagram.store_positions(&self.canvas, draft);
                    ui.ctx().request_repaint();
                }
            }
        }
        let scene = &diagram.scene;
        let delete = events.contains(&canvas::Event::Delete);
        if movement.is_none() && !delete && response.has_focus() && !scene.nodes.is_empty() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let direction = ui.input_mut(|input| {
                let mut key = |key| input.consume_key(egui::Modifiers::NONE, key);
                if key(egui::Key::ArrowDown) || key(egui::Key::ArrowRight) {
                    1
                } else if key(egui::Key::ArrowUp) || key(egui::Key::ArrowLeft) {
                    -1
                } else {
                    0
                }
            });
            if direction != 0 {
                self.refusal = None;
                let index = self.canvas.selected.map_or(0, |i| {
                    i.saturating_add_signed(direction)
                        .min(scene.nodes.len() - 1)
                });
                self.canvas.select_only(Some(index));
                let bounds = self.canvas.view(rect).rect(scene.nodes[index].rect);
                if !rect.contains_rect(bounds) {
                    self.canvas.pan += rect.center() - bounds.center();
                }
            }
        }
        let hover = response
            .hover_pos()
            .and_then(|point| self.canvas.hit(rect, scene, point));
        let view = self.canvas.view(rect);
        let hovered_pin = response.hover_pos().and_then(|p| {
            scene
                .pins
                .iter()
                .position(|pin| view.near(p, view.point(pin.at)))
        });
        diagram.paint(ui, &self.canvas, rect, hover, hovered_pin);
        if let Some(canvas::Source::Pin(pin)) = self.canvas.pending_wire() {
            if let Some(to) = ui.input(|input| input.pointer.interact_pos()) {
                canvas::arrow(
                    &ui.painter_at(rect),
                    view.point(scene.pins[pin].at),
                    to,
                    egui::Stroke::new(2.0, ui_kit::colors(ui).accent),
                );
            }
        }
        self.canvas.finish(ui, rect, scene);
        crate::editor_theme::paint_focus_ring(ui, &response);
        let tip = match hover {
            Some(Hit::Node(i)) => scene.nodes[i].name.as_str(),
            Some(Hit::Link(i)) => scene.links[i].name.as_str(),
            None => Text::VisualScriptGraphNavigation.plain(),
        };
        if self.canvas.moving().is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if hovered_pin.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if matches!(hover, Some(Hit::Node(_))) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
        }
        let response = response.on_hover_text(if hovered_pin.is_some() {
            Text::VisualScriptDragAction.plain()
        } else {
            tip
        });
        // Arrow keys change the inspected box while focus stays on the pane.
        if let Some(index) = self.canvas.selected {
            ui.ctx().accesskit_node_builder(response.id, |pane| {
                pane.set_description(scene.nodes[index].name.as_str());
            });
        }
        #[cfg(test)]
        if let Some(selected) = self.canvas.selected {
            remember(ui, "graph-selected", response.id.with(("node", selected)));
        }
        #[cfg(test)]
        for (index, _) in scene.nodes.iter().enumerate() {
            remember(
                ui,
                &format!("graph-{index}"),
                ui.make_persistent_id("graph_canvas").with(("node", index)),
            );
        }
        #[cfg(test)]
        for (index, pin) in scene.pins.iter().enumerate() {
            remember(
                ui,
                &format!(
                    "pin-{}-{}",
                    pin.node,
                    diagram.outputs[index].label.unwrap_or("Next")
                ),
                response.id.with(("pin", index)),
            );
        }
        if delete
            && movement.is_none()
            && self.active
            && response.enabled()
            && self.add.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && !ui.input(|i| i.pointer.any_down())
        {
            return diagram.delete_selection(&self.canvas);
        }
        self.wire_edit(&response, diagram, events)
    }

    fn wire_edit(
        &mut self,
        response: &egui::Response,
        diagram: &Diagram,
        events: Vec<canvas::Event>,
    ) -> Option<GraphEdit> {
        let popup = response.id.with("add_action");
        let rect = response.rect;
        let view = self.canvas.view(rect);
        let scene = &diagram.scene;
        for event in events {
            let canvas::Event::Connect {
                from: canvas::Source::Pin(pin),
                at,
                over,
            } = event
            else {
                continue;
            };
            let source = &scene.pins[pin];
            if !self.active
                || !response.ctx.input(|i| i.focused)
                || view.near(at, view.point(source.at))
            {
                continue;
            }
            let owner = &diagram.cards[source.node].address;
            let target = owner.destination(diagram.outputs[pin].field);
            if let Some(index) = over {
                let first = &diagram.cards[index].address;
                if first.entry() {
                    self.refusal = Some(Text::VisualScriptMoveActionOnly);
                } else if first.chain_contains(owner) {
                    self.refusal = Some(Text::VisualScriptMoveIntoSelf);
                } else if *first != target {
                    return Some(GraphEdit::Move {
                        first: first.clone(),
                        target,
                    });
                }
                return None;
            }
            if scene.pins.iter().any(|p| view.near(at, view.point(p.at)))
                || self.canvas.hit(rect, scene, at).is_some()
            {
                continue;
            }
            self.add = Some(AddAction {
                target,
                at,
                position: (view.graph(at) - BOX * 0.5).into(),
            });
            egui::Popup::open_id(&response.ctx, popup);
        }
        let add = self.add.take()?;
        let menu = egui::Popup::menu(response)
            .id(popup)
            .anchor(add.at)
            .open_memory(None)
            .width(BOX.x + SPACE_XL)
            .show(|ui| {
                ui_kit::section_title(ui, Text::VisualScriptAddAction.plain());
                ui.separator();
                let scroll = egui::ScrollArea::vertical()
                    .max_height((ui.ctx().content_rect().height() * 0.4).min(14.0 * MENU_ROW));
                ui_kit::visible_scrollbar(ui, scroll, |ui| action_menu(ui, "graph")).inner
            })?;
        if let Some(spec) = menu.inner {
            response.request_focus();
            return Some(GraphEdit::Add(add, spec));
        }
        if !menu.response.should_close() {
            self.add = Some(add);
        }
        None
    }
}

impl Card {
    fn inspect(
        &self,
        ui: &mut egui::Ui,
        draft: &mut VisualScript,
        inputs: &InputNames,
        games: &[GameVariable],
        owners: &[Owner],
    ) {
        let functions = signatures(&draft.functions);
        let (mut node, mut path, mut scope, function_inputs) = match self.address.root {
            Root::Event(index) => {
                let event = &mut draft.events[index];
                let scope = event_scope(event);
                (event, format!("events[{index}]"), scope, None)
            }
            Root::Function(index) => {
                let function = &draft.functions[index];
                if !function.inputs.is_empty() {
                    ui_kit::section_title(ui, Text::VisualScriptInputs.plain());
                    for input in &function.inputs {
                        ui_kit::property_row(ui, &input.name, |ui| {
                            ui.label(type_text(input.ty).plain())
                        });
                    }
                }
                ui.label(format!(
                    "{} · {}",
                    Text::VisualScriptActions.plain(),
                    function.actions.len()
                ));
                return;
            }
            Root::FunctionAction(index, i) => {
                let function = &mut draft.functions[index];
                (
                    &mut function.actions[i],
                    format!("functions[{index}].actions[{i}]"),
                    ActionScope::default(),
                    Some(function.inputs.as_slice()),
                )
            }
        };
        let mut repeat = false;
        for &(field, index) in &self.address.steps {
            repeat |= node.spec.name == "repeat";
            scope.current |= node.spec.name == "for_each_tagged";
            path.push_str(&format!(".{}[{index}]", node.spec.fields[field].key));
            let Some(Arg::Actions(actions)) = &mut node.args[field] else {
                return;
            };
            node = &mut actions[index];
        }
        let cx = Cx {
            variables: &draft.variables,
            inputs,
            games,
            repeat,
            owners,
            scope,
            component: None,
            functions: &functions,
            function_inputs,
            form_right: ui.max_rect().right(),
            inspector: true,
        };
        ui.add(
            egui::Label::new(
                egui::RichText::new(about(node.spec.about)).color(ui_kit::colors(ui).secondary),
            )
            .wrap(),
        );
        ui.add_space(SPACE_S);
        values_ui(ui, &path, node, &cx, scope);
    }
}

impl Diagram {
    fn paint(
        &self,
        ui: &egui::Ui,
        canvas: &Canvas,
        rect: Rect,
        hover: Option<Hit>,
        hovered_pin: Option<usize>,
    ) {
        let painter = ui.painter_at(rect);
        let colors = ui_kit::colors(ui);
        let view = canvas.view(rect);
        let z = view.zoom;
        if self.cards.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                Text::VisualScriptGraphEmpty.plain(),
                ui_kit::semibold(TEXT_TITLE),
                colors.secondary,
            );
        }
        for (i, link) in self.scene.links.iter().enumerate() {
            let color = if canvas.link == Some(i) || hover == Some(Hit::Link(i)) {
                colors.accent
            } else {
                colors.secondary
            };
            let stroke = egui::Stroke::new(1.6, color);
            match link.path {
                Path::Line(a, b) => canvas::arrow(&painter, view.point(a), view.point(b), stroke),
                Path::Curve(points) => {
                    let points = points.map(|p| view.point(p));
                    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                        points,
                        false,
                        egui::Color32::TRANSPARENT,
                        stroke,
                    ));
                    let end = points[3];
                    let back = end - (end - points[2]).normalized() * SPACE_S * z;
                    let side = vec2(0.0, SPACE_XS * z);
                    painter.add(egui::Shape::convex_polygon(
                        vec![end, back + side, back - side],
                        color,
                        egui::Stroke::NONE,
                    ));
                }
            }
        }
        for (i, (node, card)) in self.scene.nodes.iter().zip(&self.cards).enumerate() {
            let bounds = view.rect(node.rect);
            if !bounds.intersects(rect) {
                continue;
            }
            let selected = canvas.is_selected(i);
            let accent = match card.address.root {
                Root::Function(_) => colors.success,
                _ if card.address.entry() => colors.accent,
                _ => colors.secondary,
            };
            let fill = if selected {
                colors.selection
            } else if hover == Some(Hit::Node(i)) {
                colors.hover
            } else {
                colors.raised
            };
            let border = if selected {
                egui::Stroke::new(2.0, colors.accent)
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
            if card.address.entry() {
                let stripe = bounds.shrink(SPACE_XS * z);
                painter.rect_filled(
                    Rect::from_min_size(stripe.min, vec2(SPACE_XS * z, stripe.height())),
                    RADIUS_CONTROL,
                    accent,
                );
            }
            let left = bounds.left() + SPACE_L * z;
            let line = |text: &str, y, font, color| {
                let mut job = egui::text::LayoutJob::simple(
                    text.to_owned(),
                    font,
                    color,
                    bounds.right() - left - SPACE_S * z,
                );
                job.wrap.max_rows = 1;
                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                painter.galley(pos2(left, y - galley.size().y * 0.5), galley, color);
            };
            let offset = if card.detail.is_empty() {
                0.0
            } else {
                10.0 * z
            };
            line(
                &card.title,
                bounds.center().y - offset,
                ui_kit::semibold(
                    (if card.title.len() > 20 {
                        TEXT_BODY
                    } else {
                        TEXT_DIALOG_TITLE
                    } * z)
                        .max(6.0),
                ),
                colors.text,
            );
            if !card.detail.is_empty() {
                line(
                    &card.detail,
                    bounds.center().y + offset,
                    egui::FontId::proportional((TEXT_BODY * z).max(5.0)),
                    colors.secondary,
                );
            }
        }
        for (i, pin) in self.scene.pins.iter().enumerate() {
            let at = view.point(pin.at);
            let active =
                hovered_pin == Some(i) || canvas.pending_wire() == Some(canvas::Source::Pin(i));
            let color = if active {
                colors.accent
            } else {
                colors.secondary
            };
            let radius = (SPACE_M * 0.5 * z).clamp(SPACE_XS, SPACE_S);
            painter.circle(at, radius, colors.field, egui::Stroke::new(1.5, color));
            painter.circle_filled(at, radius * 0.45, color);
            if let Some(label) = self.outputs[i].label {
                let font = ui_kit::semibold((TEXT_BODY * z).max(9.0));
                let text = painter.layout_no_wrap(label.into(), font, color);
                let bounds = Rect::from_center_size(
                    at + vec2(
                        ((STEP.x - BOX.x) * z * 0.5).max(radius + SPACE_XS + text.size().x * 0.5),
                        0.0,
                    ),
                    text.size(),
                );
                painter.rect_filled(bounds.expand(SPACE_XXS), RADIUS_CONTROL, colors.field);
                painter.galley(bounds.min, text, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_actions_have_distinct_names_on_boxes_outputs_and_wires() {
        let script = VisualScript::parse(
            r#"{"events":[{"on":"start","actions":[
            {"do":"if","condition":true,"then":[
                {"do":"repeat","times":2,"actions":[
                    {"do":"log","message":"Again"},{"do":"wait","seconds":1}
                ]}
            ],"else":[{"do":"log","message":"Again"},{"do":"wait","seconds":1}]}
        ]}]}"#,
        )
        .unwrap();
        let scene = Diagram::build(&script).scene;
        assert_eq!(scene.nodes[0].name, "On Start · Actions · 1");
        assert_eq!(scene.nodes[3].name, "Log 1 · “Again”");
        assert_eq!(scene.nodes[5].name, "Log 2 · “Again”");
        let pins = scene
            .pins
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        assert!(pins.contains(&"Log 1 → Next"));
        assert!(pins.contains(&"Log 2 → Next"));
        assert_eq!(
            scene
                .links
                .iter()
                .map(|l| l.name.as_str())
                .collect::<Vec<_>>(),
            [
                "On Start → Next → If",
                "If → Then → Repeat",
                "Repeat → Body → Log 1",
                "Log 1 → Next → Wait 1",
                "If → Else → Log 2",
                "Log 2 → Next → Wait 2",
            ]
        );
    }

    #[test]
    fn automatic_boxes_avoid_later_chains_even_between_grid_lines() {
        let script = VisualScript::parse(
            r#"{
              "events":[{"on":"start","actions":[{"do":"log","message":"First"}]}],
              "functions":[{"name":"later","canvas_position":[254.5,-10],"actions":[
                {"do":"if","condition":true,"then":[
                  {"do":"wait","seconds":1,"canvas_position":[385,120]}
                ]}
              ]}]
            }"#,
        )
        .unwrap();
        let scene = Diagram::build(&script).scene;
        assert_eq!(scene.nodes[2].rect.min, pos2(254.5, -10.0));
        assert_eq!(scene.nodes[4].rect.min, pos2(385.0, 120.0));
        for (i, node) in scene.nodes.iter().enumerate() {
            assert!(
                scene.nodes[..i]
                    .iter()
                    .all(|other| !node.rect.intersects(other.rect)),
                "overlap at {}",
                node.name
            );
        }
    }

    #[test]
    fn counter_has_one_box_per_node_and_separate_function_and_branch_chains() {
        let sample =
            include_str!("../../../../../examples/content/button-counter/Assets/Counter.vscript");
        let script = VisualScript::parse(sample).unwrap();
        let graph = Diagram::build(&script);
        // Two events, fourteen actions and a function header. No wire
        // crosses from one event to another or from a call to the function.
        assert_eq!(graph.scene.nodes.len(), 17);
        assert_eq!(graph.scene.links.len(), 14);
        for name in ["If → Then", "If → Else", "Repeat → Body"] {
            assert!(graph
                .scene
                .pins
                .iter()
                .any(|pin| pin.name == name && pin.starts_wire));
        }
        for (i, node) in graph.scene.nodes.iter().enumerate() {
            assert!(
                graph.scene.nodes[..i]
                    .iter()
                    .all(|other| !node.rect.intersects(other.rect)),
                "overlap at {}",
                node.name
            );
        }
        assert!(graph
            .scene
            .links
            .iter()
            .any(|link| link.name == "If → Then → Log 2"));
        assert_eq!(graph.cards[6].detail, "presses = 3");
        assert!(graph.scene.nodes[13].name.contains("show_presses"));
        assert!(graph
            .scene
            .links
            .iter()
            .any(|link| link.name.contains("show_presses → Next → Set Scale")));
        assert!(graph
            .scene
            .links
            .iter()
            .any(|link| link.name.contains("Repeat → Body → Move")));
        assert!(graph
            .scene
            .links
            .iter()
            .all(|link| !link.name.contains("→ On ")));

        let mut source: serde_json::Value = serde_json::from_str(sample).unwrap();
        source["events"][1]["actions"][3]["else"] = serde_json::json!([
            {"do": "log", "message": "Keep going", "canvas_position": [-121.5, 403]}
        ]);
        let graph = Diagram::build(&VisualScript::parse(&source.to_string()).unwrap());
        assert_eq!(graph.scene.nodes.len(), 18);
        assert_eq!(graph.scene.links.len(), 15);
        assert_eq!(graph.scene.nodes[13].rect.min, pos2(-121.5, 403.0));
        assert!(graph
            .scene
            .links
            .iter()
            .any(|link| link.name == "If → Else → Log 3"));
    }
}
