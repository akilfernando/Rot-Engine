//! Fingers from the window to the game. The window toolkit reports every
//! finger as a touch event, and makes the first one move and press the
//! mouse as well: right after its touch event come the same mouse events a
//! mouse would send. This reader tells those from a real mouse, so the
//! first finger is the mouse only while the project wants it, a finger on a
//! Canvas never is, and a later finger does not become the mouse when the
//! first is lifted.
use rot_scene::input::{MousePosition, TouchEvent, TouchPhase};

use crate::egui;

pub(crate) type FingerId = (egui::TouchDeviceId, egui::TouchId);

fn ui_id() -> egui::Id {
    egui::Id::unique("rot-game-ui-fingers")
}

/// Note a finger that went down on a Canvas control this frame.
pub(crate) fn note_ui_finger(ctx: &egui::Context, finger: FingerId) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|data| {
        let (at, fingers) = data.get_temp_mut_or_default::<(u64, Vec<FingerId>)>(ui_id());
        if *at != frame {
            fingers.clear();
        }
        *at = frame;
        fingers.push(finger);
    });
}

/// The fingers that went down on a Canvas control this frame.
pub(crate) fn ui_fingers(ctx: &egui::Context) -> Vec<FingerId> {
    ctx.data(|data| data.get_temp::<(u64, Vec<FingerId>)>(ui_id()))
        .filter(|(frame, _)| ctx.cumulative_frame_nr() == *frame)
        .map_or_else(Vec::new, |(_, fingers)| fingers)
}

/// Note the fingers whose mouse presses at `presses` a Canvas in the world
/// took: the first finger's, as the window toolkit makes only that the mouse.
pub(crate) fn note_presses(ctx: &egui::Context, presses: &[egui::Pos2]) {
    if presses.is_empty() {
        return;
    }
    let fingers: Vec<FingerId> = ctx.input(|input| {
        let down = input.events.iter().filter_map(Emulated::after);
        down.filter(|touch| {
            touch.phase == egui::TouchPhase::Start
                && presses.iter().any(|at| (*at - touch.pos).length() < 0.01)
        })
        .map(|touch| touch.finger)
        .collect()
    });
    for finger in fingers {
        note_ui_finger(ctx, finger);
    }
}

/// Whether the system took a finger away this frame.
pub(crate) fn finger_cancelled(ctx: &egui::Context) -> bool {
    ctx.input(|input| {
        let mut touches = input.events.iter().filter_map(Emulated::after);
        touches.any(|touch| touch.phase == egui::TouchPhase::Cancel)
    })
}

/// The mouse events the window toolkit adds after a touch event.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Emulated {
    pub(crate) finger: FingerId,
    phase: egui::TouchPhase,
    pos: egui::Pos2,
}

impl Emulated {
    pub(crate) fn after(event: &egui::Event) -> Option<Self> {
        let egui::Event::Touch {
            device_id,
            id,
            phase,
            pos,
            ..
        } = *event
        else {
            return None;
        };
        Some(Self {
            finger: (device_id, id),
            phase,
            pos,
        })
    }

    /// Whether `event`, coming after the touch event, is the same finger
    /// as the mouse and not a mouse of its own.
    pub(crate) fn covers(&self, event: &egui::Event) -> bool {
        use egui::TouchPhase::*;
        let here = |pos: egui::Pos2| (pos - self.pos).length() < 0.01;
        match *event {
            egui::Event::PointerMoved(pos) => matches!(self.phase, Start | Move) && here(pos),
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed,
                pos,
                ..
            } => match self.phase {
                Start => pressed && here(pos),
                // The release is where the mouse last was.
                End => !pressed,
                Move | Cancel => false,
            },
            egui::Event::PointerGone => matches!(self.phase, End | Cancel),
            _ => false,
        }
    }
}

/// Whether an event is one the window toolkit makes for a pointer.
pub(crate) fn is_pointer(event: &egui::Event) -> bool {
    matches!(
        event,
        egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::PointerGone
    )
}

struct Finger {
    id: FingerId,
    key: u64,
    /// It went down on the game, so the game hears about it.
    game: bool,
    ui: bool,
    /// The window toolkit makes it the mouse, and the game takes that.
    mouse: bool,
    last: MousePosition,
}

/// Whose mouse event the game is looking at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PointerSource {
    Mouse,
    /// A finger that is the mouse.
    Finger,
    /// A finger that is not: the game's mouse stays where it is.
    Ignored,
}

pub(crate) struct TouchReader {
    fingers: Vec<Finger>,
    next: u64,
    /// The last touch event and whether its finger is the mouse.
    follow: Option<(Emulated, bool)>,
    as_mouse: bool,
    /// The last pointer event was an ignored finger's, so what the window
    /// calls the pointer is not the mouse.
    ignored: bool,
    /// Where the finger that is the mouse was last seen in this frame.
    place: Option<MousePosition>,
}

impl Default for TouchReader {
    fn default() -> Self {
        Self {
            fingers: Vec::new(),
            next: 0,
            follow: None,
            as_mouse: true,
            ignored: false,
            place: None,
        }
    }
}

impl TouchReader {
    pub(crate) fn set_as_mouse(&mut self, on: bool) {
        self.as_mouse = on;
    }

    /// Forget the fingers. Those still on the screen say nothing more.
    pub(crate) fn clear(&mut self) {
        self.fingers.clear();
        self.follow = None;
        self.ignored = false;
        self.place = None;
    }

    pub(crate) fn begin_frame(&mut self) {
        self.follow = None;
        self.place = None;
    }

    /// Whether the window's pointer is a finger the game's mouse ignores.
    pub(crate) fn ignores_pointer(&self) -> bool {
        self.ignored
    }

    /// Where a finger that is the mouse was in this frame, if it did
    /// anything: it is still the place of a tap the frame saw end.
    pub(crate) fn mouse_place(&self) -> Option<MousePosition> {
        self.place
    }

    /// Read one touch event. `place` maps a position in the window to the
    /// game, and says whether it is on it. Returns whether a mouse button
    /// this finger held has to be let go.
    pub(crate) fn touch(
        &mut self,
        event: &egui::Event,
        ui_fingers: &[FingerId],
        place: impl Fn(egui::Pos2) -> Option<(MousePosition, bool)>,
        touches: &mut Vec<TouchEvent>,
    ) -> bool {
        let Some(follow) = Emulated::after(event) else {
            return false;
        };
        self.follow = Some((follow, false));
        let known = self.fingers.iter().position(|f| f.id == follow.finger);
        let at = place(follow.pos);
        let phase = match follow.phase {
            egui::TouchPhase::Start => {
                // The window reuses a number only for a finger that left.
                if let Some(index) = known {
                    self.fingers.remove(index);
                }
                let game = at.is_some_and(|(_, inside)| inside);
                self.next += 1;
                let finger = Finger {
                    id: follow.finger,
                    key: self.next,
                    game,
                    ui: ui_fingers.contains(&follow.finger),
                    mouse: false,
                    last: at.map_or(
                        MousePosition {
                            pixels: [0.0; 2],
                            normalized: [0.0; 2],
                        },
                        |(place, _)| place,
                    ),
                };
                if game {
                    touches.push(TouchEvent {
                        finger: finger.key,
                        phase: TouchPhase::Began,
                        position: finger.last,
                        ui: finger.ui,
                        mouse: false,
                    });
                }
                self.fingers.push(finger);
                return false;
            }
            egui::TouchPhase::Move => TouchPhase::Moved,
            egui::TouchPhase::End => TouchPhase::Ended,
            egui::TouchPhase::Cancel => TouchPhase::Cancelled,
        };
        let Some(index) = known else {
            return false;
        };
        let finger = &mut self.fingers[index];
        // Without a game to place it on, it stays where it was.
        if let Some((place, _)) = at {
            finger.last = place;
        }
        if finger.mouse {
            self.place = Some(finger.last);
        }
        let event = TouchEvent {
            finger: finger.key,
            phase,
            position: finger.last,
            ui: finger.ui,
            mouse: finger.mouse,
        };
        if finger.game {
            let last = touches.iter_mut().rev().find(|t| t.finger == event.finger);
            match last {
                // Movement within a frame is one movement.
                Some(last) if phase == TouchPhase::Moved && last.phase == phase => *last = event,
                _ => touches.push(event),
            }
        }
        // The window toolkit does not let go of the button it pressed when
        // the system takes the finger away.
        let let_go = phase == TouchPhase::Cancelled && finger.mouse;
        self.follow = Some((follow, finger.mouse));
        if phase.is_last() {
            self.fingers.remove(index);
        }
        let_go
    }

    /// Whose mouse event this is, coming after the touch events read so far.
    pub(crate) fn pointer(
        &mut self,
        event: &egui::Event,
        touches: &mut [TouchEvent],
    ) -> PointerSource {
        let Some((follow, mut mouse)) = self.follow.filter(|(follow, _)| follow.covers(event))
        else {
            self.follow = None;
            self.ignored = false;
            return PointerSource::Mouse;
        };
        // The window toolkit makes the first finger the mouse as it goes
        // down; the game takes that unless the finger is on a Canvas.
        if follow.phase == egui::TouchPhase::Start && !mouse && self.as_mouse {
            let finger = self.fingers.iter_mut().find(|f| f.id == follow.finger);
            if let Some(finger) = finger.filter(|finger| finger.game && !finger.ui) {
                finger.mouse = true;
                mouse = true;
                self.follow = Some((follow, true));
                self.place = Some(finger.last);
                let began = touches.iter_mut().rev().find(|t| t.finger == finger.key);
                if let Some(began) = began {
                    began.mouse = true;
                }
            }
        }
        self.ignored = !mouse && !matches!(event, egui::Event::PointerGone);
        if mouse {
            PointerSource::Finger
        } else {
            PointerSource::Ignored
        }
    }
}

#[cfg(test)]
#[path = "native_touch_tests.rs"]
pub(crate) mod tests;
