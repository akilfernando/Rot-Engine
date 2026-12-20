//! A view of the draft's ordered lists. A box's address only lasts until
//! the next structural change. Layout and selection never enter Undo.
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
}

#[derive(Clone, Copy)]
enum Root {
    Event(usize),
    Function(usize),
    FunctionAction(usize, usize),
}

#[derive(Clone)]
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

    fn entry(&self) -> bool {
        self.steps.is_empty() && !matches!(self.root, Root::FunctionAction(..))
    }
}

struct Card {
    address: Address,
    title: String,
    detail: String,
}

#[derive(Default)]
struct Diagram {
    scene: Scene,
    cards: Vec<Card>,
    // One label per wire. Sequential wires just have an arrow.
    labels: Vec<Option<&'static str>>,
    // First free row in each column of the automatic layout.
    rows: Vec<usize>,
}

impl Diagram {
    fn build(draft: &VisualScript) -> Self {
        let mut diagram = Self::default();
        let columns = ((draft.events.len() + draft.functions.len()) as f32)
            .sqrt()
            .ceil() as usize;
        diagram.rows.resize(columns, 0);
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
            let mut previous = diagram.card(
                col,
                None,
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
            for (i, action) in function.actions.iter().enumerate() {
                previous = diagram.node(
                    action,
                    Address::new(Root::FunctionAction(index, i)),
                    col,
                    Some((previous, None)),
                );
            }
        }
        diagram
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
        let row = self.rows[col];
        self.rows[col] += 1;
        let at = position.map_or_else(
            || pos2(col as f32 * STEP.x, row as f32 * STEP.y),
            Pos2::from,
        );
        let index = self.cards.len();
        self.scene.nodes.push(canvas::Node {
            rect: Rect::from_min_size(at, BOX),
            name: if card.detail.is_empty() {
                card.title.clone()
            } else {
                format!("{} · {}", card.title, card.detail)
            },
            // The shared canvas selects movable boxes. Only selection is
            // consumed here, never a Move or MoveEnd.
            movable: true,
            edge_wires: false,
        });
        self.cards.push(card);
        index
    }

    fn node(
        &mut self,
        node: &Node,
        address: Address,
        col: usize,
        from: Option<(usize, Option<&'static str>)>,
    ) -> usize {
        let row = self.rows[col];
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
        if let Some((source, label)) = from {
            self.connect(source, index, label);
        }
        for (field, arg) in node.args.iter().enumerate() {
            let Some(Arg::Actions(actions)) = arg else {
                continue;
            };
            if actions.is_empty() {
                continue;
            }
            let branch = !self.cards[index].address.entry();
            let lane = if branch { col + 1 } else { col };
            let mut label = None;
            if branch {
                if self.rows.len() <= lane {
                    self.rows.push(0);
                }
                self.rows[lane] = self.rows[lane].max(row);
                let spec = &node.spec.fields[field];
                label = Some(if spec.key == "actions" {
                    Text::VisualScriptBody.plain()
                } else {
                    spec.label
                });
            }
            let mut previous = index;
            for (i, action) in actions.iter().enumerate() {
                let mut path = self.cards[index].address.clone();
                path.steps.push((field, i));
                previous = self.node(action, path, lane, Some((previous, label.take())));
            }
        }
        index
    }

    fn connect(&mut self, from: usize, to: usize, label: Option<&'static str>) {
        let a = self.scene.nodes[from].rect;
        let b = self.scene.nodes[to].rect;
        let path = if label.is_some() {
            let (left, right) = if b.center().x >= a.center().x {
                (a.right_center(), b.left_center())
            } else {
                (a.left_center(), b.right_center())
            };
            let mid = (left.x + right.x) * 0.5;
            Path::Curve([left, pos2(mid, left.y), pos2(mid, right.y), right])
        } else if b.center().y >= a.center().y {
            Path::Line(a.center_bottom(), b.center_top())
        } else {
            Path::Line(a.center_top(), b.center_bottom())
        };
        let via = label.map(|label| format!("{label} → ")).unwrap_or_default();
        self.scene.links.push(canvas::Link {
            path,
            name: format!("{} → {via}{}", self.cards[from].title, self.cards[to].title),
        });
        self.labels.push(label);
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
        let diagram = Diagram::build(draft);
        let size = vec2(ui.available_width(), height);
        let side = SIDE_WIDTH.min(size.x * 0.33);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
            let width = (size.x - side - ui.spacing().item_spacing.x).max(CONTROL_HEIGHT);
            // A text edit commits on blur. Draw its old inspector for the
            // press that moves focus, then show the newly selected node.
            let previous = self.canvas.selected;
            self.draw(ui, vec2(width, height), &diagram);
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
                    let scroll = egui::ScrollArea::both()
                        .id_salt(("graph_fields", selection))
                        .max_height(height)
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
        });
    }

    fn draw(&mut self, ui: &mut egui::Ui, size: Vec2, diagram: &Diagram) {
        let scene = &diagram.scene;
        if self.canvas.fit && self.canvas.selected.is_none() && !scene.nodes.is_empty() {
            self.canvas.select_only(Some(0));
        }
        let (rect, response, _) =
            self.canvas
                .begin(ui, size, scene, Text::VisualScriptGraphCanvas.plain());
        if response.has_focus() && !scene.nodes.is_empty() {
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
        diagram.paint(ui, &self.canvas, rect, hover);
        self.canvas.finish(ui, rect, scene);
        crate::editor_theme::paint_focus_ring(ui, &response);
        let tip = match hover {
            Some(Hit::Node(i)) => scene.nodes[i].name.as_str(),
            Some(Hit::Link(i)) => scene.links[i].name.as_str(),
            None => Text::VisualScriptGraphNavigation.plain(),
        };
        response.on_hover_text(tip);
        #[cfg(test)]
        for (index, _) in scene.nodes.iter().enumerate() {
            remember(
                ui,
                &format!("graph-{index}"),
                ui.make_persistent_id("graph_canvas").with(("node", index)),
            );
        }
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
    fn paint(&self, ui: &egui::Ui, canvas: &Canvas, rect: Rect, hover: Option<Hit>) {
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
            if let Some(label) = self.labels[i] {
                let center = view.point(link.path.middle());
                let font = ui_kit::semibold((TEXT_BODY * z).max(9.0));
                let text = painter.layout_no_wrap(label.into(), font, color);
                let bounds = Rect::from_center_size(center, text.size());
                painter.rect_filled(bounds.expand(SPACE_XXS), RADIUS_CONTROL, colors.field);
                painter.galley(bounds.min, text, color);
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            graph.labels.iter().flatten().copied().collect::<Vec<_>>(),
            ["Then", "Body"]
        );
        for (i, node) in graph.scene.nodes.iter().enumerate() {
            assert!(
                graph.scene.nodes[..i]
                    .iter()
                    .all(|other| !node.rect.intersects(other.rect)),
                "overlap at {}",
                node.name
            );
        }
        assert_eq!(graph.cards[6].detail, "presses = 3");
        assert!(graph.scene.nodes[13].name.contains("show_presses"));
        assert!(graph
            .scene
            .links
            .iter()
            .any(|link| link.name.contains("show_presses → Set Scale")));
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
            .any(|link| link.name == "If → Else → Log"));
    }
}
