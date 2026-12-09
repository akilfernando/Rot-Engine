//! Button interactions: Hold, Tap and Double Tap.
//!
//! Fed by each advancing tick's button states after control sets, counting
//! unscaled fixed ticks, so a hold completes at time scale 0 and a replay of
//! the same recorded input triggers on the same ticks. `held`, `pressed` and
//! `released` are never changed. A button whose held state drops with no
//! release edge (pause, focus loss, its control set turned off) is cancelled:
//! it never triggers. Cloned at tick start and committed when the tick
//! commits, as control sets are.
use std::collections::BTreeMap;

use rot_scene::input::{
    ActionInteraction, ActionMap, ActionValue, ButtonState, InteractionKind, InteractionReading,
    PadReadings, ValidatedActionFrame, MAX_GAMEPADS,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Interactions {
    tracks: BTreeMap<String, Track>,
    pads: [PadTracks; MAX_GAMEPADS],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Track {
    interaction: ActionInteraction,
    /// Ticks since the press, while the button is down.
    down: Option<u32>,
    /// A Hold already triggered during this press.
    fired: bool,
    /// Ticks since the first press of a possible Double Tap.
    since_first: Option<u32>,
}

impl Track {
    fn new(interaction: ActionInteraction) -> Self {
        Self {
            interaction,
            down: None,
            fired: false,
            since_first: None,
        }
    }

    fn reached(&self, ticks: u32, dt: f64) -> bool {
        f64::from(ticks) * dt >= f64::from(self.interaction.seconds) - 1e-6
    }

    fn within(&self, ticks: u32, dt: f64) -> bool {
        f64::from(ticks) * dt <= f64::from(self.interaction.seconds) + 1e-6
    }

    fn progress(&self, dt: f64) -> f32 {
        match (self.interaction.kind, self.down) {
            (InteractionKind::Hold, Some(ticks)) => {
                (f64::from(ticks) * dt / f64::from(self.interaction.seconds)).min(1.0) as f32
            }
            _ => 0.0,
        }
    }

    fn press(&mut self, dt: f64) -> bool {
        self.down = Some(0);
        self.fired = false;
        if self.interaction.kind != InteractionKind::DoubleTap {
            return false;
        }
        match self.since_first.take() {
            Some(ticks) if self.within(ticks, dt) => true,
            _ => {
                self.since_first = Some(0);
                false
            }
        }
    }

    fn release(&mut self, dt: f64) -> bool {
        let ticks = self.down.take().unwrap_or(0);
        self.interaction.kind == InteractionKind::Tap && self.within(ticks, dt)
    }

    fn cancel(&mut self) {
        self.down = None;
        self.fired = false;
        self.since_first = None;
    }

    /// One advancing tick. Returns whether the interaction triggered.
    fn step(&mut self, state: ButtonState, dt: f64) -> bool {
        let pending = self.since_first.is_some();
        if pending {
            let ticks = self.since_first.as_mut().expect("checked");
            *ticks = ticks.saturating_add(1);
        }
        let mut triggered = false;
        if self.down.is_some() {
            if state.released {
                // This tick's part of the press counts toward its length.
                if let Some(ticks) = &mut self.down {
                    *ticks = ticks.saturating_add(1);
                }
                triggered |= self.release(dt);
                if state.pressed {
                    triggered |= self.press(dt);
                    if !state.held {
                        triggered |= self.release(dt);
                    }
                }
            } else if !state.held {
                // Held dropped with no release edge: cancelled.
                self.cancel();
                return false;
            } else if state.pressed {
                triggered |= self.press(dt);
            } else if let Some(ticks) = &mut self.down {
                *ticks = ticks.saturating_add(1);
            }
        } else if state.pressed {
            triggered |= self.press(dt);
            if !state.held {
                // A tap shorter than one tick.
                triggered |= self.release(dt);
            }
        }
        if let (Some(ticks), InteractionKind::Hold, false) =
            (self.down, self.interaction.kind, self.fired)
        {
            if self.reached(ticks, dt) {
                self.fired = true;
                triggered = true;
            }
        }
        if let Some(ticks) = self.since_first {
            if !self.within(ticks, dt) {
                self.since_first = None;
            }
        }
        triggered
    }
}

/// One gamepad slot: whether it held a pad last tick, and its own Hold and
/// Tap waits, so two players never disturb each other's.
#[derive(Clone, Debug, Default, PartialEq)]
struct PadTracks {
    connected: bool,
    tracks: BTreeMap<String, Track>,
}

fn step_tracks(
    tracks: &mut BTreeMap<String, Track>,
    actions: &ActionMap,
    value: impl Fn(&str) -> Option<ActionValue>,
    unscaled_dt: f64,
    advance: bool,
) -> BTreeMap<String, InteractionReading> {
    tracks
        .retain(|id, track| actions.get(id).and_then(|a| a.interaction) == Some(track.interaction));
    let mut readings = BTreeMap::new();
    for (id, action) in actions {
        let Some(interaction) = action.interaction else {
            continue;
        };
        let track = tracks
            .entry(id.clone())
            .or_insert_with(|| Track::new(interaction));
        let triggered = match (advance, value(id)) {
            (true, Some(ActionValue::Button(state))) => track.step(state, unscaled_dt),
            _ => false,
        };
        readings.insert(
            id.clone(),
            InteractionReading {
                triggered,
                progress: track.progress(unscaled_dt),
            },
        );
    }
    readings
}

impl Interactions {
    /// Advance every action with an interaction by one tick of `frame`
    /// (already filtered by control sets) and attach the readings, for the
    /// existing reads and for each gamepad slot. With `advance` false (a
    /// Canvas-event step) nothing advances or triggers.
    pub(crate) fn step(
        &mut self,
        frame: ValidatedActionFrame,
        actions: &ActionMap,
        unscaled_dt: f64,
        advance: bool,
    ) -> ValidatedActionFrame {
        let has_any = actions.values().any(|action| action.interaction.is_some());
        let mut pads: [PadReadings; MAX_GAMEPADS] = Default::default();
        for (slot, (state, reading)) in self.pads.iter_mut().zip(&mut pads).enumerate() {
            let connected = frame.pads().connected(slot);
            if advance {
                reading.changed = connected != state.connected;
                state.connected = connected;
            }
            if !connected || !has_any {
                state.tracks.clear();
                continue;
            }
            reading.interactions = step_tracks(
                &mut state.tracks,
                actions,
                |id| frame.pad_value(slot, id),
                unscaled_dt,
                advance,
            );
        }
        if !has_any {
            self.tracks.clear();
            return frame.with_pad_readings(pads);
        }
        let readings = step_tracks(
            &mut self.tracks,
            actions,
            |id| frame.get(id).cloned(),
            unscaled_dt,
            advance,
        );
        frame.with_interactions(readings).with_pad_readings(pads)
    }
}

#[cfg(test)]
#[path = "interactions_tests.rs"]
mod tests;
