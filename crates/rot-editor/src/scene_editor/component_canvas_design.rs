//! Editing gestures against the same Canvas geometry painted in Game.
use super::*;
use egui::{Color32, CursorIcon, Id, Pos2, Rect, Stroke, StrokeKind, Vec2};
use rot_app::{CanvasGeometry, CanvasRowGeometry};
use rot_scene::game_ui::{UiFrame, UiRect};

#[cfg(test)]
#[path = "component_canvas_design_tests.rs"]
mod tests;

const HANDLE_SIZE: f32 = SPACE_S;

#[derive(Default)]
pub(super) struct CanvasDesign {
    pub(super) active: bool,
    pub(super) focus_on_open: bool,
    control_id: Option<Id>,
    seen_frame: Option<u64>,
    geometry: CanvasGeometry,
    drag: Option<Drag>,
}

impl CanvasDesign {
    pub(super) fn exit(&mut self) {
        self.active = false;
        self.focus_on_open = false;
        self.control_id = None;
        self.drag = None;
    }

    pub(super) fn finish_frame(&mut self, frame: u64) {
        if self.seen_frame != Some(frame) {
            self.control_id = None;
            self.drag = None;
        }
    }

    pub(super) fn has_focus(&self, ctx: &egui::Context) -> bool {
        self.active
            && self
                .control_id
                .is_some_and(|id| ctx.memory(|memory| memory.has_focus(id)))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Scope {
    revision: u64,
    pane: Id,
    aspect: GameViewSize,
    content: Rect,
    clip: Rect,
}

struct Drag {
    scope: Scope,
    owner: usize,
    start: Pos2,
    extent: Vec2,
    scale: f32,
    handle: Handle,
    original: UiRect,
    draft: UiRect,
}

impl Drag {
    fn update(&mut self, pointer: Pos2) {
        let screen = (pointer - self.start) / self.scale;
        self.draft = edited(
            &self.original,
            self.extent,
            self.handle,
            [screen.x, -screen.y],
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Unchanged,
    Min,
    Max,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Handle {
    x: Side,
    y: Side,
}

impl Handle {
    const MOVE: Self = Self::new(Side::Unchanged, Side::Unchanged);
    const RESIZE: [Self; 8] = {
        use Side::{Max, Min, Unchanged};
        [
            Self::new(Min, Max),
            Self::new(Max, Max),
            Self::new(Min, Min),
            Self::new(Max, Min),
            Self::new(Unchanged, Max),
            Self::new(Unchanged, Min),
            Self::new(Min, Unchanged),
            Self::new(Max, Unchanged),
        ]
    };

    const fn new(x: Side, y: Side) -> Self {
        Self { x, y }
    }

    fn position(self, rect: Rect) -> Pos2 {
        egui::pos2(
            match self.x {
                Side::Min => rect.left(),
                Side::Max => rect.right(),
                Side::Unchanged => rect.center().x,
            },
            match self.y {
                Side::Min => rect.bottom(),
                Side::Max => rect.top(),
                Side::Unchanged => rect.center().y,
            },
        )
    }

    fn cursor(self) -> CursorIcon {
        match (self.x, self.y) {
            (Side::Unchanged, Side::Unchanged) => CursorIcon::Grab,
            (Side::Unchanged, _) => CursorIcon::ResizeVertical,
            (_, Side::Unchanged) => CursorIcon::ResizeHorizontal,
            (Side::Min, Side::Max) | (Side::Max, Side::Min) => CursorIcon::ResizeNwSe,
            _ => CursorIcon::ResizeNeSw,
        }
    }

    fn label(self) -> Text {
        if self == Self::MOVE {
            Text::CanvasMove
        } else {
            Text::CanvasResize
        }
    }
}

fn edited(original: &UiRect, extent: Vec2, handle: Handle, delta: [f32; 2]) -> UiRect {
    let mut result = original.clone();
    for (axis, side) in [handle.x, handle.y].into_iter().enumerate() {
        let delta = delta[axis];
        let extent = extent[axis];
        // Keep a positive resolved size even when the anchors contribute
        // some or all of the width. Preserve already smaller rectangles.
        let room = extent - extent.min(1.0);
        if handle == Handle::MOVE || side == Side::Min {
            result.offset_min[axis] += if handle == Handle::MOVE {
                delta
            } else {
                delta.min(room)
            };
        }
        if handle == Handle::MOVE || side == Side::Max {
            result.offset_max[axis] += if handle == Handle::MOVE {
                delta
            } else {
                delta.max(-room)
            };
        }
    }
    result
}

fn resize_handle(row: &CanvasRowGeometry, pointer: Pos2) -> Option<Handle> {
    if !row.clip.is_positive() || !row.clip.contains(pointer) || !row.rect.is_positive() {
        return None;
    }
    Handle::RESIZE
        .into_iter()
        .map(|handle| (handle, handle.position(row.rect)))
        .filter(|(_, center)| row.clip.contains(*center))
        .map(|(handle, center)| (handle, pointer.distance_sq(center)))
        .filter(|(_, distance)| *distance <= HANDLE_SIZE.powi(2))
        .min_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(handle, _)| handle)
}

fn draw_selection(ui: &egui::Ui, row: &CanvasRowGeometry, editable: bool) {
    if !row.rect.intersect(row.clip).is_positive() {
        return;
    }
    let theme = editor_theme::colors(ui);
    let color = if editable {
        theme.accent
    } else {
        theme.secondary
    };
    let layer = egui::LayerId::new(ui.layer_id().order, ui.scope_id().with("canvas-selection"));
    ui.ctx().set_sublayer(ui.layer_id(), layer);
    let painter = ui
        .painter()
        .with_clip_rect(row.clip.intersect(ui.clip_rect()))
        .with_layer_id(layer);
    painter.rect_stroke(row.rect, 0.0, Stroke::new(1.5, color), StrokeKind::Inside);
    if editable {
        for handle in Handle::RESIZE {
            let center = handle.position(row.rect);
            if row.clip.contains(center) {
                let badge = Rect::from_center_size(center, Vec2::splat(HANDLE_SIZE));
                painter.rect_filled(badge, 1.0, color);
                painter.rect_stroke(
                    badge,
                    1.0,
                    Stroke::new(1.0, Color32::BLACK),
                    StrokeKind::Inside,
                );
            }
        }
    }
}

fn nudge(input: &mut egui::InputState) -> [f32; 2] {
    let mut delta = [0.0, 0.0];
    input.events.retain(|event| {
        let egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            return true;
        };
        if *modifiers != egui::Modifiers::NONE && *modifiers != egui::Modifiers::SHIFT {
            return true;
        }
        let step = if modifiers.shift { 10.0 } else { 1.0 };
        match key {
            egui::Key::ArrowLeft => delta[0] -= step,
            egui::Key::ArrowRight => delta[0] += step,
            egui::Key::ArrowUp => delta[1] += step,
            egui::Key::ArrowDown => delta[1] -= step,
            _ => return true,
        }
        false
    });
    delta
}

fn rect_component(object: &ObjectNode) -> Option<(usize, &UiRect)> {
    object
        .components
        .iter()
        .enumerate()
        .find_map(|(index, component)| {
            if let (true, Component::UiRect(rect)) = (component.enabled, &component.kind) {
                Some((index, rect))
            } else {
                None
            }
        })
}

impl ComponentWorkspace {
    pub(super) fn paint_edit_canvas(
        &mut self,
        ui: &mut egui::Ui,
        content: Rect,
        canvas: Option<&UiFrame>,
        blocked: bool,
    ) {
        let ctx = ui.ctx().clone();
        let mut design = std::mem::take(&mut self.game_view.canvas_design);
        design.seen_frame = Some(ctx.cumulative_frame_nr());
        let clip = content.intersect(ui.clip_rect());
        let scope = Scope {
            revision: self.session.revision(),
            pane: ui.scope_id(),
            aspect: self.workspace.prefs.game_size,
            content,
            clip,
        };
        let blocked = blocked
            || !clip.is_positive()
            || self.authored_edit_pending()
            || self.ai_transition_pending()
            || egui::Popup::is_any_open(&ctx);
        let (focused, pointer, pressed, released, down) = ui.input(|input| {
            (
                input.focused && !input.events.contains(&egui::Event::WindowFocused(false)),
                input.pointer.interact_pos(),
                input.pointer.primary_pressed(),
                input.pointer.primary_released(),
                input.pointer.primary_down(),
            )
        });
        let response = ui.interact(
            clip,
            ui.make_persistent_id("edit-canvas"),
            egui::Sense::click_and_drag(),
        );
        design.control_id = Some(response.id);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Pane, !blocked, Text::EditCanvas.plain())
        });
        if design.focus_on_open && !blocked && focused {
            response.request_focus();
            design.focus_on_open = false;
        }
        if response.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                        ..Default::default()
                    },
                );
            });
        }
        if design.drag.as_ref().is_some_and(|drag| {
            blocked
                || !focused
                || drag.scope != scope
                || self.canvas_selection() != Some(drag.owner)
                || self.canvas_read_only(drag.owner, None).is_some()
                || pointer.is_none()
                || !(down || released)
        }) {
            design.drag = None;
        }
        if !blocked
            && (response.has_focus() || design.drag.is_some())
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if design.drag.is_some() {
                design.drag = None;
            } else {
                design.exit();
                response.surrender_focus();
            }
        }
        if let (Some(drag), Some(pointer)) = (&mut design.drag, pointer) {
            drag.update(pointer);
        }
        if let Some(canvas) = canvas {
            self.game_project_fonts();
            let language = self.preview_assets();
            self.shown_textures
                .follow(&self.textures, language.as_ref());
            // The draft is as authored; the Canvas is already placed.
            let placed = design.drag.as_ref().map(|drag| {
                let draft = if canvas.in_safe_area(drag.owner) {
                    self.game_view.safe_parts.place(&drag.draft)
                } else {
                    drag.draft.clone()
                };
                (drag.owner, draft)
            });
            self.game_view.ui_painter.paint_design(
                ui.painter(),
                content,
                canvas,
                self.shown_textures
                    .textures(&self.textures, language.as_ref()),
                placed.as_ref().map(|(owner, draft)| (*owner, draft)),
                &mut design.geometry,
            );
        } else {
            design.geometry.rows.clear();
        }
        self.draw_follow_notes(ui, &design.geometry);
        if design.active && !blocked && focused && !ctx.will_discard() {
            if released {
                if let Some(drag) = design.drag.take() {
                    self.commit_canvas_rect(
                        drag.owner,
                        drag.scope.revision,
                        drag.draft,
                        drag.handle,
                    );
                } else if pressed && response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pointer) = pointer.filter(|pointer| clip.contains(*pointer)) {
                        self.start_canvas_drag(&ctx, &mut design, scope, pointer);
                        design.drag = None;
                        response.request_focus();
                    }
                }
            } else if pressed && response.is_pointer_button_down_on() {
                if let Some(pointer) = pointer.filter(|pointer| clip.contains(*pointer)) {
                    self.start_canvas_drag(&ctx, &mut design, scope, pointer);
                    response.request_focus();
                }
            } else if response.has_focus() && design.drag.is_none() {
                let delta = ui.input_mut(nudge);
                if delta != [0.0, 0.0] {
                    self.nudge_canvas(&design.geometry, scope.revision, delta);
                }
            }
        }
        if design.active {
            if let Some(row) = self
                .canvas_selection()
                .and_then(|owner| design.geometry.row(owner))
            {
                let reason = self.canvas_read_only(row.owner_index, row.layout_parent);
                draw_selection(ui, row, reason.is_none());
                if let Some(pointer) = pointer.filter(|pointer| row.clip.contains(*pointer)) {
                    if let Some(reason) = reason.filter(|_| row.rect.contains(pointer)) {
                        response.clone().on_hover_text(reason.plain());
                    } else if reason.is_none() && !blocked {
                        if let Some(handle) = resize_handle(row, pointer)
                            .or_else(|| row.rect.contains(pointer).then_some(Handle::MOVE))
                        {
                            ctx.set_cursor_icon(
                                if design.drag.is_some() && handle == Handle::MOVE {
                                    CursorIcon::Grabbing
                                } else {
                                    handle.cursor()
                                },
                            );
                        }
                    }
                }
            }
        }
        self.game_view.canvas_design = design;
    }

    /// Beside each element that follows an object: which one, since Edit
    /// Canvas shows the element where it is authored.
    fn draw_follow_notes(&self, ui: &egui::Ui, geometry: &CanvasGeometry) {
        let objects = &self.session.scene().objects;
        for row in &geometry.rows {
            let Some(follow) = objects
                .get(row.owner_index)
                .and_then(rect_component)
                .and_then(|(_, rect)| rect.follow.as_ref())
                .filter(|_| super::component_game_ui::top_level(row.owner_index, objects))
            else {
                continue;
            };
            let name = objects
                .iter()
                .find(|object| object.id == follow.object)
                .map_or(follow.object.as_str(), |object| object.name.as_str());
            let theme = editor_theme::colors(ui);
            let painter = ui
                .painter()
                .with_clip_rect(row.clip.intersect(ui.clip_rect()));
            let text = painter.layout_no_wrap(
                Text::UiFollowNote.plain().replace("{name}", name),
                egui::TextStyle::Small.resolve(ui.style()),
                theme.text,
            );
            // Above the element, or under it when there is no room.
            let above = row.rect.left_top() - egui::vec2(0.0, text.size().y + 4.0);
            let at = if above.y < row.clip.top() {
                row.rect.left_bottom() + egui::vec2(0.0, 4.0)
            } else {
                above
            };
            painter.rect_filled(
                Rect::from_min_size(at, text.size()).expand(2.0),
                2.0,
                theme.raised,
            );
            painter.galley(at, text, theme.text);
        }
    }

    fn start_canvas_drag(
        &mut self,
        ctx: &egui::Context,
        design: &mut CanvasDesign,
        scope: Scope,
        pointer: Pos2,
    ) {
        let owner = self.canvas_selection();
        let selected = owner.and_then(|id| design.geometry.row(id));
        let resize = selected.and_then(|row| {
            self.canvas_read_only(row.owner_index, row.layout_parent)
                .is_none()
                .then(|| resize_handle(row, pointer))
                .flatten()
                .map(|handle| (row, handle))
        });
        let hit = resize.or_else(|| {
            design
                .geometry
                .pick_including(pointer, owner)
                .map(|row| (row, Handle::MOVE))
        });
        let Some((row, handle)) = hit else {
            self.select_from_panel(ctx, DeferredSelection::Object(None));
            return;
        };
        let Some(object) = self.session.scene().objects.get(row.owner_index) else {
            return;
        };
        if self.canvas_selection() != Some(row.owner_index) {
            self.select_from_panel(ctx, DeferredSelection::Object(Some(object.id.clone())));
        }
        if self.canvas_selection() != Some(row.owner_index)
            || self
                .canvas_read_only(row.owner_index, row.layout_parent)
                .is_some()
            || !row.rect.is_positive()
            || !row.scale.is_finite()
            || row.scale <= 0.0
        {
            return;
        }
        let Some((_, rect)) = self
            .session
            .scene()
            .objects
            .get(row.owner_index)
            .and_then(rect_component)
        else {
            return;
        };
        design.drag = Some(Drag {
            scope,
            owner: row.owner_index,
            start: pointer,
            extent: row.rect.size() / row.scale,
            scale: row.scale,
            handle,
            original: rect.clone(),
            draft: rect.clone(),
        });
    }

    pub(in crate::scene_editor::component_workspace) fn canvas_layout_parent(
        &self,
        owner: usize,
    ) -> Option<usize> {
        let objects = &self.session.scene().objects;
        let object = objects.get(owner)?;
        if !object.enabled {
            return None;
        }
        rect_component(object)?;
        let mut parent = self.parents[owner];
        let mut nearest = None;
        while let Some(index) = parent {
            let object = &objects[index];
            if !object.enabled {
                return None;
            }
            parent = self.parents[index];
            // The canvas may sit under plain parents, which must be on too.
            if object
                .components
                .iter()
                .any(|part| matches!(part.kind, Component::UiCanvas(_)))
            {
                let shown = std::iter::successors(parent, |&index| self.parents[index])
                    .all(|index| objects[index].enabled);
                return nearest.filter(|&placer: &usize| {
                    shown
                        && object
                            .components
                            .iter()
                            .any(|part| part.enabled && matches!(part.kind, Component::UiCanvas(_)))
                        && objects[placer]
                            .components
                            .iter()
                            .any(|part| part.enabled && matches!(part.kind, Component::UiLayout(_)))
                });
            }
            if nearest.is_none() && rect_component(object).is_some() {
                nearest = Some(index);
            }
        }
        None
    }

    fn canvas_selection(&self) -> Option<usize> {
        self.selected_index
            .filter(|_| self.asset_browser.selected.is_none())
    }

    fn canvas_read_only(&self, owner: usize, layout_parent: Option<usize>) -> Option<Text> {
        let object = self.session.scene().objects.get(owner)?;
        if layout_parent.is_some() {
            Some(Text::UiLayoutDriven)
        } else if self.view_flags.get(owner).is_some_and(|flags| flags.locked) {
            Some(Text::CanvasObjectLocked)
        } else if self
            .session
            .scene()
            .prefabs
            .values()
            .any(|link| link.parts.values().any(|part| part.object == object.id))
        {
            Some(Text::CanvasPrefabLinked)
        } else {
            None
        }
    }

    fn nudge_canvas(&mut self, geometry: &CanvasGeometry, revision: u64, delta: [f32; 2]) {
        let Some(row) = self
            .canvas_selection()
            .and_then(|owner| geometry.row(owner))
        else {
            return;
        };
        if self
            .canvas_read_only(row.owner_index, row.layout_parent)
            .is_some()
        {
            return;
        }
        let Some((_, original)) = rect_component(&self.session.scene().objects[row.owner_index])
        else {
            return;
        };
        let translated = edited(original, row.rect.size() / row.scale, Handle::MOVE, delta);
        self.commit_canvas_rect(row.owner_index, revision, translated, Handle::MOVE);
    }

    fn commit_canvas_rect(&mut self, owner: usize, revision: u64, value: UiRect, handle: Handle) {
        let Some(object) = self.session.scene().objects.get(owner) else {
            return;
        };
        let Some((part, before)) = rect_component(object) else {
            return;
        };
        if revision != self.session.revision() || value == *before {
            return;
        }
        let mut object = object.clone();
        object.components[part].kind = Component::UiRect(value);
        match self.session.put_object(revision, object) {
            Ok(_) => {
                self.session.label_edit(revision, handle.label().plain());
                self.error = None;
                self.refresh();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}
