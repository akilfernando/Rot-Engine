//! Simulate: the scene runs as in Play, with no player input, and the Scene
//! view stays in front. The worker holds what the game sees; see
//! `behavior_worker::simulate`.
use super::RuntimeUi;

/// What asked for the run to start or go on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StartFrom {
    /// An edit during Play or Simulate: the same kind of run, from the new
    /// scene.
    Restart,
    Play,
    Simulate,
}

impl RuntimeUi {
    /// The run on show is Simulate's.
    pub(crate) fn simulating(&self) -> bool {
        self.simulate && self.play_view_continues()
    }

    /// An agent's Reset makes an ordinary run, which takes its input.
    pub(super) fn reset_for_play(&mut self) {
        self.simulate = false;
    }
}
