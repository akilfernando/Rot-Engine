use super::{
    check, ActionFrame, CheckIdentity, ComponentWorkspace, Host, Page, PlayCheck, Snapshot,
};
use crate::behavior_ui::RecordingArm;
use crate::behavior_worker::RecordingOutcome;
use crate::strings::Text;
use rot_scene::physics_settings::PhysicsSettings;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Pin {
    path: PathBuf,
    revision: u64,
    assets: Option<u64>,
    draft: u64,
    identity: CheckIdentity,
}

pub(super) enum Verify {
    Arm { pin: Pin, case_bytes: usize },
    Use(Pin),
}

pub(super) struct Verified {
    pub(super) action: Verify,
    pub(super) physics: Arc<PhysicsSettings>,
}

impl Verify {
    pub(super) fn pin(&self) -> &Pin {
        match self {
            Self::Arm { pin, .. } | Self::Use(pin) => pin,
        }
    }

    pub(super) fn identity(&self) -> &CheckIdentity {
        &self.pin().identity
    }
}

struct RecordedFrames {
    frames: Vec<ActionFrame>,
    limited: bool,
}

#[derive(Default)]
pub(super) struct Recording {
    draft: u64,
    pin: Option<Pin>,
    ready: Option<RecordedFrames>,
    pub(super) verified: Option<Verified>,
    pub(super) revision: u64,
    pub(super) can_arm: bool,
    pub(super) can_cancel_arm: bool,
}

impl Recording {
    pub(super) fn replace_draft(&mut self) {
        self.draft += 1;
        self.discard();
    }

    pub(super) fn discard(&mut self) {
        self.pin = None;
        self.ready = None;
        self.verified = None;
    }

    pub(super) fn active(&self) -> bool {
        self.pin.is_some()
    }

    pub(super) fn ready_status(&self) -> Option<String> {
        self.ready.as_ref().map(|ready| {
            let status = if ready.limited {
                Text::PlayCheckRecordingLimit
            } else {
                Text::PlayCheckRecordingReady
            };
            status
                .plain()
                .replace("{frames}", &ready.frames.len().to_string())
        })
    }
}

impl Host {
    fn recording_matches_draft(&self, pin: &Pin) -> bool {
        self.recording.draft == pin.draft
            && self.draft_path.as_ref() == Some(&pin.path)
            && self.destination_file.is_empty()
            && self
                .draft
                .as_ref()
                .is_some_and(|case| case.scene_load.is_none() && case.identity == pin.identity)
    }

    pub(super) fn verify_recording_arm(&self, snapshot: &Snapshot) -> Result<Verify, String> {
        if !self.recording.can_arm || self.recording.active() {
            return Err(Text::PlayCheckRecordStopFirst.plain().into());
        }
        let case = self
            .draft
            .as_ref()
            .ok_or(Text::PlayCheckRecordingPrepare.plain())?;
        if !self.destination_file.is_empty()
            || case.scene_load.is_some()
            || case.identity.scene_sha256 != snapshot.saved.sha256()
        {
            return Err(Text::PlayCheckRecordingPrepare.plain().into());
        }
        let empty_case = PlayCheck {
            format: case.format.clone(),
            version: case.version,
            name: case.name.clone(),
            identity: case.identity.clone(),
            scene_load: None,
            frames: Vec::new(),
            expectations: case.expectations.clone(),
        };
        let case_bytes = serde_json::to_vec(&empty_case)
            .map_err(|error| error.to_string())?
            .len();
        if case_bytes + 2 > check::MAX_CASE_BYTES {
            return Err(Text::PlayCheckRecordingCaseTooLarge.plain().into());
        }
        Ok(Verify::Arm {
            pin: Pin {
                path: snapshot.path.clone(),
                revision: self.recording.revision,
                assets: snapshot.store().map(rot_assets::AssetStore::revision),
                draft: self.recording.draft,
                identity: case.identity.clone(),
            },
            case_bytes,
        })
    }

    pub(super) fn verify_recording_use(&self) -> Result<Verify, String> {
        if let Some(pin) = &self.recording.pin {
            if self.recording.ready.is_some() && self.recording_matches_draft(pin) {
                return Ok(Verify::Use(pin.clone()));
            }
        }
        Err(Text::PlayCheckRecordingScopeChanged.plain().into())
    }
}

impl ComponentWorkspace {
    fn recording_matches_source(&self, pin: &Pin) -> bool {
        let Some((session, assets)) = self.play_recording_workspace() else {
            return false;
        };
        !session.is_dirty()
            && session.revision() == pin.revision
            && session.path() == Some(pin.path.as_path())
            && !self.assets_loading()
            && assets.map(rot_assets::AssetStore::revision) == pin.assets
    }

    pub(in crate::scene_editor) fn poll_play_recording(&mut self) {
        if self.play_checks.recording.pin.is_none() {
            self.play_recording_runtime().cancel_recording_arm();
        }
        if let Some(result) = self.play_recording_runtime().take_recording_result() {
            let host = &self.play_checks;
            if let Some(pin) = &host.recording.pin {
                if host.recording_matches_draft(pin) && self.recording_matches_source(pin) {
                    let host = &mut self.play_checks;
                    host.open = true;
                    host.page = Page::Edit;
                    match result.map(|recorded| recorded.outcome) {
                        Ok(RecordingOutcome::Captured {
                            frames,
                            limit_reached,
                        }) => {
                            host.edit_message.clear();
                            host.recording.ready = Some(RecordedFrames {
                                frames,
                                limited: limit_reached,
                            });
                        }
                        Ok(RecordingOutcome::Interrupted(reason)) | Err(reason) => {
                            host.recording.discard();
                            host.edit_message = reason.into();
                        }
                    }
                } else {
                    self.play_checks.recording.discard();
                    self.play_checks.edit_message =
                        Text::PlayCheckRecordingSourceChanged.plain().into();
                }
            }
        }
        let Some(Verified { action, physics }) = self.play_checks.recording.verified.take() else {
            return;
        };
        let pin = action.pin();
        let host = &self.play_checks;
        if !host.recording_matches_draft(pin) || !self.recording_matches_source(pin) {
            self.play_checks.edit_message = Text::PlayCheckRecordingSourceChanged.plain().into();
            return;
        }
        match action {
            Verify::Arm { pin, case_bytes } => {
                let armed = self
                    .play_recording_runtime()
                    .arm_input_recording(RecordingArm {
                        path: pin.path.clone(),
                        revision: pin.revision,
                        assets: pin.assets,
                        case_bytes,
                        expected_physics: physics,
                    });
                let host = &mut self.play_checks;
                match armed {
                    Ok(()) => {
                        host.recording.pin = Some(pin);
                        host.open = false;
                        host.edit_message.clear();
                    }
                    Err(error) => host.edit_message = error.into(),
                }
            }
            Verify::Use(_) => {
                let host = &mut self.play_checks;
                let Some(mut ready) = host.recording.ready.take() else {
                    return;
                };
                let draft = host.draft.as_mut().expect("matched recording draft");
                std::mem::swap(&mut draft.frames, &mut ready.frames);
                if let Err(error) = draft.encode() {
                    std::mem::swap(&mut draft.frames, &mut ready.frames);
                    host.recording.ready = Some(ready);
                    host.edit_message = error;
                } else {
                    host.recording.discard();
                    host.frame_page = 0;
                    host.edit_message = Text::PlayCheckRecordingUsed.plain().into();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Completion, Job};
    use super::*;
    use std::sync::{atomic::AtomicBool, mpsc};

    #[test]
    fn cancelling_a_queued_verification_keeps_the_recording_out_of_the_draft() {
        let mut host = Host::default();
        host.new_play_check(Some(std::path::Path::new("scene.json")));
        let identity = host.draft.as_ref().unwrap().identity.clone();
        let pin = Pin {
            path: PathBuf::from("scene.json"),
            revision: 0,
            assets: None,
            draft: host.recording.draft,
            identity,
        };
        let actions = [
            Verify::Arm {
                pin: pin.clone(),
                case_bytes: 500,
            },
            Verify::Use(pin.clone()),
        ];
        for (index, action) in actions.into_iter().enumerate() {
            let (sender, receiver) = mpsc::sync_channel(1);
            let cancel = Arc::new(AtomicBool::new(false));
            host.active = Some(Job {
                id: (index + 1) as u64,
                kind: "verify recording",
                state: "running",
                dismissed: false,
                trial: false,
                path: pin.path.clone(),
                cancel: cancel.clone(),
                receiver,
            });
            host.recording.ready = Some(RecordedFrames {
                frames: vec![ActionFrame::default(); 3],
                limited: false,
            });
            sender
                .send(Ok(Completion::RecordingVerified(Verified {
                    action,
                    physics: Arc::default(),
                })))
                .unwrap();
            cancel.store(true, std::sync::atomic::Ordering::Release);
            host.poll();
            assert!(host.recording.verified.is_none());
            assert_eq!(host.recording.ready.as_ref().unwrap().frames.len(), 3);
            assert_eq!(host.draft.as_ref().unwrap().frames.len(), 2);
            assert_eq!(
                host.edit_message,
                Text::PlayCheckRecordingVerificationCancelled.plain()
            );
        }
    }
}
