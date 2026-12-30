//! The instant a picture shows. A game in a window reads the computer's
//! clock; a run that draws every picture for a file holds this thread's
//! clock at the picture's own time, so what moves between ticks (a camera
//! blend, auto exposure, a sound's listener) never depends on how fast the
//! computer is.
use std::cell::Cell;
use std::time::Instant;

thread_local! {
    static HELD: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The held instant, or the computer's clock.
pub fn now() -> Instant {
    HELD.get().unwrap_or_else(Instant::now)
}

/// Whether this thread's clock is held.
pub fn is_held() -> bool {
    HELD.get().is_some()
}

/// Hold this thread's clock at an instant, or let it run again.
pub fn hold(at: Option<Instant>) {
    HELD.set(at);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_held_clock_stands_still_on_its_own_thread_only() {
        let at = Instant::now() + Duration::from_secs(100);
        hold(Some(at));
        assert!(is_held());
        assert_eq!(now(), at);
        let elsewhere = std::thread::spawn(|| (is_held(), now())).join().unwrap();
        assert!(!elsewhere.0 && elsewhere.1 < at);
        hold(None);
        assert!(!is_held() && now() < at);
    }
}
