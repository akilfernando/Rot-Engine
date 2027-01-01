//! A script's `host.load_scene_async` in a windowed game: the next scene is
//! prepared on a thread while the running scene keeps ticking, drawing,
//! taking Game UI input and playing sound. The thread's stage is reported
//! to the runtime before each tick, and the switch uses the scene it
//! prepared. A headless game lets the runtime count one stage per tick.
use super::{PlayerApp, StartTarget};
use rot_app::Application;
use rot_behavior::{Runtime, SCENE_LOAD_STAGES};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{mpsc, Arc};

pub(super) struct Preparing {
    serial: u64,
    stages: Arc<AtomicU8>,
    receive: mpsc::Receiver<Result<StartTarget, String>>,
    ready: Option<StartTarget>,
}

impl PlayerApp {
    /// Before a tick: start preparing a load a script asked for, and report
    /// how far it is. A failed preparation ends the load with a Console
    /// warning; the scene goes on.
    pub(super) fn report_scene_load(&mut self) {
        if !self.asynchronous_start {
            return;
        }
        let Some(load) = self.runtime.as_ref().and_then(Runtime::scene_load) else {
            self.preparing = None;
            return;
        };
        let (serial, file) = (load.serial, load.file.clone());
        if self.preparing.as_ref().map(|preparing| preparing.serial) != Some(serial) {
            self.preparing = None;
            match self.start_preparing(serial, &file) {
                Ok(preparing) => self.preparing = Some(preparing),
                Err(reason) => return self.fail_scene_load(serial, &reason),
            }
        }
        let preparing = self.preparing.as_mut().expect("started above");
        if preparing.ready.is_none() {
            match preparing.receive.try_recv() {
                Ok(Ok(target)) => preparing.ready = Some(target),
                Ok(Err(reason)) => return self.fail_scene_load(serial, &reason),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return self.fail_scene_load(serial, "The scene could not be prepared.");
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        // Ready only once the prepared scene is in hand.
        let stage = if preparing.ready.is_some() {
            SCENE_LOAD_STAGES
        } else {
            preparing
                .stages
                .load(Ordering::Relaxed)
                .min(SCENE_LOAD_STAGES - 1)
        };
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.report_scene_load_stage(serial, stage);
        }
    }

    fn start_preparing(&self, serial: u64, file: &str) -> Result<Preparing, String> {
        let (root, route) = self.destination(file)?;
        let (send, receive) = mpsc::sync_channel(1);
        let stages = Arc::new(AtomicU8::new(0));
        let counted = Arc::clone(&stages);
        let dt = self.fixed_dt;
        // Shares the running scene's decoded clips; no clip data is copied.
        let previous = self.clips.clone();
        let addressed = self.parts.addressed();
        std::thread::Builder::new()
            .name("rot-scene-load".into())
            .spawn(move || {
                let _ = send.send(StartTarget::load_counting(
                    &root,
                    &route,
                    dt,
                    &previous,
                    addressed.as_deref(),
                    &counted,
                ));
            })
            .map_err(|error| error.to_string())?;
        Ok(Preparing {
            serial,
            stages,
            receive,
            ready: None,
        })
    }

    fn fail_scene_load(&mut self, serial: u64, reason: &str) {
        self.preparing = None;
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        runtime.fail_scene_load(serial, reason);
        if let Some(entry) = runtime.script_logs().last() {
            super::emit_script_entries(
                std::slice::from_ref(entry),
                self.script_logs_to_stderr,
                runtime,
            );
        }
    }

    /// The scene prepared for the load whose activation is the request
    /// just taken. A load that gave way to another request is dropped.
    pub(super) fn take_prepared(&mut self, activated: Option<u64>) -> Option<StartTarget> {
        let preparing = self.preparing.take()?;
        if self.queued_load.is_none() || activated != Some(preparing.serial) {
            // Still loading: keep preparing it.
            if self
                .runtime
                .as_ref()
                .and_then(Runtime::scene_load)
                .map(|l| l.serial)
                == Some(preparing.serial)
            {
                self.preparing = Some(preparing);
            }
            return None;
        }
        preparing.ready
    }

    /// Switch to a prepared scene. Kept objects and the session are read
    /// now, at the switch tick; a refused carry cancels the load.
    pub(super) fn switch_to_prepared(
        &mut self,
        target: StartTarget,
        host_tick: u64,
    ) -> Result<bool, String> {
        self.queued_load = None;
        self.pending_kept = None;
        match self.runtime.as_ref().map(Runtime::kept_objects) {
            Some(Err(refusal)) => {
                self.refuse_load(refusal, None);
                return Ok(false);
            }
            Some(Ok(kept)) => self.pending_kept = kept,
            None => {}
        }
        self.live_step_committed();
        self.commit_start_transition(target, host_tick)
            .map_err(Self::start_error)?;
        Ok(true)
    }
}
