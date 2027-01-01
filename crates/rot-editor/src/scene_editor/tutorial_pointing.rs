//! Points out the control a tutorial's step asks for: a still outline on it,
//! and **Show Me**, which brings it to the front and focuses it.
//!
//! Controls are marked where they are drawn. Only the ones on the way of the
//! shown step are kept, for one frame, so nothing is kept without a tutorial.
use super::{progress::State, Control, Object, Pane, Progress, Step};
use crate::{
    editor_theme, scene_editor::component_workspace::ComponentWorkspace, strings::Text,
    ui_kit::tokens::*,
};
use eframe::egui;

/// Wider than the ring of keyboard focus, and outside the control, so the two
/// can be told apart.
pub(super) const OUTLINE: f32 = 3.0;

/// What is marked as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    /// The button, menu or field with this label.
    Label(&'static str),
    /// The row of the object the step uses.
    Row,
    Pane(Pane),
    /// The tab of a pane, also of one behind another.
    Tab(Pane),
}

#[derive(Clone)]
pub(super) struct Mark {
    pub(super) place: Place,
    /// The control, for keyboard focus. A pane has none.
    id: Option<egui::Id>,
    /// The part on screen; empty when it is scrolled away.
    pub(super) rect: egui::Rect,
    layer: egui::LayerId,
    viewport: egui::ViewportId,
}

/// The marks of this frame.
#[derive(Clone)]
pub(super) struct Marks {
    step: &'static Step,
    /// The object of the step's row, if the scene has it.
    row: Option<String>,
    /// The Tutorials panel is drawn.
    panel: bool,
    pub(super) drawn: Vec<Mark>,
}

/// What **Show Me** is still to do.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Showing {
    #[default]
    Nothing,
    Asked,
    /// It opened this pane, which is drawn from the next frame on.
    Opened(Pane),
}

/// Where a step's way ends for now.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum End {
    /// This pane is behind another or closed.
    Hidden(Pane),
    /// This object is to be selected.
    Object(String),
    Label(&'static str),
    Pane(Pane),
    Nowhere,
}

fn marks_id() -> egui::Id {
    egui::Id::unique("rot_tutorial_marks")
}

impl Marks {
    fn of(ctx: &egui::Context) -> Option<Self> {
        ctx.data(|data| data.get_temp::<Option<Self>>(marks_id()).flatten())
    }

    fn find(&self, place: &Place) -> Option<&Mark> {
        self.drawn.iter().find(|mark| mark.place == *place)
    }

    /// `label` as the step's target has it.
    fn label(&self, label: &str) -> Option<&'static str> {
        let mut labels = self.step.target.iter().filter_map(|control| match control {
            Control::Label(text) => Some(text.plain()),
            Control::Panel(_) | Control::Row(_) => None,
        });
        labels.find(|wanted| *wanted == label)
    }

    fn wants(&self, place: &Place) -> bool {
        self.step.target.iter().any(|control| match control {
            Control::Panel(pane) => matches!(place, Place::Pane(at) | Place::Tab(at) if at == pane),
            Control::Label(text) => *place == Place::Label(text.plain()),
            Control::Row(_) => *place == Place::Row,
        })
    }
}

fn keep(ctx: &egui::Context, mark: Mark) {
    ctx.data_mut(|data| {
        if let Some(marks) = data.get_temp_mut_or_default::<Option<Marks>>(marks_id()) {
            // The first of a name is meant: X of a vector's three fields.
            if marks.wants(&mark.place) && marks.find(&mark.place).is_none() {
                marks.drawn.push(mark);
            }
        }
    });
}

fn keep_response(response: &egui::Response, place: Place) {
    keep(
        &response.ctx,
        Mark {
            place,
            id: Some(response.id),
            rect: response.interact_rect,
            layer: response.layer_id,
            viewport: response.ctx.viewport_id(),
        },
    );
}

/// `response` is the control named `label`, for a tutorial's outline.
pub(crate) fn mark(ui: &egui::Ui, label: &str, response: &egui::Response) {
    // A popup is laid out once unseen, at another place.
    if !ui.is_visible() {
        return;
    }
    let wanted = ui.data_mut(|data| {
        let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
        marks.as_ref().and_then(|marks| marks.label(label))
    });
    if let Some(label) = wanted {
        keep_response(response, Place::Label(label));
    }
}

pub(in crate::scene_editor) fn mark_row(object: &str, response: &egui::Response) {
    let wanted = response.ctx.data_mut(|data| {
        let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
        marks.as_ref().and_then(|marks| marks.row.as_deref()) == Some(object)
    });
    if wanted {
        keep_response(response, Place::Row);
    }
}

pub(in crate::scene_editor) fn mark_tab(pane: Pane, response: &egui::Response) {
    keep_response(response, Place::Tab(pane));
}

pub(in crate::scene_editor) fn mark_pane(ui: &egui::Ui, pane: Pane) {
    keep(
        ui.ctx(),
        Mark {
            place: Place::Pane(pane),
            id: None,
            rect: ui.max_rect().intersect(ui.clip_rect()),
            layer: ui.layer_id(),
            viewport: ui.ctx().viewport_id(),
        },
    );
}

/// The Tutorials panel is drawn, so its step is pointed out.
pub(super) fn panel_drawn(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        if let Some(marks) = data.get_temp_mut_or_default::<Option<Marks>>(marks_id()) {
            marks.panel = true;
        }
    });
}

impl ComponentWorkspace {
    fn open_step(&self) -> Option<&'static Step> {
        let progress = self.tutorial.as_ref()?;
        progress.step().filter(|_| progress.state() == State::Open)
    }

    fn tutorial_object(&self, object: &Object) -> Option<&str> {
        let found = self.tutorial.as_ref().map(Progress::found)?;
        let mut objects = self.session.scene().objects.iter();
        let object = objects.find(|node| match object {
            Object::Named(name) => node.name == *name,
            Object::Found(name) => found.get(name) == Some(&node.id),
        })?;
        Some(&object.id)
    }

    /// Before a frame is drawn: what it is to mark.
    pub(in crate::scene_editor) fn begin_tutorial_marks(&self, ctx: &egui::Context) {
        let marks = self.open_step().map(|step| Marks {
            step,
            row: step.target.iter().find_map(|control| match control {
                Control::Row(object) => self.tutorial_object(object).map(str::to_owned),
                Control::Panel(_) | Control::Label(_) => None,
            }),
            panel: false,
            drawn: Vec::new(),
        });
        ctx.data_mut(|data| data.insert_temp(marks_id(), marks));
    }

    /// How far along its way the step is, and the last control that is
    /// drawn, if it is in sight.
    pub(super) fn tutorial_way(&self, marks: &Marks) -> (End, Option<Mark>) {
        let in_sight = |place: &Place| {
            let mark = marks.find(place);
            mark.filter(|mark| mark.rect.is_positive()).cloned()
        };
        let mut end = End::Nowhere;
        let mut seen = None;
        let mut controls = marks.step.target.iter().peekable();
        while let Some(control) = controls.next() {
            match control {
                Control::Panel(pane) => {
                    // An object that is selected needs no Hierarchy.
                    if let Some(Control::Row(object)) = controls.peek() {
                        if self.only_selected(object) {
                            controls.next();
                            continue;
                        }
                    }
                    if marks.find(&Place::Pane(*pane)).is_none() {
                        return (End::Hidden(*pane), in_sight(&Place::Tab(*pane)));
                    }
                    end = End::Pane(*pane);
                    seen = in_sight(&Place::Pane(*pane));
                }
                Control::Row(object) => {
                    if self.only_selected(object) {
                        continue;
                    }
                    if let Some(id) = &marks.row {
                        return (End::Object(id.clone()), in_sight(&Place::Row).or(seen));
                    }
                }
                // Play has done its part; the game's view is next.
                Control::Label(Text::LabelPlay) if self.runtime.in_play_mode() => {}
                Control::Label(text) => {
                    let place = Place::Label(text.plain());
                    if marks.find(&place).is_some() {
                        end = End::Label(text.plain());
                        seen = in_sight(&place).or(seen);
                    }
                }
            }
        }
        (end, seen)
    }

    /// The Inspector shows this object. It shows an asset or a folder first.
    fn only_selected(&self, object: &Object) -> bool {
        self.selection.len() == 1
            && self.asset_browser.selected.is_none()
            && self.current_folder.is_none()
            && self
                .tutorial_object(object)
                .is_some_and(|id| self.selection.contains(id))
    }

    /// After a frame is drawn: outline the control and do what Show Me asked.
    pub(in crate::scene_editor) fn finish_tutorial_marks(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let Some(marks) = Marks::of(ctx).filter(|marks| marks.panel) else {
            return;
        };
        if !self
            .open_step()
            .is_some_and(|step| std::ptr::eq(step, marks.step))
        {
            // The step changed in this frame. Its controls are marked in the next.
            ctx.request_repaint();
            return;
        }
        let (end, seen) = self.tutorial_way(&marks);
        if let Some(mark) = seen.filter(|mark| mark.viewport == egui::ViewportId::ROOT) {
            outline(ctx, &mark);
        }
        self.show_tutorial_control(ctx, &marks, end);
    }

    fn show_tutorial_control(&mut self, ctx: &egui::Context, marks: &Marks, end: End) {
        let Some(progress) = &mut self.tutorial else {
            return;
        };
        let showing = std::mem::take(&mut progress.showing);
        if showing == Showing::Nothing {
            return;
        }
        match end {
            // Once for each pane: one that does not appear is not asked again.
            End::Hidden(pane) if showing != Showing::Opened(pane) => {
                progress.showing = Showing::Opened(pane);
                self.show_pane(pane, false);
            }
            End::Hidden(_) | End::Nowhere => {}
            End::Pane(pane) => self.show_pane(pane, true),
            End::Object(id) => {
                self.hierarchy_search.clear();
                self.hierarchy_search_reveal = Some(id);
            }
            End::Label(label) => {
                let mark = marks.find(&Place::Label(label));
                match mark.and_then(|mark| mark.id.map(|id| (id, mark.viewport))) {
                    Some((id, egui::ViewportId::ROOT)) => {
                        ctx.memory_mut(|memory| memory.request_focus(id));
                    }
                    // In another window: the pane takes focus when it is drawn.
                    _ => self.focus_popped_target(marks.step),
                }
            }
        }
        ctx.request_repaint();
    }

    fn focus_popped_target(&mut self, step: &Step) {
        let mut panes = step.target.iter().filter_map(|control| match control {
            Control::Panel(pane) => Some(*pane),
            Control::Label(_) | Control::Row(_) => None,
        });
        if let Some(pane) = panes.next_back() {
            self.show_pane(pane, true);
        }
    }
}

/// Painted on the control's own layer, so a menu above it stays above, and
/// without a widget, so it takes no clicks.
fn outline(ctx: &egui::Context, mark: &Mark) {
    let (rect, kind) = match mark.place {
        Place::Pane(_) => (mark.rect, egui::StrokeKind::Inside),
        _ => (mark.rect.expand(1.0), egui::StrokeKind::Outside),
    };
    let accent = editor_theme::palette(ctx).accent;
    ctx.layer_painter(mark.layer).rect_stroke(
        rect,
        RADIUS_CONTROL,
        egui::Stroke::new(OUTLINE, accent),
        kind,
    );
}

#[cfg(test)]
pub(super) fn marks_of(ctx: &egui::Context) -> Option<Marks> {
    Marks::of(ctx)
}
