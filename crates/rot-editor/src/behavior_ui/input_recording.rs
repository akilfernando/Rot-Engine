use super::{Request, RunKey, RuntimeSource, RuntimeUi};
use crate::behavior_worker::{RecordedPlay, RecordingProgress};
use crate::strings::Text;
use rot_scene::physics_settings::PhysicsSettings;
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) struct RecordingArm {
    pub(crate) path: PathBuf,
    pub(crate) revision: u64,
    pub(crate) assets: Option<u64>,
    pub(crate) case_bytes: usize,
    pub(crate) expected_physics: Arc<PhysicsSettings>,
}

#[derive(Clone)]
pub(super) struct RecordingSettings {
    pub(super) case_bytes: usize,
    pub(super) expected_physics: Arc<PhysicsSettings>,
}

pub(super) enum InputRecording {
    Armed(RecordingArm),
    Resetting {
        key: RunKey,
        settings: RecordingSettings,
    },
    Running(RunKey),
    Stopping {
        run: RunKey,
        acknowledgement: RunKey,
    },
}

impl RuntimeUi {
    pub(crate) fn arm_input_recording(&mut self, arm: RecordingArm) -> Result<(), &'static str> {
        if self.in_play_mode() || self.play_transition_pending() || self.shutdown {
            return Err(Text::PlayCheckRecordStopFirst.plain());
        }
        self.recording_result = None;
        self.input_recording = Some(InputRecording::Armed(arm));
        Ok(())
    }

    pub(crate) fn cancel_recording_arm(&mut self) {
        if self.recording_armed() {
            self.input_recording = None;
        }
    }

    pub(crate) fn recording_armed(&self) -> bool {
        matches!(self.input_recording, Some(InputRecording::Armed(_)))
    }

    pub(crate) fn take_recording_result(&mut self) -> Option<Result<RecordedPlay, &'static str>> {
        self.recording_result.take()
    }

    pub(crate) fn recording_status(&self) -> Option<String> {
        match self.input_recording.as_ref()? {
            InputRecording::Armed(_) => Some(Text::PlayCheckRecordingArmed.plain().into()),
            InputRecording::Resetting { .. } => {
                Some(Text::PlayCheckRecordingStarting.plain().into())
            }
            InputRecording::Running(key) => {
                let progress = self
                    .frame
                    .as_ref()
                    .filter(|frame| frame.key == *key)
                    .and_then(|frame| frame.recording);
                let (label, frames) = match progress {
                    Some(RecordingProgress::Limited { frames }) => {
                        (Text::PlayCheckRecordingLimit, frames)
                    }
                    Some(RecordingProgress::Interrupted(reason)) => return Some(reason.into()),
                    Some(RecordingProgress::Recording { frames }) => {
                        (Text::PlayCheckRecordingCount, frames)
                    }
                    None => (Text::PlayCheckRecordingCount, 0),
                };
                Some(label.plain().replace("{frames}", &frames.to_string()))
            }
            InputRecording::Stopping { .. } => {
                Some(Text::PlayCheckRecordingFinishing.plain().into())
            }
        }
    }

    pub(super) fn take_recording_arm(
        &mut self,
        source: RuntimeSource<'_>,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Option<RecordingSettings> {
        let InputRecording::Armed(arm) = self
            .input_recording
            .take_if(|recording| matches!(recording, InputRecording::Armed(_)))?
        else {
            unreachable!()
        };
        let eligible = matches!(source, RuntimeSource::Components(session, ..) if
            session.path() == Some(arm.path.as_path()) && !session.is_dirty())
            && source.revision() == arm.revision
            && assets.map(rot_assets::AssetStore::revision) == arm.assets;
        if eligible {
            Some(RecordingSettings {
                case_bytes: arm.case_bytes,
                expected_physics: arm.expected_physics,
            })
        } else {
            self.recording_result = Some(Err(Text::PlayCheckRecordingSourceChanged.plain()));
            None
        }
    }

    pub(super) fn interrupt_input_recording(&mut self, reason: &'static str) {
        if self.input_recording.take().is_some() {
            self.recording_result = Some(Err(reason));
        }
    }

    pub(super) fn recorded_play_request(&mut self, key: RunKey) -> Request {
        if let Some(InputRecording::Resetting {
            key: source,
            settings,
        }) = &self.input_recording
        {
            if *source == key {
                let settings = settings.clone();
                self.input_recording = Some(InputRecording::Running(key));
                return Request::RecordPlay { key, settings };
            }
        }
        Request::Play(key)
    }

    pub(super) fn acknowledge_recording_stop(
        &mut self,
        key: RunKey,
        captured: Option<RecordedPlay>,
    ) {
        if let Some(InputRecording::Stopping {
            run,
            acknowledgement,
        }) = self.input_recording
        {
            if acknowledgement == key {
                self.input_recording = None;
                self.recording_result = Some(
                    captured
                        .filter(|recorded| recorded.key == run)
                        .ok_or(Text::PlayCheckRecordingInterrupted.plain()),
                );
                return;
            }
        }
        self.interrupt_input_recording(Text::PlayCheckRecordingInterrupted.plain());
    }
}
