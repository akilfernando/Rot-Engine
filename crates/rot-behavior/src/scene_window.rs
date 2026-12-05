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
        self.save_window(&request);
    }

    /// Remember a choice with the other player settings, in the same file
    /// and with the same atomic write as quality and bindings. Nothing is
    /// written when the saved choice would not change, so a script that
    /// asks every frame does not write every frame.
    fn save_window(&self, request: &WindowRequest) {
        use crate::save_settings::update_window;
        let mut saves = self.saves.borrow_mut();
        let saves = std::sync::Arc::make_mut(&mut saves);
        let before = saves.settings();
        let mut after = before.clone();
        update_window(&mut after, request);
        if after != before {
            saves.update_settings(|settings| update_window(settings, request));
        }
    }
}

/// The window choice saved in a game's default slot, read before its
/// window opens so the first frame already has it. `None` when nothing is
/// saved or the slot cannot be read.
pub fn saved_window(store: &rot_support::save_data::SaveStore) -> Option<WindowChange> {
    let slot = store.load(crate::lua_save::DEFAULT_SLOT).ok()?;
    let settings = slot.data.get(crate::lua_save::SETTINGS_KEY)?.as_object()?;
    crate::save_settings::window(settings)
}

impl crate::Runtime {
    /// The host reports its window before each frame's ticks. A run that
    /// never reports keeps `WindowState::HEADLESS`.
    pub fn set_window_state(&mut self, state: WindowState) {
        self.scene_flow.set_window_state(state);
    }

    /// Save a change the host already made (F11), without asking the host
    /// for it again.
    pub fn remember_window(&mut self, change: WindowChange) {
        self.scene_flow.save_window(&WindowRequest {
            reset: false,
            change,
        });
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

    /// Stage a return to the project's window; the saved choice is cleared.
    pub(crate) fn window_reset(&self) {
        self.stage_window(WindowRequest {
            reset: true,
            change: WindowChange::default(),
        });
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
