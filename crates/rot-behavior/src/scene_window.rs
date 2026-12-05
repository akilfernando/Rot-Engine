//! `host.window` state in a Play session: what the host reported and what
//! scripts asked for. Window state never reaches the simulation: only
//! scripts that read it see it, a run without a window always reads
//! `WindowState::HEADLESS`, and requests wait for a host to take them.
use rot_scene::window_settings::{clamp_size, WindowChange, WindowRequest, WindowState};

use super::{SceneCallback, SceneFlow};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WindowSession {
    /// The window as the host last reported it.
    pub(super) reported: WindowState,
    /// Committed requests the host has not taken yet, merged.
    pub(super) pending: Option<WindowRequest>,
}

impl SceneFlow {
    pub(super) fn set_window_state(&mut self, state: WindowState) {
        self.session.window.reported = state;
    }

    /// A successful callback pass's request joins those the host has not
    /// taken yet.
    pub(super) fn commit_window(&mut self, request: WindowRequest) {
        let pending = &mut self.session.window.pending;
        *pending = Some(pending.map_or(request, |earlier| earlier.then(request)));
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

    /// What scripts asked for since the last call, merged: the host calls
    /// this once per frame, after the frame's ticks, so a frame changes the
    /// window at most once and the last call wins.
    pub fn take_window_request(&mut self) -> Option<WindowRequest> {
        self.scene_flow.session.window.pending.take()
    }
}

impl SceneCallback {
    /// The window as it was at the start of this tick.
    pub(crate) fn window(&self) -> WindowState {
        self.window.reported
    }

    fn stage_window(&self, request: WindowRequest) {
        let mut writes = self.writes.borrow_mut();
        writes.window = Some(
            writes
                .window
                .map_or(request, |earlier| earlier.then(request)),
        );
    }

    /// Stage a validated change; a size is kept within the minimum and the
    /// display the host last reported.
    pub(crate) fn window_set(&self, mut change: WindowChange) {
        if change.is_empty() {
            return;
        }
        change.size = change
            .size
            .map(|size| clamp_size(size, self.window.reported.display()));
        self.stage_window(WindowRequest {
            reset: false,
            change,
        });
    }
}
