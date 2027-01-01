//! A material form owns one canvas draft. Only its explicit Apply can publish.
use super::graph_canvas::{self, Canvas, Event, Source};
use super::{combo_focus::ComboFocus, component_field};
use crate::{editor_theme, strings::Text, ui_kit, ui_kit::tokens::*};
use eframe::egui::{self, Pos2, Rect, Vec2};
use rot_scene::{
    MaterialGraph, MaterialGraphError, MaterialNode, MaterialNodeKind, MaterialPort,
    MaterialTextureChannel, MaterialTextureSlot, MaterialValueType, MAX_MATERIAL_GRAPH_NODES,
};
use std::collections::HashMap;

#[path = "material_graph_node_preview.rs"]
pub(super) mod node_preview;
pub(super) use node_preview::Inputs as PreviewInputs;

#[path = "material_graph_variants.rs"]
mod variants;
pub(super) use variants::check_shared;

#[path = "material_graph_function.rs"]
mod function;
pub(super) use function::{FunctionFile, FunctionMode};

const CARD_WIDTH: f32 = 168.0;
const CARD_TITLE: f32 = CONTROL_HEIGHT;
const PORT_ROW: f32 = CONTROL_HEIGHT;

pub(super) enum Action {
    Apply,
    Cancel,
    /// Open the function file the Function node at this index places.
    EditFunction(usize),
}

pub(super) struct Draft {
    pub(super) graph: MaterialGraph,
    pub(super) error: Option<String>,
    /// View, selection and gestures; the selected node's settings show.
    canvas: Canvas,
    search: String,
    /// Whether the material's Alpha Mode is Blend or Mask, so Opacity applies.
    opacity_applies: bool,
    node_preview: node_preview::NodePreview,
    /// The project's function files, for Add Node and the Function cards.
    functions: Vec<FunctionFile>,
    /// Set while a function file is open in the canvas: `graph` then holds
    /// the function's nodes.
    function: Option<Box<FunctionMode>>,
    /// The Function node whose Edit Function… was pressed this frame.
    edit_function: Option<usize>,
}

impl Draft {
    pub(super) fn new(graph: MaterialGraph) -> Self {
        let selected = graph
            .nodes
            .iter()
            .position(|node| matches!(node.kind, MaterialNodeKind::Output { .. }))
            .or_else(|| (!graph.nodes.is_empty()).then_some(0));
        let mut canvas = Canvas::default();
        canvas.select_only(selected);
        Self {
            graph,
            error: None,
            canvas,
            search: String::new(),
            opacity_applies: false,
            node_preview: Default::default(),
            functions: Vec::new(),
            function: None,
            edit_function: None,
        }
    }

    #[cfg(test)]
    pub(super) fn select(&mut self, index: Option<usize>) {
        self.canvas.select_only(index);
    }

    #[cfg(test)]
    pub(super) fn node_preview(&self) -> &node_preview::NodePreview {
        &self.node_preview
    }

    pub(super) fn report(&mut self, error: MaterialGraphError) {
        if let Some(index) = error
            .node
            .as_ref()
            .and_then(|id| self.graph.nodes.iter().position(|node| node.id == *id))
        {
            self.canvas.select_only(Some(index));
        }
        self.error = Some(error.to_string());
    }

    /// `opacity_applies` is whether the material's Alpha Mode is Blend or Mask.
    /// `preview` draws the material preview above the node inspector,
    /// `inputs` are what the selected node's preview reads and `functions`
    /// are the project's function files.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        opacity_applies: bool,
        inputs: &PreviewInputs,
        functions: &[FunctionFile],
        preview: &mut dyn FnMut(&mut egui::Ui),
    ) -> Option<Action> {
        self.opacity_applies = opacity_applies;
        functions.clone_into(&mut self.functions);
        self.edit_function = None;
        ui.set_width((ui.ctx().content_rect().width() - 6.0 * SPACE_L).clamp(360.0, 1160.0));
        match &self.function {
            Some(function) => ui.heading(format!(
                "{} · {}",
                Text::MaterialFunctionTitle.plain(),
                function.name
            )),
            None => ui.heading(Text::MaterialGraphTitle.plain()),
        };
        ui.horizontal(|ui| {
            if let Some(kind) = self.add_menu(ui) {
                self.add_node(kind);
            }
            if ui_kit::button(ui, Text::MaterialGraphFit.plain())
                .on_hover_text(Text::MaterialGraphFitTip.plain())
                .clicked()
            {
                self.canvas.fit = true;
            }
        });
        let height = (ui.ctx().content_rect().height() - 7.0 * CONTROL_HEIGHT).max(260.0);
        let width = ui.available_width();
        if width >= 660.0 {
            ui.horizontal_top(|ui| {
                self.canvas(ui, egui::vec2(width - 255.0, height));
                ui.allocate_ui_with_layout(
                    egui::vec2(240.0, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(240.0);
                        preview(ui);
                        self.show_node_preview(ui, inputs);
                        egui::ScrollArea::vertical()
                            .max_height(height)
                            .show(ui, |ui| self.inspector(ui, inputs));
                    },
                );
            });
        } else {
            self.canvas(ui, egui::vec2(width, height * 0.56));
            preview(ui);
            self.show_node_preview(ui, inputs);
            egui::ScrollArea::vertical()
                .max_height(height * 0.44)
                .show(ui, |ui| self.inspector(ui, inputs));
        }
        if let Some(error) = &self.error {
            ui_kit::status_warning(ui, error).on_hover_text(error);
        }
        let in_function = self.function.is_some();
        let action = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let apply = if in_function {
                    editor_theme::primary_button(ui, Text::MaterialFunctionApply.plain())
                        .on_hover_text(Text::MaterialFunctionApplyTip.plain())
                } else {
                    editor_theme::primary_button(ui, Text::MaterialGraphApply.plain())
                };
                if apply.clicked() {
                    Some(Action::Apply)
                } else if ui_kit::button(ui, Text::ComponentCancel.plain()).clicked() {
                    Some(Action::Cancel)
                } else {
                    None
                }
            })
            .inner;
        action.or(self.edit_function.take().map(Action::EditFunction))
    }

    /// The selected node's preview. In a function, its inputs read 0.
    fn show_node_preview(&mut self, ui: &mut egui::Ui, inputs: &PreviewInputs) {
        let graph = function::preview_graph(&self.graph);
        self.node_preview
            .show(ui, &graph, self.canvas.selected, inputs);
        if self.function.is_some() {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(Text::MaterialFunctionPreviewInputs.plain()).weak(),
                )
                .wrap(),
            );
        }
    }

    fn add_menu(&mut self, ui: &mut egui::Ui) -> Option<MaterialNodeKind> {
        let trigger = ui.add_enabled(
            self.graph.nodes.len() < MAX_MATERIAL_GRAPH_NODES,
            egui::Button::new(Text::MaterialGraphAddNode.plain())
                .min_size(egui::vec2(MIN_HIT, CONTROL_HEIGHT)),
        );
        if trigger.clicked() {
            self.search.clear();
        }
        let selected = egui::Popup::menu(&trigger)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(Text::MaterialGraphSearch.plain()),
                );
                search.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::TextInput,
                        search.enabled(),
                        Text::MaterialGraphSearch.plain(),
                    )
                });
                if trigger.clicked() {
                    search.request_focus();
                }
                component_field::remember_input(&search);
                let accept = (search.has_focus() || search.lost_focus())
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let query = self.search.trim().to_lowercase();
                // A function holds no Output; a material holds one.
                let has_output = self.function.is_some()
                    || self
                        .graph
                        .nodes
                        .iter()
                        .any(|node| matches!(node.kind, MaterialNodeKind::Output { .. }));
                let mut first = None;
                // The list scrolls when it is taller than most of the window.
                let height = (ui.ctx().content_rect().height() * 0.6).max(160.0);
                let groups = self.add_groups();
                let chosen = egui::ScrollArea::vertical()
                    .max_height(height)
                    .min_scrolled_height(height)
                    .show(ui, |ui| {
                        for (group, kinds) in groups {
                            let shown: Vec<_> = kinds
                                .into_iter()
                                .filter(|(name, kind)| {
                                    name.to_lowercase().contains(&query)
                                        && !(has_output
                                            && matches!(kind, MaterialNodeKind::Output { .. }))
                                })
                                .collect();
                            if shown.is_empty() {
                                continue;
                            }
                            if let Some(group) = group {
                                ui.add(
                                    egui::Label::new(egui::RichText::new(group.plain()).weak())
                                        .selectable(false),
                                );
                            } else {
                                ui.separator();
                            }
                            for (name, kind) in shown {
                                let mut button = ui_kit::button(ui, &name);
                                if let Some(tip) = kind_tip(&kind) {
                                    button = button.on_hover_text(tip.plain());
                                }
                                if button.clicked() {
                                    ui.close();
                                    return Some(kind);
                                }
                                first.get_or_insert(kind);
                            }
                        }
                        None
                    })
                    .inner;
                if chosen.is_some() {
                    chosen
                } else if accept && first.is_some() {
                    ui.close();
                    first
                } else {
                    None
                }
            })
            .and_then(|popup| popup.inner);
        if selected.is_some() {
            trigger.request_focus();
        }
        selected
    }

    fn add_node(&mut self, kind: MaterialNodeKind) {
        // IDs are plain words and digits: a Function node's ID is the
        // prefix of its expanded nodes' IDs.
        let id = (1..)
            .map(|index| format!("node-{index}"))
            .find(|id| self.graph.nodes.iter().all(|node| node.id != *id))
            .expect("the material graph has a bounded node count");
        let position =
            (-self.canvas.pan / self.canvas.zoom + egui::vec2(SPACE_L, SPACE_L)).to_pos2();
        let mut position = [position.x, position.y];
        while self
            .graph
            .nodes
            .iter()
            .any(|node| node.position == position)
        {
            position[0] += SPACE_L;
            position[1] += SPACE_L;
        }
        self.graph.nodes.push(MaterialNode { id, position, kind });
        self.canvas.select_only(Some(self.graph.nodes.len() - 1));
        self.error = None;
    }

    fn inspector(&mut self, ui: &mut egui::Ui, inputs: &PreviewInputs) {
        if self.function.is_some() && self.function_inspector(ui) {
            self.error = None;
        }
        let filter = self
            .canvas
            .selected
            .filter(|&index| index < self.graph.nodes.len());
        let current = filter.map(|index| self.node_name(&self.graph.nodes[index]));
        picker(
            ui,
            "graph_selected_node",
            Text::MaterialGraphNode.plain(),
            current.as_deref().unwrap_or("—"),
            |ui| {
                let mut chosen = None;
                for (index, node) in self.graph.nodes.iter().enumerate() {
                    if option(
                        ui,
                        self.canvas.selected == Some(index),
                        self.node_name(node),
                    ) {
                        chosen = Some(index);
                        break;
                    }
                }
                if chosen.is_some() {
                    self.canvas.select_only(chosen);
                }
                chosen.is_some()
            },
        );
        let Some(index) = self
            .canvas
            .selected
            .filter(|&index| index < self.graph.nodes.len())
        else {
            return;
        };
        let mut changed = false;
        ui.push_id(index, |ui| {
            changed |= self.function_node_fields(ui, index);
            for (port, _) in self.graph.nodes[index].kind.ports().into_owned() {
                changed |= self.input_picker(ui, index, port);
            }
            // A function cannot expose a parameter, so its Floats have none.
            let exposes = self.function.is_none();
            let node = &mut self.graph.nodes[index];
            changed |= match &mut node.kind {
                MaterialNodeKind::Float { value, parameter } => {
                    float_fields(ui, value, exposes.then_some(parameter))
                }
                MaterialNodeKind::Power { exponent, .. } => {
                    number_row(ui, Text::MaterialGraphExponent, exponent)
                }
                MaterialNodeKind::Fresnel { default_power, .. } => {
                    number_row(ui, Text::MaterialGraphDefaultPower, default_power)
                }
                MaterialNodeKind::GradientNoise { scale, .. }
                | MaterialNodeKind::Voronoi { scale, .. } => {
                    number_row(ui, Text::MaterialGraphScale, scale)
                }
                MaterialNodeKind::NormalFromHeight {
                    default_strength, ..
                } => number_row(ui, Text::MaterialGraphDefaultStrength, default_strength),
                MaterialNodeKind::SharedValue { name, value_type } => {
                    variants::shared_fields(ui, name, value_type, inputs.shared.as_deref())
                }
                MaterialNodeKind::Switch { name, default, .. } => {
                    variants::switch_fields(ui, name, default)
                }
                MaterialNodeKind::Clamp { min, max, .. } => {
                    number_row(ui, Text::MaterialGraphMin, min)
                        | number_row(ui, Text::MaterialGraphMax, max)
                }
                MaterialNodeKind::Smoothstep { edge0, edge1, .. } => {
                    number_row(ui, Text::MaterialGraphEdge0, edge0)
                        | number_row(ui, Text::MaterialGraphEdge1, edge1)
                }
                MaterialNodeKind::Color { value, parameter } => {
                    let changed = ui_kit::property_row_with_label(
                        ui,
                        Text::MaterialGraphColor.plain(),
                        |ui, label| component_field::rgb(ui, value).labelled_by(label).changed(),
                    );
                    let exposed = exposes.then_some(parameter).is_some_and(|parameter| {
                        parameter_field(ui, parameter, Text::MaterialGraphColorParameterTip)
                    });
                    changed | exposed
                }
                MaterialNodeKind::SampleTexture { slot, channel, .. } => {
                    sample_fields(ui, slot, channel)
                }
                _ => false,
            };
            for (coordinate, label) in node
                .position
                .iter_mut()
                .zip([Text::MaterialGraphPositionX, Text::MaterialGraphPositionY])
            {
                ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
                    changed |=
                        component_field::number(ui, coordinate, label, 1.0, -f32::MAX..=f32::MAX)
                            .labelled_by(label_id)
                            .changed();
                });
            }
        });
        if ui_kit::button(ui, Text::MaterialGraphDelete.plain()).clicked() {
            let id = self.graph.nodes.remove(index).id;
            self.canvas.select_only(
                (index < self.graph.nodes.len())
                    .then_some(index)
                    .or_else(|| self.graph.nodes.len().checked_sub(1)),
            );
            self.disconnect(&id);
            self.canvas.cancel();
            changed = true;
        }
        if changed {
            self.error = None;
        }
    }

    /// Remove every wire from node `id`, and the function's output if it
    /// read that node.
    fn disconnect(&mut self, id: &str) {
        for node in &mut self.graph.nodes {
            for (port, _) in node.kind.ports().into_owned() {
                if node.kind.input(port) == Some(id) {
                    node.kind.set_input(port, None);
                }
            }
        }
        if let Some(function) = &mut self.function {
            if function.output.source.as_deref() == Some(id) {
                function.output.source = None;
            }
        }
    }

    fn input_picker(&mut self, ui: &mut egui::Ui, target: usize, port: MaterialPort) -> bool {
        let types = self.graph.output_types();
        let current = self.graph.nodes[target].kind.input(port);
        let kind = &self.graph.nodes[target].kind;
        let disconnected = match kind {
            _ if !kind.input_is_optional(port) => Text::MaterialGraphNoSource,
            MaterialNodeKind::Output { .. } => Text::MaterialGraphMaterialValue,
            MaterialNodeKind::Fresnel { .. } => Text::MaterialGraphDefaultPower,
            MaterialNodeKind::NormalFromHeight { .. } => Text::MaterialGraphDefaultStrength,
            _ => Text::MaterialGraphMeshUv,
        }
        .plain();
        let current_name = current
            .and_then(|id| self.graph.nodes.iter().find(|node| node.id == id))
            .map(|node| self.node_name(node));
        let mut selection = current;
        let label = self.port_label(&types, target, port);
        let salt = match port {
            MaterialPort::Input(number) => format!("graph_function_input_{number}"),
            _ => port_name(port).to_owned(),
        };
        picker(
            ui,
            &salt,
            &label,
            current_name.as_deref().or(current).unwrap_or(disconnected),
            |ui| {
                if option(ui, current.is_none(), Text::MaterialGraphDisconnect.plain()) {
                    selection = None;
                    return true;
                }
                for (index, node) in self.graph.nodes.iter().enumerate() {
                    if index != target
                        && types[index]
                            .is_some_and(|ty| self.graph.accepts(&types, target, port, ty))
                        && option(ui, current == Some(node.id.as_str()), self.node_name(node))
                    {
                        selection = Some(&node.id);
                        return true;
                    }
                }
                false
            },
        );
        if selection != current {
            let source = selection.map(str::to_owned);
            self.graph.nodes[target].kind.set_input(port, source);
            return true;
        }
        false
    }

    /// The nodes, ports and wires as the shared canvas sees them, and for
    /// each wire the node and port it feeds.
    fn scene(&self) -> (graph_canvas::Scene, Vec<(usize, MaterialPort)>) {
        let indexes: HashMap<_, _> = self
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.as_str(), i))
            .collect();
        let names: Vec<_> = self
            .graph
            .nodes
            .iter()
            .map(|node| self.node_name(node))
            .collect();
        let pin_name = |node: usize, pin: &str| {
            Text::GraphPinName
                .plain()
                .replace("{node}", &names[node])
                .replace("{pin}", pin)
        };
        let mut scene = graph_canvas::Scene::default();
        let mut feeds = Vec::new();
        for (index, node) in self.graph.nodes.iter().enumerate() {
            scene.nodes.push(graph_canvas::Node {
                rect: node_rect(node),
                name: names[index].clone(),
                edge_wires: false,
                movable: true,
            });
            for (row, &(port, _)) in node.kind.ports().iter().enumerate() {
                let label = match port {
                    MaterialPort::Input(_) => node.kind.port_label(port).to_string(),
                    _ => port_name(port).to_owned(),
                };
                scene.pins.push(graph_canvas::Pin {
                    node: index,
                    at: input_at(node, row),
                    name: pin_name(index, &label),
                    starts_wire: false,
                });
                let Some(&source) = node.kind.input(port).and_then(|id| indexes.get(id)) else {
                    continue;
                };
                if let Some(points) = graph_canvas::wire_path(
                    output_at(&self.graph.nodes[source]),
                    input_at(node, row),
                ) {
                    scene.links.push(graph_canvas::Link {
                        path: graph_canvas::Path::Curve(points),
                        name: Text::GraphLinkName
                            .plain()
                            .replace("{from}", &names[source])
                            .replace("{to}", &pin_name(index, &label)),
                    });
                    feeds.push((index, port));
                }
            }
            if node.kind.output_type().is_some() {
                scene.pins.push(graph_canvas::Pin {
                    node: index,
                    at: output_at(node),
                    name: pin_name(index, Text::GraphOutputPin.plain()),
                    starts_wire: true,
                });
            }
        }
        (scene, feeds)
    }

    fn canvas(&mut self, ui: &mut egui::Ui, size: Vec2) {
        let (scene, feeds) = self.scene();
        let title = match &self.function {
            Some(_) => Text::MaterialFunctionTitle,
            None => Text::MaterialGraphTitle,
        };
        let (rect, _, events) = self.canvas.begin(ui, size, &scene, title.plain());
        for event in events {
            match event {
                Event::Move(movement) => {
                    for &index in &self.canvas.nodes {
                        let Some(node) = self.graph.nodes.get_mut(index) else {
                            continue;
                        };
                        let next = [node.position[0] + movement.x, node.position[1] + movement.y];
                        if next.into_iter().all(f32::is_finite) {
                            node.position = next;
                        }
                    }
                }
                Event::Connect {
                    from: Source::Pin(pin),
                    at,
                    ..
                } => self.drop_wire(rect, at, scene.pins[pin].node),
                Event::Delete => self.delete_selection(&feeds),
                Event::MoveEnd(_) | Event::Connect { .. } | Event::DoubleClick { .. } => {}
            }
        }
        let painter = ui.painter_at(rect);
        let colors = editor_theme::colors(ui);
        let view = self.view(rect);
        let indexes: HashMap<_, _> = self
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.as_str(), i))
            .collect();
        let port_color = |ty| match ty {
            MaterialValueType::Float => colors.axis[2],
            MaterialValueType::Color => colors.success,
        };
        let types = self.graph.output_types();
        let selected_feed = self.canvas.link.and_then(|link| feeds.get(link)).copied();
        for (index, node) in self.graph.nodes.iter().enumerate() {
            for (row, &(port, _)) in node.kind.ports().iter().enumerate() {
                if let Some(&source) = node.kind.input(port).and_then(|id| indexes.get(id)) {
                    graph_canvas::wire(
                        &painter,
                        view.output(&self.graph.nodes[source]),
                        view.input(node, row),
                        if selected_feed == Some((index, port)) {
                            colors.accent
                        } else {
                            port_color(self.graph.port_type(&types, index, port))
                        },
                    );
                }
            }
        }
        let zoom = self.canvas.zoom;
        let font = |size: f32| egui::FontId::proportional((size * zoom).max(6.0));
        for (index, node) in self.graph.nodes.iter().enumerate() {
            let bounds = view.bounds(node);
            if !bounds.intersects(rect) {
                continue;
            }
            painter.rect(
                bounds,
                RADIUS_CONTROL,
                colors.raised,
                egui::Stroke::new(
                    1.0,
                    if self.canvas.is_selected(index) {
                        colors.accent
                    } else {
                        colors.control_border
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                bounds.min + view.scaled(SPACE_S, SPACE_XS),
                egui::Align2::LEFT_TOP,
                self.card_title(&node.kind),
                font(13.0),
                colors.text,
            );
            for (row, &(port, _)) in node.kind.ports().iter().enumerate() {
                let pos = view.input(node, row);
                let ty = self.graph.port_type(&types, index, port);
                painter.circle_filled(pos, (SPACE_XS * zoom).max(2.0), port_color(ty));
                painter.text(
                    pos + view.scaled(SPACE_S, 0.0),
                    egui::Align2::LEFT_CENTER,
                    self.port_label(&types, index, port),
                    font(12.0),
                    colors.secondary,
                );
            }
            if let Some(ty) = types[index] {
                let pos = view.output(node);
                painter.circle_filled(pos, (SPACE_XS * zoom).max(2.0), port_color(ty));
                painter.text(
                    pos - view.scaled(SPACE_S, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    self.type_detail(index, ty),
                    font(12.0),
                    colors.secondary,
                );
            }
        }
        if let (Some(Source::Pin(pin)), Some(pointer)) = (
            self.canvas.pending_wire(),
            ui.input(|input| input.pointer.interact_pos()),
        ) {
            let source = scene.pins[pin].node;
            if let (Some(node), Some(Some(ty))) = (self.graph.nodes.get(source), types.get(source))
            {
                graph_canvas::wire(&painter, view.output(node), pointer, port_color(*ty));
            }
        }
        self.canvas.finish(ui, rect, &scene);
    }

    /// Delete the selected wire, or every selected node and its wires.
    fn delete_selection(&mut self, feeds: &[(usize, MaterialPort)]) {
        if let Some(&(target, port)) = self.canvas.link.and_then(|link| feeds.get(link)) {
            self.graph.nodes[target].kind.set_input(port, None);
            self.canvas.select_only(Some(target));
            self.error = None;
            return;
        }
        let doomed: Vec<_> = self.canvas.nodes.iter().rev().copied().collect();
        for index in doomed {
            if index < self.graph.nodes.len() {
                let id = self.graph.nodes.remove(index).id;
                self.disconnect(&id);
            }
        }
        self.canvas.select_only(None);
        self.canvas.cancel();
        self.error = None;
    }

    fn drop_wire(&mut self, rect: Rect, pointer: Pos2, source: usize) {
        let view = self.view(rect);
        let nodes = &self.graph.nodes;
        let types = self.graph.output_types();
        let Some(ty) = types[source] else {
            return;
        };
        let destination = nodes.iter().enumerate().rev().find_map(|(index, node)| {
            node.kind
                .ports()
                .iter()
                .enumerate()
                .find(|(row, (port, _))| {
                    index != source
                        && self.graph.accepts(&types, index, *port, ty)
                        && view.near(pointer, view.input(node, *row))
                })
                .map(|(_, (port, _))| (index, *port))
        });
        if let Some((index, port)) = destination {
            let id = nodes[source].id.clone();
            self.graph.nodes[index].kind.set_input(port, Some(id));
            self.canvas.select_only(Some(index));
            self.error = None;
        }
    }

    fn view(&self, rect: Rect) -> View {
        View(self.canvas.view(rect))
    }
}

/// The shared view with the places of a material node's card and ports.
struct View(graph_canvas::View);

impl View {
    fn scaled(&self, x: f32, y: f32) -> Vec2 {
        self.0.scaled(x, y)
    }

    fn bounds(&self, node: &MaterialNode) -> Rect {
        self.0.rect(node_rect(node))
    }

    fn input(&self, node: &MaterialNode, row: usize) -> Pos2 {
        self.0.point(input_at(node, row))
    }

    fn output(&self, node: &MaterialNode) -> Pos2 {
        self.0.point(output_at(node))
    }

    fn near(&self, a: Pos2, b: Pos2) -> bool {
        self.0.near(a, b)
    }
}

/// A node's card in graph units.
fn node_rect(node: &MaterialNode) -> Rect {
    Rect::from_min_size(
        egui::pos2(node.position[0], node.position[1]),
        egui::vec2(
            CARD_WIDTH,
            CARD_TITLE + PORT_ROW * (node.kind.ports().len() + 1) as f32,
        ),
    )
}

/// Input `row`'s port in graph units.
fn input_at(node: &MaterialNode, row: usize) -> Pos2 {
    node_rect(node).left_top() + egui::vec2(0.0, CARD_TITLE + PORT_ROW * (row as f32 + 0.5))
}

/// The output port in graph units.
fn output_at(node: &MaterialNode) -> Pos2 {
    node_rect(node).right_bottom() - egui::vec2(0.0, PORT_ROW * 0.5)
}

fn picker(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    current: &str,
    draw: impl FnOnce(&mut egui::Ui) -> bool,
) {
    ui_kit::property_row_with_label(ui, label, |ui, label_id| {
        let focus = ComboFocus::capture(ui, salt);
        let result = egui::ComboBox::from_id_salt(salt)
            .selected_text(current)
            .truncate()
            .width(ui.available_width().max(MIN_HIT))
            .show_ui(ui, draw);
        focus.restore(ui, &result.response, result.inner.unwrap_or(false));
        result.response.labelled_by(label_id).on_hover_text(current);
    });
}

fn option(ui: &mut egui::Ui, selected: bool, text: impl Into<egui::WidgetText>) -> bool {
    if ui
        .add(egui::Button::selectable(selected, text).truncate())
        .clicked()
    {
        ui.close();
        true
    } else {
        false
    }
}

/// A Float's value and, where the graph can expose it, its parameter name.
fn float_fields(
    ui: &mut egui::Ui,
    value: &mut f32,
    parameter: Option<&mut Option<String>>,
) -> bool {
    let text = Text::MaterialGraphFloatValue;
    let value_changed = ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        component_field::number(ui, value, text, 0.05, -f32::MAX..=f32::MAX)
            .labelled_by(label)
            .changed()
    });
    let Some(parameter) = parameter else {
        return value_changed;
    };
    parameter_field(ui, parameter, Text::MaterialGraphParameterTip) | value_changed
}

/// The name a Float or Color is exposed under; empty for a constant.
/// Returns whether the name changed.
fn parameter_field(ui: &mut egui::Ui, parameter: &mut Option<String>, tip: Text) -> bool {
    let mut name = parameter.clone().unwrap_or_default();
    ui_kit::property_row_with_label(ui, Text::MaterialGraphParameter.plain(), |ui, label| {
        let width = ui.available_width();
        component_field::text(ui, &mut name, |edit| {
            edit.desired_width(width).clip_text(true).char_limit(64)
        })
        .labelled_by(label)
        .on_hover_text(tip.plain());
    });
    let name = name.trim();
    let next = (!name.is_empty()).then_some(name);
    if next != parameter.as_deref() {
        *parameter = next.map(str::to_owned);
        true
    } else {
        false
    }
}

/// Slot and Channel pickers of a Sample Texture node.
fn sample_fields(
    ui: &mut egui::Ui,
    slot: &mut MaterialTextureSlot,
    channel: &mut MaterialTextureChannel,
) -> bool {
    let mut changed = false;
    picker(
        ui,
        "graph_texture_slot",
        Text::MaterialGraphSlot.plain(),
        slot.label(),
        |ui| {
            for choice in MaterialTextureSlot::ALL {
                if option(ui, *slot == choice, choice.label()) {
                    changed |= *slot != choice;
                    *slot = choice;
                    return true;
                }
            }
            false
        },
    );
    picker(
        ui,
        "graph_texture_channel",
        Text::MaterialGraphChannel.plain(),
        channel.label(),
        |ui| {
            for choice in MaterialTextureChannel::ALL {
                if option(ui, *channel == choice, choice.label()) {
                    changed |= *channel != choice;
                    *channel = choice;
                    return true;
                }
            }
            false
        },
    );
    changed
}

/// The Add Node menu: each group's heading and new nodes, Output last
/// under a separator.
fn kind_groups() -> [(Option<Text>, Vec<MaterialNodeKind>); 6] {
    use MaterialNodeKind::*;
    [
        (
            Some(Text::MaterialGraphSources),
            vec![
                UvU,
                UvV,
                WorldX,
                WorldY,
                WorldZ,
                Time,
                Fresnel {
                    power: None,
                    default_power: rot_scene::DEFAULT_FRESNEL_POWER,
                },
                Float {
                    value: 0.5,
                    parameter: None,
                },
                Color {
                    value: [1.0; 3],
                    parameter: None,
                },
                BaseColor,
                SharedValue {
                    name: String::new(),
                    value_type: MaterialValueType::Float,
                },
            ],
        ),
        (
            Some(Text::MaterialGraphMaths),
            vec![
                Add { a: None, b: None },
                Subtract { a: None, b: None },
                Multiply { a: None, b: None },
                Divide { a: None, b: None },
                OneMinus { value: None },
                Fract { value: None },
                Sine { value: None },
                Power {
                    value: None,
                    exponent: 2.0,
                },
                Clamp {
                    value: None,
                    min: 0.0,
                    max: 1.0,
                },
                Step {
                    edge: None,
                    value: None,
                },
                Smoothstep {
                    value: None,
                    edge0: 0.0,
                    edge1: 1.0,
                },
                Mix {
                    a: None,
                    b: None,
                    weight: None,
                },
                Switch {
                    name: "detail".into(),
                    default: true,
                    on: None,
                    off: None,
                },
            ],
        ),
        (
            Some(Text::MaterialGraphNoise),
            vec![
                GradientNoise {
                    u: None,
                    v: None,
                    scale: rot_scene::DEFAULT_NOISE_SCALE,
                },
                Voronoi {
                    u: None,
                    v: None,
                    scale: rot_scene::DEFAULT_NOISE_SCALE,
                },
            ],
        ),
        (
            Some(Text::MaterialGraphNormals),
            vec![NormalFromHeight {
                height: None,
                strength: None,
                default_strength: rot_scene::DEFAULT_NORMAL_STRENGTH,
            }],
        ),
        (
            Some(Text::MaterialGraphTexture),
            vec![SampleTexture {
                slot: MaterialTextureSlot::A,
                channel: MaterialTextureChannel::Color,
                u: None,
                v: None,
            }],
        ),
        (
            None,
            vec![Output {
                color: None,
                emission: None,
                roughness: None,
                metallic: None,
                opacity: None,
                vertex_offset: None,
                coat: None,
                normal: None,
            }],
        ),
    ]
}

/// The Add Node menu's hover text for a node whose name needs one.
fn kind_tip(kind: &MaterialNodeKind) -> Option<Text> {
    Some(match kind {
        MaterialNodeKind::Sine { .. } => Text::MaterialGraphSineTip,
        MaterialNodeKind::Fresnel { .. } => Text::MaterialGraphFresnelTip,
        MaterialNodeKind::GradientNoise { .. } => Text::MaterialGraphGradientNoiseTip,
        MaterialNodeKind::Voronoi { .. } => Text::MaterialGraphVoronoiTip,
        MaterialNodeKind::NormalFromHeight { .. } => Text::MaterialGraphNormalFromHeightTip,
        MaterialNodeKind::SharedValue { .. } => Text::MaterialGraphSharedValueTip,
        MaterialNodeKind::Switch { .. } => Text::MaterialGraphSwitchTip,
        _ => return None,
    })
}

fn kind_name(kind: &MaterialNodeKind) -> &'static str {
    use MaterialNodeKind::*;
    match kind {
        UvU => Text::MaterialGraphUvU,
        UvV => Text::MaterialGraphUvV,
        SampleTexture { .. } => Text::MaterialGraphSampleTexture,
        Time => Text::MaterialGraphTime,
        Float { .. } => Text::MaterialGraphFloat,
        Color { .. } => Text::MaterialGraphColor,
        BaseColor => Text::MaterialGraphBaseColor,
        Add { .. } => Text::MaterialGraphAdd,
        Multiply { .. } => Text::MaterialGraphMultiply,
        Fract { .. } => Text::MaterialGraphFract,
        Step { .. } => Text::MaterialGraphStep,
        Mix { .. } => Text::MaterialGraphMix,
        Subtract { .. } => Text::MaterialGraphSubtract,
        Divide { .. } => Text::MaterialGraphDivide,
        OneMinus { .. } => Text::MaterialGraphOneMinus,
        Sine { .. } => Text::MaterialGraphSine,
        Power { .. } => Text::MaterialGraphPower,
        Clamp { .. } => Text::MaterialGraphClamp,
        Smoothstep { .. } => Text::MaterialGraphSmoothstep,
        WorldX => Text::MaterialGraphWorldX,
        WorldY => Text::MaterialGraphWorldY,
        WorldZ => Text::MaterialGraphWorldZ,
        Fresnel { .. } => Text::MaterialGraphFresnel,
        GradientNoise { .. } => Text::MaterialGraphGradientNoise,
        Voronoi { .. } => Text::MaterialGraphVoronoi,
        NormalFromHeight { .. } => Text::MaterialGraphNormalFromHeight,
        SharedValue { .. } => Text::MaterialGraphSharedValue,
        Switch { .. } => Text::MaterialGraphSwitch,
        Output { .. } => Text::MaterialGraphOutput,
        FunctionInput { .. } => Text::MaterialGraphFunctionInput,
        Function { .. } => Text::MaterialGraphFunction,
    }
    .plain()
}

fn type_name(ty: MaterialValueType) -> &'static str {
    match ty {
        MaterialValueType::Float => Text::MaterialGraphFloat,
        MaterialValueType::Color => Text::MaterialGraphColor,
    }
    .plain()
}

fn port_name(port: MaterialPort) -> &'static str {
    match port {
        MaterialPort::A => Text::MaterialGraphPortA,
        MaterialPort::B => Text::MaterialGraphPortB,
        MaterialPort::Edge => Text::MaterialGraphPortEdge,
        MaterialPort::Value => Text::MaterialGraphFloatValue,
        MaterialPort::Weight => Text::MaterialGraphPortWeight,
        MaterialPort::Color => Text::MaterialGraphColor,
        MaterialPort::U => Text::MaterialGraphPortU,
        MaterialPort::V => Text::MaterialGraphPortV,
        MaterialPort::Emission => Text::MaterialGraphPortEmission,
        MaterialPort::Roughness => Text::MaterialGraphPortRoughness,
        MaterialPort::Metallic => Text::MaterialGraphPortMetallic,
        MaterialPort::Opacity => Text::MaterialGraphPortOpacity,
        MaterialPort::Power => Text::MaterialGraphPortPower,
        MaterialPort::VertexOffset => Text::MaterialGraphPortVertexOffset,
        MaterialPort::Coat => Text::MaterialGraphPortCoat,
        MaterialPort::Normal => Text::MaterialGraphPortNormal,
        MaterialPort::Height => Text::MaterialGraphPortHeight,
        MaterialPort::Strength => Text::MaterialGraphPortStrength,
        MaterialPort::On => Text::MaterialGraphPortOn,
        MaterialPort::Off => Text::MaterialGraphPortOff,
        MaterialPort::Input(_) => Text::MaterialGraphFunctionInput,
    }
    .plain()
}

impl Draft {
    /// The name of type `ty` on node `index`, or for a generic node with
    /// nothing connected, that it takes either type.
    fn type_detail(&self, index: usize, ty: MaterialValueType) -> &'static str {
        let kind = &self.graph.nodes[index].kind;
        let open = kind
            .ports()
            .iter()
            .all(|&(port, _)| kind.input(port).is_none());
        if kind.is_generic() && open {
            Text::MaterialGraphAnyType.plain()
        } else {
            type_name(ty)
        }
    }

    /// A port's name and type, or for Opacity on an Opaque material, that
    /// it has no effect there.
    fn port_label(
        &self,
        types: &[Option<MaterialValueType>],
        index: usize,
        port: MaterialPort,
    ) -> String {
        let detail = if port == MaterialPort::Opacity && !self.opacity_applies {
            Text::MaterialGraphBlendOrMaskOnly.plain()
        } else {
            self.type_detail(index, self.graph.port_type(types, index, port))
        };
        let name = match port {
            MaterialPort::Input(_) => self.graph.nodes[index].kind.port_label(port),
            _ => port_name(port),
        };
        format!("{name} · {detail}")
    }
}

/// One number row of a node's settings.
fn number_row(ui: &mut egui::Ui, text: Text, value: &mut f32) -> bool {
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        component_field::number(ui, value, text, 0.05, -f32::MAX..=f32::MAX)
            .labelled_by(label)
            .changed()
    })
}

/// The canvas's view and selection, as the draft's own fields before the
/// canvas was shared.
#[cfg(test)]
impl std::ops::Deref for Draft {
    type Target = Canvas;
    fn deref(&self) -> &Canvas {
        &self.canvas
    }
}

#[cfg(test)]
impl std::ops::DerefMut for Draft {
    fn deref_mut(&mut self) -> &mut Canvas {
        &mut self.canvas
    }
}

#[cfg(test)]
#[path = "material_graph_canvas_tests.rs"]
mod canvas_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_graph_wire_drop_matches_typed_port_after_pan_and_zoom() {
        let mut draft = Draft::new(MaterialGraph::default());
        draft.add_node(MaterialNodeKind::Float {
            value: 0.5,
            parameter: None,
        });
        draft.add_node(MaterialNodeKind::Color {
            value: [1.0, 0.3, 0.0],
            parameter: None,
        });
        draft.pan = egui::vec2(72.0, 50.0);
        draft.zoom = 0.8;
        let rect = Rect::from_min_size(egui::pos2(30.0, 25.0), egui::vec2(700.0, 400.0));
        let output = draft.view(rect).input(&draft.graph.nodes[1], 0);
        draft.drop_wire(rect, output, 2);
        assert_eq!(
            draft.graph.nodes[1].kind.input(MaterialPort::Color),
            Some("base")
        );
        draft.drop_wire(rect, output, 3);
        assert_eq!(
            draft.graph.nodes[1].kind.input(MaterialPort::Color),
            Some("node-2")
        );
        assert_eq!(draft.selected, Some(1));
        assert!(draft.graph.emit_wgsl().is_ok());
    }

    #[test]
    fn material_graph_generic_node_takes_the_type_of_its_first_wire() {
        let mut draft = Draft::new(MaterialGraph::default());
        draft.add_node(MaterialNodeKind::Subtract { a: None, b: None });
        draft.add_node(MaterialNodeKind::Color {
            value: [1.0, 0.3, 0.0],
            parameter: None,
        });
        draft.add_node(MaterialNodeKind::Float {
            value: 0.5,
            parameter: None,
        });
        let label = |draft: &Draft, port| draft.port_label(&draft.graph.output_types(), 2, port);
        assert_eq!(label(&draft, MaterialPort::A), "A · Float or Color");
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 600.0));
        let view = draft.view(rect);
        let [a, b] = [0, 1].map(|row| view.input(&draft.graph.nodes[2], row));
        // A Color on A makes the node a Color; a Float then cannot join it.
        draft.drop_wire(rect, a, 3);
        assert_eq!(
            draft.graph.nodes[2].kind.input(MaterialPort::A),
            Some("node-2")
        );
        assert_eq!(label(&draft, MaterialPort::B), "B · Color");
        draft.drop_wire(rect, b, 4);
        assert_eq!(draft.graph.nodes[2].kind.input(MaterialPort::B), None);
        draft.drop_wire(rect, b, 3);
        assert_eq!(
            draft.graph.nodes[2].kind.input(MaterialPort::B),
            Some("node-2")
        );
        assert_eq!(
            draft.graph.output_types()[2],
            Some(MaterialValueType::Color)
        );
    }
}
