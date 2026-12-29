//! Fingers on a Canvas. One finger at a time works its controls as the
//! mouse does. That is usually the first finger, which the window toolkit
//! turns into mouse events; a later finger that goes down on a control does
//! the same here, so a menu button can be tapped while another finger is on
//! the game.
use super::*;
use crate::native_touch::{Emulated, FingerId};

/// The finger that works the Canvas.
#[derive(Clone, Copy)]
struct CanvasFinger {
    id: FingerId,
    /// The window toolkit sends no mouse events for it.
    later: bool,
}

/// Who the mouse events after a touch event are for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Canvas,
    Game,
}

#[derive(Default)]
pub(super) struct Fingers {
    canvas: Option<CanvasFinger>,
    follow: Option<(Emulated, Role)>,
}

impl Fingers {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn begin_frame(&mut self) {
        self.follow = None;
    }
}

/// What the Canvas does with an event before its controls look at it.
pub(super) enum Route {
    /// The controls look at it.
    Canvas,
    /// It is the game's alone.
    Game,
    /// An On-Screen Control used it, and nobody else has it.
    Taken,
    /// The game keeps it, and the controls look at this one.
    CanvasAs(egui::Event),
}

impl GameUiNavigation {
    /// Whether a press at `pos` is the Canvas's.
    fn takes_press(&self, pos: Pos2) -> bool {
        self.list_open()
            || self.hit(pos).is_some()
            || self.bar_at(pos).is_some()
            || self
                .views
                .iter()
                .any(|view| view.limit > 0.0 && view.viewport.contains(pos))
    }

    /// Let go of what a finger the system took away was doing, without the
    /// click a lifted finger gives.
    fn cancel_press(&mut self) {
        self.pressed = None;
        self.pointer_owned = false;
        self.drag = None;
        self.selecting = false;
        self.hover = None;
    }

    /// Where one event goes. `next` is the event after it, which tells
    /// whether the window toolkit makes this finger the mouse. A finger that
    /// went down on the Canvas is added to `on_ui`.
    pub(super) fn route(
        &mut self,
        event: &egui::Event,
        next: Option<&egui::Event>,
        pointer: bool,
        on_ui: &mut Vec<FingerId>,
    ) -> Route {
        let Some(touch) = Emulated::after(event) else {
            let Some((_, role)) = self
                .fingers
                .follow
                .filter(|(follow, _)| follow.covers(event))
            else {
                if crate::native_touch::is_pointer(event) {
                    self.fingers.follow = None;
                }
                return match self.mouse_on_control(event, pointer) {
                    on_screen::Taken::No => Route::Canvas,
                    on_screen::Taken::Seen => Route::Game,
                    on_screen::Taken::Yes => Route::Taken,
                };
            };
            return match role {
                Role::Canvas => Route::Canvas,
                Role::Game => Route::Game,
            };
        };
        let egui::Event::Touch { phase, pos, .. } = *event else {
            return Route::Canvas;
        };
        if self.finger_on_control(touch.finger, phase, pos, pointer) {
            if phase == egui::TouchPhase::Start {
                on_ui.push(touch.finger);
            }
            self.fingers.follow = Some((touch, Role::Game));
            return Route::Game;
        }
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let working = self.fingers.canvas.filter(|f| f.id == touch.finger);
        let mut role = match self.fingers.canvas {
            Some(finger) if finger.id != touch.finger => Role::Game,
            _ => Role::Canvas,
        };
        let mut route = Route::Game;
        match phase {
            egui::TouchPhase::Start if pointer && self.takes_press(pos) => {
                on_ui.push(touch.finger);
                if !self.pointer_owned {
                    let later = !next.is_some_and(|next| touch.covers(next));
                    self.fingers.canvas = Some(CanvasFinger {
                        id: touch.finger,
                        later,
                    });
                    role = Role::Canvas;
                    if later {
                        route = Route::CanvasAs(button(true));
                    }
                }
            }
            egui::TouchPhase::Start => {}
            egui::TouchPhase::Move => {
                if working.is_some_and(|finger| finger.later) {
                    route = Route::CanvasAs(egui::Event::PointerMoved(pos));
                }
            }
            egui::TouchPhase::End => {
                if let Some(finger) = working {
                    self.fingers.canvas = None;
                    if finger.later {
                        route = Route::CanvasAs(button(false));
                    }
                }
            }
            egui::TouchPhase::Cancel => {
                if working.is_some() {
                    self.fingers.canvas = None;
                    self.cancel_press();
                }
            }
        }
        self.fingers.follow = Some((touch, role));
        route
    }
}
