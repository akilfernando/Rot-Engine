use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::{Diagnostic, DiagnosticCode, Phase};

type Deadline = Rc<Cell<Option<Instant>>>;

#[derive(Clone, Default)]
pub(super) struct QualificationTimeout {
    duration: Option<Duration>,
    deadline: Deadline,
}

pub(super) struct Scope(Option<(Deadline, Option<Instant>)>);

impl QualificationTimeout {
    pub(super) fn set(&mut self, duration: Option<Duration>) {
        self.duration = duration;
    }

    pub(super) fn arm(&self) -> Result<Scope, Diagnostic> {
        let Some(duration) = self.duration else {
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
