use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::{Diagnostic, DiagnosticCode, Phase};

type Deadline = Rc<Cell<Option<Instant>>>;

#[derive(Clone, Default)]
pub(super) struct QualificationTimeout {
    duration: Option<Duration>,
    deadline: Deadline,
    #[cfg(all(
        feature = "luau-default-deadline-experiment",
        feature = "trusted-no-interrupt-experiment"
    ))]
    omit_automatic: bool,
}

pub(super) struct Scope(Option<(Deadline, Option<Instant>)>);

pub(super) struct ParkedDeadline {
    deadline: Deadline,
    remaining: Duration,
}

impl QualificationTimeout {
    pub(super) fn set(&mut self, duration: Option<Duration>) {
        self.duration = duration;
    }

    pub(super) fn arm(&self, default: Option<Duration>) -> Result<Scope, Diagnostic> {
        #[cfg(all(
            feature = "luau-default-deadline-experiment",
            feature = "trusted-no-interrupt-experiment"
        ))]
        if self.omit_automatic {
            return Ok(Scope(None));
        }
        let Some(duration) = self.duration.or(default) else {
            return Ok(Scope(None));
        };
        let deadline = Instant::now().checked_add(duration).ok_or_else(|| {
            Diagnostic::plain(
                DiagnosticCode::InvalidLimits,
                Phase::Setup,
                "qualification timeout exceeds the clock range",
            )
        })?;
        let previous = self.deadline.get();
        let deadline = previous.map_or(deadline, |existing| existing.min(deadline));
        self.deadline.set(Some(deadline));
        Ok(Scope(Some((Rc::clone(&self.deadline), previous))))
    }

    #[cfg(all(
        feature = "luau-default-deadline-experiment",
        feature = "trusted-no-interrupt-experiment"
    ))]
    pub(super) fn omit_automatic(&mut self) {
        self.omit_automatic = true;
    }

    pub(super) fn park(&self) -> Option<ParkedDeadline> {
        let deadline = self.deadline.take()?;
        Some(ParkedDeadline {
            deadline: Rc::clone(&self.deadline),
            remaining: deadline.saturating_duration_since(Instant::now()),
        })
    }

    #[cfg(feature = "luau-guarded-interrupt-experiment")]
    pub(super) fn deadline(&self) -> Deadline {
        Rc::clone(&self.deadline)
    }

    pub(super) fn expired(&self) -> bool {
        self.deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= deadline)
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some((deadline, previous)) = self.0.take() {
            deadline.set(previous);
        }
    }
}

impl Drop for ParkedDeadline {
    fn drop(&mut self) {
        let now = Instant::now();
        self.deadline
            .set(Some(now.checked_add(self.remaining).unwrap_or(now)));
    }
}
