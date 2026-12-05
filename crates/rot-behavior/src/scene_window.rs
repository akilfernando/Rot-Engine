//! `host.window` state in a Play session: what the host reported. Window
//! state never reaches the simulation: only scripts that read it see it,
//! and a run without a window always reads `WindowState::HEADLESS`.
use rot_scene::window_settings::WindowState;

use super::{SceneCallback, SceneFlow};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WindowSession {
    /// The window as the host last reported it.
    pub(super) reported: WindowState,
}

impl SceneFlow {
    pub(super) fn set_window_state(&mut self, state: WindowState) {
        self.session.window.reported = state;
    }
}

impl crate::Runtime {
    /// The host reports its window before each frame's ticks. A run that
    /// never reports keeps `WindowState::HEADLESS`.
    pub fn set_window_state(&mut self, state: WindowState) {
        self.scene_flow.set_window_state(state);
    }

    /// The window scripts read with `host.window.get()`.
    pub fn window_state(&self) -> WindowState {
        self.scene_flow.session.window.reported
    }
}

impl SceneCallback {
    /// The window as it was at the start of this tick.
    pub(crate) fn window(&self) -> WindowState {
        self.window.reported
    }
}
