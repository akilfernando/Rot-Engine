//! The graph canvas the Material Graph and the Animator graph share: the
//! view (pan, zoom, grid and Frame All), hit tests on boxes, pins and links,
//! selection (boxes, or one link) and the gestures that move, connect and
//! box-select them. Each user owns its data and its Undo: it describes its
//! boxes, pins and links in graph units every frame as a [`Scene`] and
//! applies the [`Event`]s the canvas returns. Boxes, pins and links are
//! painted, so each gets its accessible name from a hover-only widget.
use crate::{editor_theme, ui_kit::tokens::*};
use eframe::egui::{self, Pos2, Rect, Vec2};
use std::collections::BTreeSet;

pub(in crate::scene_editor) const MIN_ZOOM: f32 = 0.25;
pub(in crate::scene_editor) const MAX_ZOOM: f32 = 1.8;
/// A press this many points inside a box's border starts a wire from it.
const EDGE: f32 = SPACE_S;
/// A press this close to a link, in points, selects it.
const LINK_REACH: f32 = SPACE_S;
/// A box drag shorter than this, in points, is a click on empty space.
const CLICK_SLOP: f32 = SPACE_XS;

/// One box, in graph units.
pub(in crate::scene_editor) struct Node {
    pub(in crate::scene_editor) rect: Rect,
    pub(in crate::scene_editor) name: String,
    /// Whether a press near its border starts a wire.
    pub(in crate::scene_editor) edge_wires: bool,
    /// Whether it can be selected and moved.
    pub(in crate::scene_editor) movable: bool,
}

/// A place on a box where a wire starts or ends, in graph units.
pub(in crate::scene_editor) struct Pin {
    pub(in crate::scene_editor) node: usize,
    pub(in crate::scene_editor) at: Pos2,
    pub(in crate::scene_editor) name: String,
    pub(in crate::scene_editor) starts_wire: bool,
}

/// A link's path in graph units.
pub(in crate::scene_editor) enum Path {
    Curve([Pos2; 4]),
    #[allow(dead_code)] // The Animator graph uses it next.
    Line(Pos2, Pos2),
}

impl Path {
    fn points(&self) -> Vec<Pos2> {
        match *self {
            Self::Line(a, b) => vec![a, b],
            Self::Curve(points) => egui::epaint::CubicBezierShape::from_points_stroke(
                points,
                false,
                egui::Color32::TRANSPARENT,
                egui::Stroke::NONE,
            )
            .flatten(Some(0.5)),
        }
    }

    /// The point halfway along the path.
    pub(in crate::scene_editor) fn middle(&self) -> Pos2 {
        match *self {
            Self::Line(a, b) => a.lerp(b, 0.5),
            Self::Curve([a, b, c, d]) => {
                // The cubic at t = 0.5.
                let mix = |p: Pos2, q: Pos2| p.lerp(q, 0.5);
                let (ab, bc, cd) = (mix(a, b), mix(b, c), mix(c, d));
                mix(mix(ab, bc), mix(bc, cd))
            }
        }
    }
}

pub(in crate::scene_editor) struct Link {
    pub(in crate::scene_editor) path: Path,
    pub(in crate::scene_editor) name: String,
}

/// What a user draws this frame.
#[derive(Default)]
pub(in crate::scene_editor) struct Scene {
    pub(in crate::scene_editor) nodes: Vec<Node>,
    pub(in crate::scene_editor) pins: Vec<Pin>,
    pub(in crate::scene_editor) links: Vec<Link>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) enum Hit {
    Node(usize),
    Link(usize),
}

/// Where a wire being dragged starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) enum Source {
    Pin(usize),
    Edge(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor) enum Event {
    /// The selected boxes moved this far this frame, in graph units.
    Move(Vec2),
    /// A move ended after moving the selected boxes this far in all.
    MoveEnd(Vec2),
    /// A wire was dropped at `at` (screen), over box `over` if any.
    Connect {
        from: Source,
        at: Pos2,
        over: Option<usize>,
    },
    /// A double-click at `at` (graph units), over `over` if anything.
    DoubleClick { at: Pos2, over: Option<Hit> },
    /// Delete or Backspace with the canvas focused.
    Delete,
}

#[derive(Clone, Copy)]
enum Gesture {
    Move {
        moved: Vec2,
    },
    Wire(Source),
    Pan,
    /// A selection box from this graph point.
    Box {
        from: Pos2,
        add: bool,
    },
    /// A press that does nothing until it is released.
    Hold,
}

/// The view onto graph units: `screen = origin + graph * zoom`.
#[derive(Clone, Copy, Debug)]
pub(in crate::scene_editor) struct View {
    pub(in crate::scene_editor) origin: Pos2,
    pub(in crate::scene_editor) zoom: f32,
}

impl View {
    pub(in crate::scene_editor) fn scaled(&self, x: f32, y: f32) -> Vec2 {
        egui::vec2(x, y) * self.zoom
    }

    pub(in crate::scene_editor) fn point(&self, graph: Pos2) -> Pos2 {
        self.origin + graph.to_vec2() * self.zoom
    }

    pub(in crate::scene_editor) fn rect(&self, graph: Rect) -> Rect {
        Rect::from_min_max(self.point(graph.min), self.point(graph.max))
    }

    pub(in crate::scene_editor) fn graph(&self, screen: Pos2) -> Pos2 {
        ((screen - self.origin) / self.zoom).to_pos2()
    }

    /// Whether two screen points are close enough to hit a pin.
    pub(in crate::scene_editor) fn near(&self, a: Pos2, b: Pos2) -> bool {
        a.distance(b) <= (SPACE_L * self.zoom).clamp(SPACE_XS, SPACE_M)
    }
}

pub(in crate::scene_editor) struct Canvas {
    pub(in crate::scene_editor) pan: Vec2,
    pub(in crate::scene_editor) zoom: f32,
    /// Frame All on the next frame.
    pub(in crate::scene_editor) fit: bool,
    /// The box whose settings show. It is also in [`Self::nodes`].
    pub(in crate::scene_editor) selected: Option<usize>,
    /// Every selected box.
    pub(in crate::scene_editor) nodes: BTreeSet<usize>,
    /// The selected link. Selecting a link clears the boxes.
    pub(in crate::scene_editor) link: Option<usize>,
    /// What the last right-click was over.
    context: Option<Hit>,
    gesture: Option<Gesture>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            zoom: 1.0,
            fit: true,
            selected: None,
            nodes: BTreeSet::new(),
            link: None,
            context: None,
            gesture: None,
        }
    }
}

impl Canvas {
    pub(in crate::scene_editor) fn view(&self, rect: Rect) -> View {
        View {
            origin: rect.min + self.pan,
            zoom: self.zoom,
        }
    }

    /// Select only box `index`, or nothing.
    pub(in crate::scene_editor) fn select_only(&mut self, index: Option<usize>) {
        self.selected = index;
        self.nodes = index.into_iter().collect();
        self.link = None;
    }

    pub(in crate::scene_editor) fn select_link(&mut self, index: Option<usize>) {
        self.select_only(None);
        self.link = index;
    }

    pub(in crate::scene_editor) fn is_selected(&self, index: usize) -> bool {
        self.nodes.contains(&index)
    }

    /// The selected link or box under the last right-click.
    #[allow(dead_code)] // The Animator graph uses it next.
    pub(in crate::scene_editor) fn context_target(&self) -> Option<Hit> {
        self.context
    }

    /// The source of the wire being dragged.
    pub(in crate::scene_editor) fn pending_wire(&self) -> Option<Source> {
        match self.gesture {
            Some(Gesture::Wire(source)) => Some(source),
            _ => None,
        }
    }

    /// How far the selected boxes have moved in the drag under way.
    #[allow(dead_code)] // The Animator graph uses it next.
    pub(in crate::scene_editor) fn moving(&self) -> Option<Vec2> {
        match self.gesture {
            Some(Gesture::Move { moved }) => Some(moved),
            _ => None,
        }
    }

    /// Stop any gesture, as when the boxes it held went away.
    pub(in crate::scene_editor) fn cancel(&mut self) {
        self.gesture = None;
    }

    /// Frame every box of `scene` in `rect`.
    pub(in crate::scene_editor) fn fit_to(&mut self, rect: Rect, scene: &Scene) {
        let bounds = scene
            .nodes
            .iter()
            .fold(Rect::NOTHING, |bounds, node| bounds.union(node.rect));
        let available = rect.size() - Vec2::splat(2.0 * SPACE_XL);
        if scene.nodes.is_empty() || !bounds.size().is_finite() {
            self.pan = Vec2::splat(SPACE_XL);
            self.zoom = 1.0;
        } else {
            self.zoom = (available.x / bounds.width())
                .min(available.y / bounds.height())
                .clamp(MIN_ZOOM, 1.0);
            self.pan = rect.size() * 0.5 - bounds.center().to_vec2() * self.zoom;
        }
        self.fit = false;
    }

    /// The box or link at screen point `pointer`, boxes first.
    pub(in crate::scene_editor) fn hit(
        &self,
        rect: Rect,
        scene: &Scene,
        pointer: Pos2,
    ) -> Option<Hit> {
        let view = self.view(rect);
        if let Some(index) = scene
            .nodes
            .iter()
            .rposition(|node| view.rect(node.rect).contains(pointer))
        {
            return Some(Hit::Node(index));
        }
        scene
            .links
            .iter()
            .enumerate()
            .filter_map(|(index, link)| {
                let points: Vec<_> = link
                    .path
                    .points()
                    .into_iter()
                    .map(|p| view.point(p))
                    .collect();
                let distance = points
                    .windows(2)
                    .map(|pair| segment_distance(pointer, pair[0], pair[1]))
                    .fold(f32::INFINITY, f32::min);
                (distance <= LINK_REACH).then_some((index, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| Hit::Link(index))
    }

    /// Allocate the canvas, paint its background and grid, and run this
    /// frame's gestures against `scene`. `name` is its accessible name.
    pub(in crate::scene_editor) fn begin(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        scene: &Scene,
        name: &str,
    ) -> (Rect, egui::Response, Vec<Event>) {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let response = ui.interact(
            rect,
            ui.make_persistent_id("graph_canvas"),
            egui::Sense::click(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Pane, true, name));
        if self.fit {
            self.fit_to(rect, scene);
        }
        let events = self.input(ui, rect, &response, scene);
        let painter = ui.painter_at(rect);
        let colors = editor_theme::colors(ui);
        painter.rect_filled(rect, RADIUS_CONTROL, colors.field);
        let spacing = SPACE_XL * self.zoom;
        let first_x = self.pan.x.rem_euclid(spacing);
        let first_y = self.pan.y.rem_euclid(spacing);
        for x in (0..)
            .map(|i| first_x + i as f32 * spacing)
            .take_while(|x| *x < rect.width())
        {
            painter.vline(rect.left() + x, rect.y_range(), (1.0, colors.divider));
        }
        for y in (0..)
            .map(|i| first_y + i as f32 * spacing)
            .take_while(|y| *y < rect.height())
        {
            painter.hline(rect.x_range(), rect.top() + y, (1.0, colors.divider));
        }
        (rect, response, events)
    }

    fn input(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        response: &egui::Response,
        scene: &Scene,
    ) -> Vec<Event> {
        let mut events = Vec::new();
        let (pointer, delta, pressed, released, primary_down, middle, middle_down, wheel) = ui
            .input(|input| {
                let pointer = &input.pointer;
                (
                    pointer.interact_pos(),
                    pointer.delta(),
                    pointer.primary_pressed(),
                    pointer.primary_released(),
                    pointer.primary_down(),
                    pointer.button_pressed(egui::PointerButton::Middle),
                    pointer.button_down(egui::PointerButton::Middle),
                    input.smooth_scroll_delta.y,
                )
            });
        let (modifiers, secondary, double) = ui.input(|input| {
            (
                input.modifiers,
                input.pointer.secondary_pressed(),
                input
                    .pointer
                    .button_double_clicked(egui::PointerButton::Primary),
            )
        });
        let hovered = response.contains_pointer();
        let view = self.view(rect);
        if let Some(pointer) = pointer.filter(|_| double && hovered) {
            events.push(Event::DoubleClick {
                at: view.graph(pointer),
                over: self.hit(rect, scene, pointer),
            });
        }
        if self.gesture.is_none() && hovered {
            if middle {
                self.gesture = Some(Gesture::Pan);
            } else if let Some(pointer) = pointer {
                if pressed {
                    response.request_focus();
                    self.gesture = Some(self.press(rect, scene, pointer, modifiers));
                } else if secondary {
                    response.request_focus();
                    self.context = self.hit(rect, scene, pointer);
                    match self.context {
                        Some(Hit::Node(index)) if !self.is_selected(index) => {
                            self.select_only(Some(index));
                        }
                        Some(Hit::Node(index)) => self.selected = Some(index),
                        Some(Hit::Link(index)) => self.select_link(Some(index)),
                        None => {}
                    }
                } else if wheel != 0.0 {
                    let old = self.zoom;
                    self.zoom = (self.zoom * (wheel * 0.003).exp()).clamp(MIN_ZOOM, MAX_ZOOM);
                    let cursor = pointer - rect.min;
                    self.pan = cursor - (cursor - self.pan) * (self.zoom / old);
                }
            }
        }
        match self.gesture {
            Some(Gesture::Pan) => {
                if middle_down {
                    self.pan += delta;
                } else {
                    self.gesture = None;
                }
            }
            Some(Gesture::Move { moved }) => {
                let mut moved = moved;
                if !pressed {
                    let movement = delta / self.zoom;
                    if movement != Vec2::ZERO && movement.is_finite() {
                        moved += movement;
                        events.push(Event::Move(movement));
                    }
                }
                self.gesture = Some(Gesture::Move { moved });
                if !primary_down {
                    self.gesture = None;
                    events.push(Event::MoveEnd(moved));
                }
            }
            Some(Gesture::Wire(from)) if !primary_down => {
                self.gesture = None;
                if let Some(at) = pointer.filter(|pointer| released && rect.contains(*pointer)) {
                    let over = match self.hit(rect, scene, at) {
                        Some(Hit::Node(index)) => Some(index),
                        _ => None,
                    };
                    events.push(Event::Connect { from, at, over });
                }
            }
            Some(Gesture::Box { from, add }) if !primary_down => {
                self.gesture = None;
                let to = pointer.map_or(from, |pointer| view.graph(pointer));
                let area = Rect::from_two_pos(from, to);
                if !add {
                    self.select_only(None);
                }
                if area.size().max_elem() * self.zoom > CLICK_SLOP {
                    for (index, node) in scene.nodes.iter().enumerate() {
                        if node.movable && node.rect.intersects(area) {
                            self.nodes.insert(index);
                            self.selected.get_or_insert(index);
                        }
                    }
                }
            }
            Some(Gesture::Hold) if !primary_down => self.gesture = None,
            _ => {}
        }
        if response.has_focus() {
            let (delete, frame) = ui.input_mut(|input| {
                (
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                        || input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::F),
                )
            });
            if delete && (!self.nodes.is_empty() || self.link.is_some()) {
                events.push(Event::Delete);
            }
            if frame {
                self.fit_to(rect, scene);
            }
        }
        events
    }

    /// The gesture a primary press at `pointer` starts.
    fn press(
        &mut self,
        rect: Rect,
        scene: &Scene,
        pointer: Pos2,
        modifiers: egui::Modifiers,
    ) -> Gesture {
        let view = self.view(rect);
        let add = modifiers.shift || modifiers.command || modifiers.ctrl;
        for (index, node) in scene.nodes.iter().enumerate().rev() {
            if let Some(pin) = scene.pins.iter().position(|pin| {
                pin.node == index && pin.starts_wire && view.near(pointer, view.point(pin.at))
            }) {
                return Gesture::Wire(Source::Pin(pin));
            }
            let bounds = view.rect(node.rect);
            if !bounds.contains(pointer) {
                continue;
            }
            if node.edge_wires && !bounds.shrink(EDGE).contains(pointer) {
                return Gesture::Wire(Source::Edge(index));
            }
            if !node.movable {
                self.select_only(None);
                return Gesture::Hold;
            }
            self.link = None;
            if add && self.is_selected(index) {
                self.nodes.remove(&index);
                self.selected = self.nodes.iter().next().copied();
            } else {
                if !add && !self.is_selected(index) {
                    self.nodes.clear();
                }
                self.nodes.insert(index);
                self.selected = Some(index);
            }
            return Gesture::Move { moved: Vec2::ZERO };
        }
        if let Some(Hit::Link(index)) = self.hit(rect, scene, pointer) {
            self.select_link(Some(index));
            return Gesture::Hold;
        }
        Gesture::Box {
            from: view.graph(pointer),
            add,
        }
    }

    /// Paint the selection box, then give each visible box, pin and link
    /// its accessible name. Call after painting the graph.
    pub(in crate::scene_editor) fn finish(&self, ui: &mut egui::Ui, rect: Rect, scene: &Scene) {
        let view = self.view(rect);
        let colors = editor_theme::colors(ui);
        if let (Some(Gesture::Box { from, .. }), Some(pointer)) =
            (self.gesture, ui.input(|input| input.pointer.interact_pos()))
        {
            let area = Rect::from_two_pos(view.point(from), pointer).intersect(rect);
            let painter = ui.painter_at(rect);
            painter.rect(
                area,
                0.0,
                colors.selection.gamma_multiply(0.35),
                egui::Stroke::new(1.0, colors.accent),
                egui::StrokeKind::Inside,
            );
        }
        let id = ui.make_persistent_id("graph_canvas");
        let name = |ui: &mut egui::Ui, key: (&str, usize), area: Rect, label: &str, selected| {
            let area = area.intersect(rect);
            if !area.is_positive() {
                return;
            }
            let response = ui.interact(area, id.with(key), egui::Sense::hover());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
            });
        };
        for (index, node) in scene.nodes.iter().enumerate() {
            name(
                ui,
                ("node", index),
                view.rect(node.rect),
                &node.name,
                self.is_selected(index),
            );
        }
        let pin = Vec2::splat((SPACE_S * self.zoom).max(SPACE_XS));
        for (index, item) in scene.pins.iter().enumerate() {
            let area = Rect::from_center_size(view.point(item.at), pin);
            name(ui, ("pin", index), area, &item.name, false);
        }
        let mark = Vec2::splat(SPACE_M);
        for (index, link) in scene.links.iter().enumerate() {
            let area = Rect::from_center_size(view.point(link.path.middle()), mark);
            name(
                ui,
                ("link", index),
                area,
                &link.name,
                self.link == Some(index),
            );
        }
    }
}

fn segment_distance(point: Pos2, a: Pos2, b: Pos2) -> f32 {
    let along = b - a;
    let length = along.length_sq();
    if length <= f32::EPSILON {
        return point.distance(a);
    }
    let t = ((point - a).dot(along) / length).clamp(0.0, 1.0);
    point.distance(a + along * t)
}

/// A wire from an output on the right to an input on the left.
pub(in crate::scene_editor) fn wire_path(start: Pos2, end: Pos2) -> Option<[Pos2; 4]> {
    let reach = (end.x - start.x).abs() * 0.4;
    if !start.is_finite() || !end.is_finite() || !reach.is_finite() {
        return None;
    }
    let curve = egui::vec2(reach.max(SPACE_L), 0.0);
    Some([start, start + curve, end - curve, end])
}

/// Paint a wire between two screen points.
pub(in crate::scene_editor) fn wire(
    painter: &egui::Painter,
    start: Pos2,
    end: Pos2,
    color: egui::Color32,
) {
    let Some(points) = wire_path(start, end) else {
        return;
    };
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        points,
        false,
        egui::Color32::TRANSPARENT,
        egui::Stroke::new(2.0, color),
    ));
}

/// Paint a straight arrow between two screen points with its head at the
/// middle, as a state machine draws a transition.
#[allow(dead_code)] // The Animator graph uses it next.
pub(in crate::scene_editor) fn arrow(
    painter: &egui::Painter,
    start: Pos2,
    end: Pos2,
    stroke: egui::Stroke,
) {
    if !start.is_finite() || !end.is_finite() || start.distance(end) < 1.0 {
        return;
    }
    painter.line_segment([start, end], stroke);
    let direction = (end - start).normalized();
    let side = direction.rot90();
    let size = SPACE_S;
    let tip = start.lerp(end, 0.5) + direction * size * 0.5;
    painter.add(egui::Shape::convex_polygon(
        vec![
            tip,
            tip - direction * size + side * size * 0.6,
            tip - direction * size - side * size * 0.6,
        ],
        stroke.color,
        egui::Stroke::NONE,
    ));
}

#[cfg(test)]
#[path = "graph_canvas_tests.rs"]
pub(in crate::scene_editor) mod tests;
