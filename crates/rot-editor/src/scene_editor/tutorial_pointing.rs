//! Points out the control a tutorial's step asks for: a still outline on it,
//! and **Show Me**, which brings it to the front and focuses it.
//!
//! Controls are marked where they are drawn. Only the ones on the way of the
//! shown step are kept, for one frame, so nothing is kept without a tutorial.
use super::{
    conditions::objects, progress::State, Condition, Control, Object, Pane, Progress, Step,
};
use crate::{
    editor_theme, input_ui::Next, scene_editor::component_workspace::ComponentWorkspace,
    strings::Text, ui_kit::tokens::*,
};
use eframe::egui;
use rot_scene::input::InputKey;

/// Wider than the ring of keyboard focus, and outside the control, so the two
/// can be told apart.
pub(super) const OUTLINE: f32 = 3.0;

/// What is marked as it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    /// The button, menu or field with this label.
    Label(&'static str),
    /// The number the step sets next: its label, and X, Y or Z of three.
    Field(&'static str, Option<usize>),
    /// The row of the object the step uses.
    Row,
    /// The asset the step uses, in a list.
    Asset,
    /// **Edit** of the Input Action the step changes.
    EditAction,
    /// What comes next in the form of the Input Action.
    Form(Next),
    /// The Inspector's padlock.
    Lock,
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
    pub(super) step: &'static Step,
    /// The controls on the way there is now.
    pub(super) target: &'static [Control],
    /// The object of the step's row, if the scene has it.
    row: Option<String>,
    /// The ID of the asset the step uses.
    asset: Option<String>,
    /// The first number that is not right yet.
    pub(super) field: Option<Place>,
    /// What the frame before had drawn.
    before: Vec<Place>,
    /// The Tutorials panel is drawn.
    panel: bool,
    panel_before: bool,
    /// The form of an Input Action is drawn in place of their list.
    form: bool,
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
    /// The Inspector is locked to something else.
    Locked,
    Control(Place),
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

    fn places(&self) -> impl Iterator<Item = Place> + '_ {
        self.drawn.iter().map(|mark| mark.place.clone())
    }

    /// `label` as the step's target has it.
    fn label(&self, label: &str) -> Option<&'static str> {
        let mut labels = self.target.iter().filter_map(|control| match control {
            Control::Label(text) => Some(text.plain()),
            _ => None,
        });
        labels.find(|wanted| *wanted == label)
    }

    fn wants(&self, place: &Place) -> bool {
        if *place == Place::Lock {
            return self.step.uses_inspector();
        }
        self.target.iter().any(|control| match control {
            Control::Panel(pane) => matches!(place, Place::Pane(at) | Place::Tab(at) if at == pane),
            Control::Label(text) => *place == Place::Label(text.plain()),
            Control::Row(_) => *place == Place::Row,
            Control::Asset(_) => *place == Place::Asset,
            Control::EditAction(_) => *place == Place::EditAction,
            Control::ActionForm => matches!(place, Place::Form(_)),
            Control::OpenField => self.field.as_ref() == Some(place),
        })
    }
}

/// `enabled` is whether the control can be used. One that cannot, also as a
/// dialog is in front of it, is never the one a step means.
fn keep(ctx: &egui::Context, mark: Mark, enabled: bool) {
    if !enabled || !ctx.memory(|memory| memory.is_above_modal_layer(mark.layer)) {
        return;
    }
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
        response.enabled(),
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

/// As [`mark`], for a choice in a list that scrolls: the list goes to the one
/// a step means when it opens.
pub(crate) fn mark_choice(ui: &egui::Ui, label: &str, response: &egui::Response) {
    mark(ui, label, response);
    let wanted = ui.data_mut(|data| {
        let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
        marks.as_ref().and_then(|marks| marks.label(label))
    });
    if let Some(label) = wanted {
        scroll_when_it_appears(ui, &Place::Label(label), response);
    }
}

/// As [`mark_choice`], for the script `id` in the list of scripts.
pub(crate) fn mark_script(ui: &egui::Ui, id: &str, response: &egui::Response) {
    let wanted = ui.is_visible()
        && ui.data_mut(|data| {
            let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
            marks.as_ref().and_then(|marks| marks.asset.as_deref()) == Some(id)
        });
    if wanted {
        keep_response(response, Place::Asset);
        scroll_when_it_appears(ui, &Place::Asset, response);
    }
}

/// `response` is **Edit** of the Input Action `id`.
pub(crate) fn mark_action(ui: &egui::Ui, id: &str, response: &egui::Response) {
    let wanted = ui.is_visible()
        && ui.data_mut(|data| {
            let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
            let mut target = marks.iter().flat_map(|marks| marks.target);
            target.any(|control| control.action() == Some(id))
        });
    if wanted {
        keep_response(response, Place::EditAction);
        scroll_when_it_appears(ui, &Place::EditAction, response);
    }
}

/// The axis a tutorial's step waits for.
pub(crate) struct WantedAxis {
    pub(crate) id: &'static str,
    pub(crate) negative: InputKey,
    pub(crate) positive: InputKey,
}

/// The form of an Input Action is about to be drawn: the axis it is for, if a
/// step asks for one.
pub(crate) fn wanted_axis(ui: &egui::Ui) -> Option<WantedAxis> {
    let step = ui.data_mut(|data| {
        let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
        marks.as_mut().map(|marks| {
            marks.form = true;
            marks.step
        })
    })?;
    step.done.iter().find_map(|condition| match condition {
        Condition::InputAxisExists {
            id,
            negative,
            positive,
        } => Some(WantedAxis {
            id,
            negative: *negative,
            positive: *positive,
        }),
        _ => None,
    })
}

/// `response` is the control for `part` of the form, which has come to `next`.
pub(crate) fn mark_form(ui: &egui::Ui, next: Option<Next>, part: Next, response: &egui::Response) {
    if next != Some(part) || !ui.is_visible() {
        return;
    }
    let place = Place::Form(part);
    keep_response(response, place.clone());
    if !ui.clip_rect().contains_rect(response.rect) {
        scroll_when_it_appears(ui, &place, response);
    }
}

fn scroll_when_it_appears(ui: &egui::Ui, place: &Place, response: &egui::Response) {
    let appears = ui.is_visible()
        && ui.data_mut(|data| {
            let marks = data.get_temp_mut_or_default::<Option<Marks>>(marks_id());
            marks
                .as_ref()
                .is_some_and(|marks| marks.panel_before && !marks.before.contains(place))
        });
    if appears {
        let still = egui::style::ScrollAnimation::none();
        response.scroll_to_me_animation(Some(egui::Align::Center), still);
    }
}

/// `response` is a number named `label`, or its part `axis` of three.
pub(crate) fn mark_field(
    ui: &egui::Ui,
    label: &'static str,
    axis: Option<usize>,
    response: &egui::Response,
) {
    if ui.is_visible() {
        keep_response(response, Place::Field(label, axis));
    }
}

pub(in crate::scene_editor) fn mark_lock(response: &egui::Response) {
    keep_response(response, Place::Lock);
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
        ui.is_enabled(),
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

    /// Show Me is offered in Project Settings: while the window is open, the
    /// panel's own button cannot be reached.
    pub(in crate::scene_editor) fn tutorial_uses_settings(&self) -> bool {
        self.open_step().is_some_and(Step::uses_settings) && self.pane_drawn(Pane::Tutorials)
    }

    pub(in crate::scene_editor) fn show_tutorial_step(&mut self) {
        if let Some(progress) = &mut self.tutorial {
            progress.showing = Showing::Asked;
        }
    }

    fn tutorial_object<'s>(&'s self, object: &'s Object) -> Option<&'s str> {
        let found = self.tutorial.as_ref().map(Progress::found)?;
        let mut nodes = objects(self.session.scene(), object, found);
        nodes.next().map(|node| node.id.as_str())
    }

    fn tutorial_target(&self, step: &'static Step) -> &'static [Control] {
        step.way(&self.input_action_map).1
    }

    fn tutorial_field(&self, step: &Step) -> Option<Place> {
        if !step.target.contains(&Control::OpenField) {
            return None;
        }
        let found = self.tutorial.as_ref().map(Progress::found)?;
        let (label, axis) = step.open_field(&self.tutorial_snapshot(), found)?.control();
        Some(Place::Field(label.plain(), axis))
    }

    /// Before a frame is drawn: what it is to mark.
    pub(in crate::scene_editor) fn begin_tutorial_marks(&self, ctx: &egui::Context) {
        let last = Marks::of(ctx);
        let way = self
            .open_step()
            .map(|step| (step, self.tutorial_target(step)));
        let marks = way.map(|(step, target)| Marks {
            step,
            target,
            field: self.tutorial_field(step),
            before: last.iter().flat_map(Marks::places).collect(),
            panel_before: last.as_ref().is_some_and(|last| last.panel),
            row: target.iter().find_map(|control| match control {
                Control::Row(object) => self.tutorial_object(object).map(str::to_owned),
                _ => None,
            }),
            asset: target.iter().find_map(|control| match control {
                Control::Asset(name) => self.tutorial.as_ref()?.found().get(name).cloned(),
                _ => None,
            }),
            panel: false,
            form: false,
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
        if self.inspector_locked() && marks.step.uses_inspector() {
            let mut rows = marks.target.iter().filter_map(Control::row);
            if rows.any(|object| !self.inspects(object)) {
                return (End::Locked, in_sight(&Place::Lock));
            }
        }
        let mut end = End::Nowhere;
        let mut seen = None;
        let mut controls = marks.target.iter().peekable();
        while let Some(control) = controls.next() {
            match control {
                Control::Panel(pane) => {
                    // An object that is selected needs no Hierarchy.
                    if let Some(Control::Row(object)) = controls.peek() {
                        if self.inspects(object) {
                            controls.next();
                            continue;
                        }
                    }
                    if marks.find(&Place::Pane(*pane)).is_none() {
                        return (End::Hidden(*pane), in_sight(&Place::Tab(*pane)).or(seen));
                    }
                    end = End::Pane(*pane);
                    seen = in_sight(&Place::Pane(*pane)).or(seen);
                }
                Control::Row(object) => {
                    if self.inspects(object) {
                        continue;
                    }
                    if let Some(id) = &marks.row {
                        return (End::Object(id.clone()), in_sight(&Place::Row).or(seen));
                    }
                }
                // Play has done its part; the game's view is next.
                Control::Label(Text::LabelPlay) if self.runtime.in_play_mode() => {}
                // The window is in front of all that comes after it.
                Control::Label(text @ Text::ProjectSettingsClose) => {
                    let place = Place::Label(text.plain());
                    if self.project_settings.is_some() && marks.find(&place).is_some() {
                        let seen = in_sight(&place);
                        return (End::Control(place), seen);
                    }
                }
                Control::Label(text) => {
                    let place = Place::Label(text.plain());
                    if marks.find(&place).is_some() {
                        seen = in_sight(&place).or(seen);
                        end = End::Control(place);
                    }
                }
                Control::Asset(_) => {
                    if marks.find(&Place::Asset).is_some() {
                        seen = in_sight(&Place::Asset).or(seen);
                        end = End::Control(Place::Asset);
                    }
                }
                // No other control on the way leads to it once its list is
                // there, so a place above it is not pointed at instead.
                Control::EditAction(_) => {
                    if marks.find(&Place::EditAction).is_some() {
                        seen = in_sight(&Place::EditAction);
                        end = End::Control(Place::EditAction);
                    }
                }
                // The form is in place of the page's list. While it waits for a
                // key none of its controls can be used.
                Control::ActionForm => {
                    if marks.form {
                        let is_next = |mark: &&Mark| matches!(mark.place, Place::Form(_));
                        let next = marks.drawn.iter().find(is_next);
                        seen = next.filter(|mark| mark.rect.is_positive()).cloned();
                        end = next.map_or(End::Nowhere, |mark| End::Control(mark.place.clone()));
                    }
                }
                Control::OpenField => {
                    if let Some(place) = marks.field.as_ref().filter(|at| marks.find(at).is_some())
                    {
                        seen = in_sight(place).or(seen);
                        end = End::Control(place.clone());
                    }
                }
            }
        }
        // Show Me goes to the control that is outlined, if one is.
        if let (
            End::Control(at),
            Some(Mark {
                place, id: Some(_), ..
            }),
        ) = (&mut end, &seen)
        {
            *at = place.clone();
        }
        (end, seen)
    }

    /// The Inspector shows this object alone. Without a lock it shows an
    /// asset or a folder first.
    fn inspects(&self, object: &Object) -> bool {
        let elsewhere = self.asset_browser.selected.is_some() || self.current_folder.is_some();
        let inspected = self.inspected();
        inspected.len() == 1
            && (self.inspector_locked() || !elsewhere)
            && self
                .tutorial_object(object)
                .is_some_and(|id| inspected.contains(id))
    }

    /// After a frame is drawn: outline the control and do what Show Me asked.
    pub(in crate::scene_editor) fn finish_tutorial_marks(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        let Some(marks) = Marks::of(ctx).filter(|marks| marks.panel) else {
            return;
        };
        if !self
            .open_step()
            .is_some_and(|step| std::ptr::eq(self.tutorial_target(step), marks.target))
        {
            // The step or its way changed in this frame. Its controls are
            // marked in the next.
            ctx.request_repaint();
            return;
        }
        if self.tutorial_field(marks.step) != marks.field {
            // Likewise the next number.
            ctx.request_repaint();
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
            End::Locked => {
                if self.set_inspector_lock(false) {
                    self.tutorial.as_mut().expect("it runs").showing = Showing::Asked;
                }
            }
            End::Control(place) => {
                let mark = marks.find(&place);
                match mark.and_then(|mark| mark.id.map(|id| (id, mark.viewport))) {
                    Some((id, egui::ViewportId::ROOT)) => {
                        ctx.memory_mut(|memory| memory.request_focus(id));
                    }
                    // In another window: the pane takes focus when it is drawn.
                    _ => self.focus_popped_target(marks.target),
                }
            }
        }
        ctx.request_repaint();
    }

    fn focus_popped_target(&mut self, target: &[Control]) {
        let mut panes = target.iter().filter_map(|control| match control {
            Control::Panel(pane) => Some(*pane),
            _ => None,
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
