//! Each engine system's span within a Play tick, while a script profile
//! capture is active. With no capture a span costs one check.

use crate::{script_profile::Capture, Engine};
use std::time::{Duration, Instant};

/// An engine system a tick runs, in the order it runs them.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum System {
    Input,
    Timeline,
    Animators,
    Events,
    Scripts,
    Coroutines,
    LateUpdate,
    Ai,
    Navigation,
    NetSync,
    TwoBoneIk,
    Transforms,
    Physics,
    Particles,
    Audio,
}

impl System {
    /// The name the Profiler shows.
    pub fn label(self) -> &'static str {
        match self {
            Self::Input => "Input",
            Self::Timeline => "Timeline",
            Self::Animators => "Animators",
            Self::Events => "Events",
            Self::Scripts => "Scripts",
            Self::Coroutines => "Coroutines",
            Self::LateUpdate => "Late Update",
            Self::Ai => "AI",
            Self::Navigation => "Navigation",
            Self::NetSync => "Net Sync",
            Self::TwoBoneIk => "Two Bone IK",
            Self::Transforms => "Transforms",
            Self::Physics => "Physics",
            Self::Particles => "Particles",
            Self::Audio => "Audio",
        }
    }
}

/// One system's span, from its tick's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub system: System,
    pub start: Duration,
    pub duration: Duration,
}

/// One tick: its whole time and each system's span in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    pub total: Duration,
    pub spans: Vec<Span>,
}

#[derive(Default)]
pub(crate) struct Spans {
    start: Option<Instant>,
    spans: Vec<Span>,
    pub(crate) ticks: Vec<Tick>,
}

/// Ticks one capture keeps; a long operation keeps its first ones.
const MAX_TICKS: usize = 64;

/// Ends a system's span when dropped.
pub(crate) struct SpanGuard {
    capture: Capture,
    system: System,
    start: Instant,
}

impl Drop for SpanGuard {
    fn drop(&mut self) {
        let end = Instant::now();
        self.capture.with_spans(|spans| {
            if let Some(tick) = spans.start {
                spans.spans.push(Span {
                    system: self.system,
                    start: self.start.saturating_duration_since(tick),
                    duration: end.saturating_duration_since(self.start),
                });
            }
        });
    }
}

/// Ends a tick when dropped, on success or error.
pub(crate) struct TickGuard {
    capture: Capture,
    start: Instant,
}

impl Drop for TickGuard {
    fn drop(&mut self) {
        let total = self.start.elapsed();
        self.capture.with_spans(|spans| {
            spans.start = None;
            let systems = std::mem::take(&mut spans.spans);
            if spans.ticks.len() < MAX_TICKS {
                spans.ticks.push(Tick {
                    total,
                    spans: systems,
                });
            }
        });
    }
}

impl Engine {
    /// Start timing a tick; None while no capture is active.
    pub(crate) fn tick_span(&self) -> Option<TickGuard> {
        let capture = self.script_capture()?;
        let start = Instant::now();
        capture.with_spans(|spans| {
            spans.start = Some(start);
            spans.spans.clear();
        });
        Some(TickGuard {
            capture: capture.clone(),
            start,
        })
    }

    /// Start timing `system` within the current tick.
    pub(crate) fn system_span(&self, system: System) -> Option<SpanGuard> {
        let capture = self.script_capture()?;
        Some(SpanGuard {
            capture: capture.clone(),
            system,
            start: Instant::now(),
        })
    }
}
