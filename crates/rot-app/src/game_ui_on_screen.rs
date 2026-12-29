//! On-Screen Controls: which finger, or the mouse, holds each stick and
//! button on the Canvas, what they tell Input Actions, and how they look.
use super::*;
use crate::native_touch::FingerId;
use rot_scene::game_ui::{UiOnScreenControl, UiOnScreenKind};
use rot_scene::input::{OnScreenEvent, OnScreenValue};

/// A control on screen this frame.
struct Control {
    id: String,
    action: String,
    stick: bool,
    center: Pos2,
    radius: f32,
    /// What cuts it: a Clip Children rect, a list, or the screen.
    cut: Rect,
    /// How many Canvas controls lie under it.
    above: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Holder {
    Mouse,
    Finger(FingerId),
}

struct Hold {
    by: Holder,
    control: String,
    action: String,
    /// The knob's place, from -1 to 1, y up.
    value: [f32; 2],
}

#[derive(Default)]
pub(super) struct OnScreen {
    controls: Vec<Control>,
    holds: Vec<Hold>,
    events: Vec<OnScreenEvent>,
}

/// What happened to the controls in one frame, for [`Heard`].
#[derive(Clone, Default)]
struct Note {
    frame: u64,
    events: Vec<OnScreenEvent>,
    held: Vec<String>,
}

fn note_id() -> egui::Id {
    egui::Id::unique("rot-game-ui-on-screen")
}

/// The part of the input latch that follows the notes. A control that is
/// not in this frame's note is let go: its object was disabled or
/// destroyed, or no Canvas is shown any more.
#[derive(Default)]
pub(crate) struct Heard {
    held: Vec<String>,
}

impl Heard {
    pub(crate) fn clear(&mut self) {
        self.held.clear();
    }

    pub(crate) fn frame(&mut self, ctx: &egui::Context) -> Vec<OnScreenEvent> {
        let frame = ctx.cumulative_frame_nr();
        let note = ctx
            .data(|data| data.get_temp::<Note>(note_id()))
            .filter(|note| note.frame == frame)
            .unwrap_or_default();
        let mut events = note.events;
        for event in &events {
            match event {
                OnScreenEvent::Down { control, .. } => self.held.push(control.clone()),
                OnScreenEvent::Up { control } => self.held.retain(|held| held != control),
                OnScreenEvent::Move { .. } => {}
            }
        }
        self.held.retain(|control| {
            let held = note.held.contains(control);
            if !held {
                events.push(OnScreenEvent::Up {
                    control: control.clone(),
                });
            }
            held
        });
        events
    }
}

impl OnScreen {
    /// Let every control go without telling anyone: the latch that hears
    /// of them lets go on its own.
    pub(super) fn clear(&mut self) {
        self.holds.clear();
        self.events.clear();
    }

    /// Whether anything holds a control.
    pub(super) fn held(&self) -> bool {
        !self.holds.is_empty()
    }

    pub(super) fn begin_layout(&mut self) {
        self.controls.clear();
    }

    pub(super) fn add(
        &mut self,
        id: &str,
        value: &UiOnScreenControl,
        rect: Rect,
        cut: Rect,
        above: usize,
    ) {
        let (center, radius) = disc(rect);
        if radius > 0.0 && cut.is_positive() {
            self.controls.push(Control {
                id: id.to_owned(),
                action: value.action.clone(),
                stick: value.control == UiOnScreenKind::Stick,
                center,
                radius,
                cut,
                above,
            });
        }
    }

    /// Let go of a control that is no longer on screen, or that feeds
    /// another action now.
    pub(super) fn end_layout(&mut self) {
        let Self {
            controls, holds, ..
        } = self;
        holds.retain(|hold| {
            controls
                .iter()
                .any(|control| control.id == hold.control && control.action == hold.action)
        });
    }

    fn at(&self, pos: Pos2) -> Option<&Control> {
        self.controls.iter().rev().find(|control| {
            control.cut.contains(pos) && (pos - control.center).length() <= control.radius
        })
    }

    /// Take hold of a control, unless something else has it already.
    fn down(&mut self, by: Holder, index: usize, pos: Pos2) {
        let control = &self.controls[index];
        if self.holds.iter().any(|hold| hold.control == control.id) {
            return;
        }
        let place = place(control, pos);
        self.events.push(OnScreenEvent::Down {
            control: control.id.clone(),
            action: control.action.clone(),
            value: if control.stick {
                OnScreenValue::Stick(place)
            } else {
                OnScreenValue::Button
            },
        });
        self.holds.push(Hold {
            by,
            control: control.id.clone(),
            action: control.action.clone(),
            value: place,
        });
    }

    fn moved(&mut self, by: Holder, pos: Pos2) -> bool {
        let Some(hold) = self.holds.iter_mut().find(|hold| hold.by == by) else {
            return false;
        };
        let control = self.controls.iter().find(|c| c.id == hold.control);
        if let Some(control) = control.filter(|control| control.stick) {
            hold.value = place(control, pos);
            self.events.push(OnScreenEvent::Move {
                control: hold.control.clone(),
                value: hold.value,
            });
        }
        true
    }

    fn up(&mut self, by: Holder) -> bool {
        let Some(index) = self.holds.iter().position(|hold| hold.by == by) else {
            return false;
        };
        self.events.push(OnScreenEvent::Up {
            control: self.holds.remove(index).control,
        });
        true
    }

    /// Tell the input latch about this frame. Returns whether a control had
    /// the pointer.
    pub(super) fn note(&mut self, ctx: &egui::Context) -> bool {
        let events = std::mem::take(&mut self.events);
        if events.is_empty() && self.holds.is_empty() {
            return false;
        }
        let note = Note {
            frame: ctx.cumulative_frame_nr(),
            events,
            held: self.holds.iter().map(|hold| hold.control.clone()).collect(),
        };
        ctx.data_mut(|data| data.insert_temp(note_id(), note));
        true
    }
}

/// What a control does with an event.
pub(super) enum Taken {
    /// It is not for a control.
    No,
    /// A control used it; the game still sees where the pointer is.
    Seen,
    /// A control used it, and nobody else has it.
    Yes,
}

impl GameUiNavigation {
    /// The control a press at `pos` lands on, when no Canvas control lies
    /// over it.
    fn control_at(&self, pos: Pos2) -> Option<usize> {
        if self.list_open() {
            return None;
        }
        let control = self.on_screen.at(pos)?;
        let over = self.hits.iter().rposition(|hit| hit.rect.contains(pos));
        if over.is_some_and(|hit| hit >= control.above) {
            return None;
        }
        self.on_screen
            .controls
            .iter()
            .position(|other| std::ptr::eq(other, control))
    }

    /// Whether an On-Screen Control is under a place in the window.
    pub(super) fn control_covers(&self, pos: Pos2) -> bool {
        self.control_at(pos).is_some()
    }

    /// How far a held control's knob is from its middle; `None` while
    /// nothing holds it.
    pub(crate) fn control_value(&self, id: &str) -> Option<[f32; 2]> {
        let mut holds = self.on_screen.holds.iter();
        holds.find(|hold| hold.control == id).map(|hold| hold.value)
    }

    /// Whether a finger's touch is a control's. A finger that goes down on
    /// one is its until it is lifted, wherever it slides.
    pub(super) fn finger_on_control(
        &mut self,
        finger: FingerId,
        phase: egui::TouchPhase,
        pos: Pos2,
        pointer: bool,
    ) -> bool {
        let by = Holder::Finger(finger);
        match phase {
            egui::TouchPhase::Start => {
                let Some(index) = self.control_at(pos).filter(|_| pointer) else {
                    return false;
                };
                self.on_screen.up(by);
                self.on_screen.down(by, index, pos);
                true
            }
            egui::TouchPhase::Move => self.on_screen.moved(by, pos),
            egui::TouchPhase::End | egui::TouchPhase::Cancel => self.on_screen.up(by),
        }
    }

    /// What the controls do with a mouse event.
    pub(super) fn mouse_on_control(&mut self, event: &egui::Event, pointer: bool) -> Taken {
        match *event {
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                ..
            } => {
                let Some(index) = self.control_at(pos).filter(|_| pointer) else {
                    return Taken::No;
                };
                self.on_screen.up(Holder::Mouse);
                self.on_screen.down(Holder::Mouse, index, pos);
                Taken::Yes
            }
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                ..
            } if self.on_screen.up(Holder::Mouse) => Taken::Yes,
            egui::Event::PointerMoved(pos) if self.on_screen.moved(Holder::Mouse, pos) => {
                Taken::Seen
            }
            _ => Taken::No,
        }
    }
}

/// The largest circle in the middle of a rectangle.
fn disc(rect: Rect) -> (Pos2, f32) {
    (rect.center(), rect.width().min(rect.height()) * 0.5)
}

/// A place on a control from -1 to 1, y up, no farther out than its rim.
fn place(control: &Control, pos: Pos2) -> [f32; 2] {
    let offset = (pos - control.center) / control.radius;
    let offset = offset / offset.length().max(1.0);
    [offset.x, -offset.y]
}

/// Draw a control: its disc, and the knob where the finger holds it.
pub(crate) fn paint(
    painter: &egui::Painter,
    rect: Rect,
    value: &UiOnScreenControl,
    held: Option<[f32; 2]>,
    tint: [f32; 4],
) {
    let (center, radius) = disc(rect);
    let color = |color| crate::game_ui::rgba(crate::game_ui::multiply_color(color, tint));
    let fill = |at: Pos2, radius: f32, color: egui::Color32| {
        if color != egui::Color32::TRANSPARENT {
            painter.circle_filled(at, radius, color);
        }
    };
    match value.control {
        UiOnScreenKind::Stick => {
            fill(center, radius, color(value.color));
            let [x, y] = held.unwrap_or_default();
            fill(
                center + Vec2::new(x, -y) * radius,
                radius * UiOnScreenControl::KNOB,
                color(value.active_color),
            );
        }
        UiOnScreenKind::Button => {
            let shown = held.map_or(value.color, |_| value.active_color);
            fill(center, radius, color(shown));
        }
    }
}

#[cfg(test)]
#[path = "game_ui_on_screen_tests.rs"]
mod tests;
