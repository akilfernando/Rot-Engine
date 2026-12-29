//! Fingers on a touch screen. The accumulator follows each finger from the
//! moment it goes down, and every tick's frame says what the fingers did, so
//! a recorded run replays them.
//!
//! What a script can rely on: a finger is `began` on the first tick that
//! shows it, `moved` on every tick it stays down, and `ended` or `cancelled`
//! once. A tap shorter than a tick is `began` on one tick and `ended` on the
//! next. The movements add up to the whole way from one place to the next.
use serde::{Deserialize, Serialize};

use super::MousePosition;
use crate::SceneError;

/// The frame entry that carries the fingers. `$` cannot start an action ID,
/// and the entry is written only while there is a finger, so frames without
/// touch are unchanged.
pub const TOUCHES_ID: &str = "$touches";

/// How many fingers are followed at once. One more is not followed at all.
pub const MAX_TOUCHES: usize = 10;

/// What a finger did this tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchPhase {
    /// It went down.
    Began,
    /// It is still down. It may not have moved.
    Moved,
    /// It was lifted.
    Ended,
    /// It was taken away without being lifted: the window lost the focus,
    /// the game paused, the scene changed or the system took it over.
    Cancelled,
}

impl TouchPhase {
    /// The name scripts see.
    pub fn id(self) -> &'static str {
        match self {
            Self::Began => "began",
            Self::Moved => "moved",
            Self::Ended => "ended",
            Self::Cancelled => "cancelled",
        }
    }

    /// The finger is gone after this tick.
    pub fn is_last(self) -> bool {
        matches!(self, Self::Ended | Self::Cancelled)
    }
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// One finger in one tick.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Touch {
    /// 1 to 10, the lowest free number when the finger went down. It is
    /// free again after the finger's last tick.
    pub id: u8,
    pub phase: TouchPhase,
    /// The place in pixels from the top left of the Game view, in the same
    /// units as the mouse. A finger can slide past the edge.
    pub x: f32,
    pub y: f32,
    /// The same place from 0 to 1 across and down the Game view.
    pub nx: f32,
    pub ny: f32,
    /// Pixels moved since the last tick.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dx: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dy: f32,
    /// It went down on a Canvas control.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ui: bool,
    /// It is also the mouse: the position, movement and left button.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mouse: bool,
}

/// Check one frame's fingers.
pub(super) fn validate(touches: &[Touch]) -> Result<(), SceneError> {
    let invalid = |text: String| {
        Err(SceneError::Invalid(format!(
            "input frame entry '{TOUCHES_ID}' {text}"
        )))
    };
    if touches.len() > MAX_TOUCHES {
        return invalid(format!("permits at most {MAX_TOUCHES} touches"));
    }
    let mut seen = 0u16;
    for touch in touches {
        let id = usize::from(touch.id);
        if !(1..=MAX_TOUCHES).contains(&id) {
            return invalid(format!("takes touch IDs from 1 to {MAX_TOUCHES}"));
        }
        if seen & (1 << id) != 0 {
            return invalid(format!("repeats touch {id}"));
        }
        seen |= 1 << id;
        let values = [touch.x, touch.y, touch.nx, touch.ny, touch.dx, touch.dy];
        if !values.into_iter().all(f32::is_finite) {
            return invalid(format!("touch {id} place must be finite"));
        }
    }
    Ok(())
}

/// Plain text for a debug view, such as "1 began 40, 60 · 2 moved 300, 80".
pub fn describe_touches(touches: &[Touch]) -> String {
    touches
        .iter()
        .map(|touch| {
            let ui = if touch.ui { " on UI" } else { "" };
            format!(
                "{} {} {:.0}, {:.0}{ui}",
                touch.id,
                touch.phase.id(),
                touch.x,
                touch.y
            )
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Something one finger did, from the window. `finger` is the host's own
/// number for it, never given to two fingers in one run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchEvent {
    pub finger: u64,
    pub phase: TouchPhase,
    pub position: MousePosition,
    /// The finger went down on a Canvas control.
    pub ui: bool,
    /// The finger also moves and presses the mouse.
    pub mouse: bool,
}

#[derive(Clone, Copy, Debug)]
struct Finger {
    /// `None` once it left the screen: later events are another finger's.
    key: Option<u64>,
    id: u8,
    /// The place the last tick reported, or where it went down.
    shown: MousePosition,
    latest: MousePosition,
    /// A tick has reported it as `began`.
    reported: bool,
    /// How it left, for its last tick.
    left: Option<TouchPhase>,
    ui: bool,
    mouse: bool,
}

/// Follows the fingers from native events to one state a tick.
#[derive(Clone, Debug, Default)]
pub(super) struct TouchTracker {
    fingers: Vec<Finger>,
}

impl TouchTracker {
    pub(super) fn event(&mut self, event: &TouchEvent) {
        let place = event.position;
        if !place
            .pixels
            .into_iter()
            .chain(place.normalized)
            .all(f32::is_finite)
        {
            return;
        }
        let known = self
            .fingers
            .iter_mut()
            .find(|finger| finger.key == Some(event.finger));
        if event.phase == TouchPhase::Began {
            if known.is_some() {
                return;
            }
            let free = (1..=MAX_TOUCHES as u8).find(|id| self.fingers.iter().all(|f| f.id != *id));
            // A finger more than fit is not followed, whatever it does next.
            if let Some(id) = free {
                self.fingers.push(Finger {
                    key: Some(event.finger),
                    id,
                    shown: place,
                    latest: place,
                    reported: false,
                    left: None,
                    ui: event.ui,
                    mouse: event.mouse,
                });
            }
            return;
        }
        // A finger that did not begin here is not the game's.
        let Some(finger) = known else {
            return;
        };
        finger.latest = place;
        if event.phase.is_last() {
            finger.key = None;
            finger.left = Some(event.phase);
        }
    }

    /// Take every finger away: one a script has seen is `cancelled` on the
    /// next tick, and one it has not is forgotten.
    pub(super) fn cancel(&mut self) {
        self.fingers.retain_mut(|finger| {
            finger.key = None;
            finger.left.get_or_insert(TouchPhase::Cancelled);
            finger.reported
        });
    }

    /// The fingers for one tick, by ID.
    pub(super) fn tick(&mut self) -> Vec<Touch> {
        let mut touches = Vec::with_capacity(self.fingers.len());
        self.fingers.retain_mut(|finger| {
            let phase = if finger.reported {
                finger.left.unwrap_or(TouchPhase::Moved)
            } else {
                // The way from where it went down belongs to the next tick.
                TouchPhase::Began
            };
            let place = if finger.reported {
                finger.latest
            } else {
                finger.shown
            };
            let moved = |axis: usize| place.pixels[axis] - finger.shown.pixels[axis];
            touches.push(Touch {
                id: finger.id,
                phase,
                x: place.pixels[0],
                y: place.pixels[1],
                nx: place.normalized[0],
                ny: place.normalized[1],
                dx: moved(0),
                dy: moved(1),
                ui: finger.ui,
                mouse: finger.mouse,
            });
            finger.shown = place;
            finger.reported = true;
            !phase.is_last()
        });
        touches.sort_by_key(|touch| touch.id);
        touches
    }
}

/// What the runtime has told scripts about, so a frame made by hand keeps
/// the same promises as fingers on a screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TouchHistory {
    down: Vec<Touch>,
}

impl TouchHistory {
    /// The fingers scripts read this tick: one that did not begin is left
    /// out, unless it is `cancelled`, which a new scene's scripts may read
    /// for a finger the last scene saw. One that is missing is `cancelled`.
    pub fn admit(&mut self, given: &[Touch]) -> Vec<Touch> {
        if given.is_empty() && self.down.is_empty() {
            return Vec::new();
        }
        let was_down = |id: u8| self.down.iter().any(|touch| touch.id == id);
        let mut touches: Vec<Touch> = given
            .iter()
            .filter(|touch| {
                matches!(touch.phase, TouchPhase::Began | TouchPhase::Cancelled)
                    || was_down(touch.id)
            })
            .copied()
            .collect();
        for touch in &self.down {
            if !given.iter().any(|now| now.id == touch.id) {
                touches.push(Touch {
                    phase: TouchPhase::Cancelled,
                    dx: 0.0,
                    dy: 0.0,
                    ..*touch
                });
            }
        }
        touches.sort_by_key(|touch| touch.id);
        self.down = touches
            .iter()
            .filter(|touch| !touch.phase.is_last())
            .copied()
            .collect();
        touches
    }
}
