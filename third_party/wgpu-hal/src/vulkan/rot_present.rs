//! Thread-local observer for the editor's single native root surface.

use std::{cell::Cell, time::Instant};

thread_local! {
    static ARMED: Cell<Option<u64>> = const { Cell::new(None) };
    static COMPLETED: Cell<Option<(u64, Instant)>> = const { Cell::new(None) };
}

/// Tag the next queue present on the current thread, replacing any unused tag.
pub fn arm(frame: u64) {
    ARMED.set(Some(frame));
}

/// Take the last tagged successful queue present on this thread.
pub fn take() -> Option<(u64, Instant)> {
    COMPLETED.take()
}

/// Clear the one-shot tag and any unconsumed completion.
pub fn clear() {
    ARMED.take();
    COMPLETED.take();
}

pub(super) fn finish(success: bool) {
    if let Some(frame) = ARMED.take() {
        if success {
            COMPLETED.set(Some((frame, Instant::now())));
        }
    }
}
