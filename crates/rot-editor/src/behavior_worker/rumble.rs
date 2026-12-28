//! Only the UI thread owns the device. A quiet tick may replace the latest
//! frame before the UI sees it, so keep the last motor command separately.
use super::Worker;
use rot_app::{RumbleControl, RumbleOutput, RumbleStop};
use rot_scene::input::{GamepadFrame, RumbleCommand};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Pending {
    // A tick keeps the epoch it started in. Revocation never waits on the VM.
    epoch: AtomicU64,
    command: Mutex<Option<RumbleCommand>>,
}

impl Pending {
    pub(super) fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    pub(super) fn invalidate(&self) {
        let mut slot = self.command.lock().unwrap_or_else(|p| p.into_inner());
        self.epoch.fetch_add(1, Ordering::SeqCst);
        *slot = None;
    }

    pub(super) fn publish(&self, epoch: u64, command: RumbleCommand) {
        let mut slot = self.command.lock().unwrap_or_else(|p| p.into_inner());
        if epoch == self.epoch() {
            *slot = Some(command);
        }
    }
}

/// Per-window presentation, driven once per UI frame, even between VM ticks.
#[derive(Default)]
pub(crate) struct PlayRumble {
    control: RumbleControl,
    epoch: u64,
    last: Option<Instant>,
    unavailable: bool,
}

impl PlayRumble {
    pub(crate) fn stop(
        &mut self,
        worker: Option<&Worker>,
        reason: RumbleStop,
        output: &mut dyn RumbleOutput,
    ) {
        if let Some(worker) = worker {
            worker.shared.rumble.invalidate();
        }
        self.control.stop_for(reason, output);
    }

    pub(crate) fn update(
        &mut self,
        worker: Option<&Worker>,
        live: bool,
        pad: &GamepadFrame,
        focused: bool,
        now: Instant,
        output: &mut dyn RumbleOutput,
    ) -> bool {
        let previous = self.last.replace(now);
        let unavailable = !pad.connected || !focused;
        // Discard commands produced while unfocused, including a tick still
        // in flight on the frame focus returns or a new first pad appears.
        if pad.device_changed || self.unavailable != unavailable {
            self.unavailable = unavailable;
            self.stop(
                worker,
                if focused {
                    RumbleStop::Disconnected
                } else {
                    RumbleStop::FocusLost
                },
                output,
            );
            // Native input is installed later in this UI frame. Even a
            // tick committed during stop() can still see the old pad.
            return false;
        }
        // Process device changes even while the UI awaits the Play acknowledgement.
        let Some(worker) = worker.filter(|_| live) else {
            self.control.stop_for(RumbleStop::Stopped, output);
            return false;
        };
        if unavailable {
            return false;
        }
        let shared = &worker.shared;
        if let Some(last) = previous {
            self.control
                .advance(now.saturating_duration_since(last), output);
        }
        // Keep the slot through the device call. A worker-side pause or
        // scene change cannot revoke a pulse between validation and play.
        // Never wait on a worker publication in the UI frame.
        let Ok(mut slot) = shared.rumble.command.try_lock() else {
            return true;
        };
        let epoch = shared.rumble.epoch();
        if epoch != self.epoch {
            self.control.stop_for(RumbleStop::Stopped, output);
            self.epoch = epoch;
        }
        if let Some(command) = slot.take() {
            if shared.input_enabled.load(Ordering::SeqCst)
                && !shared.cancel.load(Ordering::SeqCst)
                && rot_app::rumble_allowed()
            {
                self.control.command(command, output);
            }
        }
        drop(slot);
        self.control.is_playing()
    }
}
