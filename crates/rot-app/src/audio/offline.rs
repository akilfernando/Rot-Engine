//! Output into memory in place of a device, for tests that compare what a
//! game plays. It opens no device and plays nothing aloud.
use super::{
    beat::{Ending, Line},
    gain::Curve,
    mixer::{Device, Values, VoiceRequest},
    OutputStatus,
};
use kira::backend::{Backend, Renderer};
use rot_assets::ResolvedSound;
use rot_scene::{
    audio_beat::{BeatClock, BeatUnit},
    audio_mixer::AudioMixerState,
    component_audio::{AudioFrame, AudioPose},
};
use std::sync::Arc;

/// Frames per second an offline output renders.
pub const OFFLINE_SAMPLE_RATE: u32 = 48_000;

pub(super) struct Offline(Option<Renderer>, Arc<Line>);

impl Backend for Offline {
    type Settings = (Arc<Line>, u32);
    type Error = &'static str;

    fn setup((line, rate): Self::Settings, _: usize) -> Result<(Self, u32), Self::Error> {
        Ok((Self(None, line), rate))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), Self::Error> {
        self.0 = Some(renderer);
        Ok(())
    }
}

impl Offline {
    /// Render interleaved stereo into `samples`.
    pub(super) fn render(&mut self, samples: &mut [f32]) {
        let Some(renderer) = self.0.as_mut() else {
            samples.fill(0.0);
            return;
        };
        for chunk in samples.chunks_mut(2048) {
            self.1.read(|| renderer.on_start_processing());
            renderer.process(chunk, 2);
        }
    }
}

/// The device an Output plays through: the audio output, or memory.
pub(super) enum Sink {
    Live(Box<Device>),
    Offline(Box<Device<Offline>>),
}

macro_rules! each {
    ($sink:expr, $device:ident => $body:expr) => {
        match $sink {
            Sink::Live($device) => $body,
            Sink::Offline($device) => $body,
        }
    };
}

impl Sink {
    pub(super) fn open(
        offline: Option<u32>,
        guard: Option<super::PlaybackGuard>,
        mixer: &rot_scene::audio_mixer::AudioMixerState,
    ) -> Result<Self, String> {
        if let Some(rate) = offline {
            Device::<Offline>::new_offline(rate, mixer)
                .map(|device| Self::Offline(Box::new(device)))
        } else {
            Device::open(guard, mixer).map(|device| Self::Live(Box::new(device)))
        }
    }

    pub(super) fn failed(&mut self) -> bool {
        match self {
            Self::Live(device) => device.failed(),
            Self::Offline(_) => false,
        }
    }

    pub(super) fn set_mixer(
        &mut self,
        mixer: &Arc<AudioMixerState>,
        hard_paused: bool,
        game_paused: bool,
    ) {
        each!(self, device => device.set_mixer(mixer, hard_paused, game_paused))
    }

    pub(super) fn set_muted(&mut self, muted: bool, immediately: bool) {
        each!(self, device => device.set_muted(muted, immediately))
    }

    pub(super) fn set_monitor(&mut self, monitor: &super::BusMonitor) {
        each!(self, device => device.set_monitor(monitor))
    }

    pub(super) fn peaks(&self) -> std::collections::BTreeMap<String, f32> {
        each!(self, device => device.peaks())
    }

    pub(super) fn reductions(&self) -> std::collections::BTreeMap<String, f32> {
        each!(self, device => device.reductions())
    }

    pub(super) fn ducks(&self) -> std::collections::BTreeMap<String, f32> {
        each!(self, device => device.ducks())
    }

    pub(super) fn frame(&mut self, frame: Option<&Arc<AudioFrame>>, listener: Option<AudioPose>) {
        each!(self, device => device.frame(frame, listener))
    }

    pub(super) fn set_motion(
        &mut self,
        motion: Option<&Arc<rot_scene::component_audio::AudioMotion>>,
    ) {
        each!(self, device => device.set_motion(motion))
    }

    pub(super) fn line(&self) -> &Arc<Line> {
        each!(self, device => device.line())
    }

    #[cfg(test)]
    pub(super) fn cues(&self) -> Vec<&super::beat::VoiceCue> {
        each!(self, device => device.cues().collect())
    }

    pub(super) fn set_clock(&mut self, clock: Option<&BeatClock>, leads: bool) {
        each!(self, device => device.set_clock(clock, leads))
    }

    pub(super) fn cancel_beat(&mut self, id: &str) {
        each!(self, device => device.cancel_beat(id))
    }

    pub(super) fn end_source(&mut self, id: &str, at: (u64, i64, BeatUnit), ending: Ending) {
        each!(self, device => device.end_source(id, at, ending))
    }

    pub(super) fn fade_waiting(&mut self, id: &str, seconds: f32) {
        each!(self, device => device.fade_waiting(id, seconds))
    }

    pub(super) fn stop_source(&mut self, id: &str) {
        each!(self, device => device.stop_source(id))
    }

    pub(super) fn keep_sources(&mut self, kept: &std::collections::BTreeSet<String>) {
        each!(self, device => device.keep_sources(kept))
    }

    pub(super) fn source_positions(&self) -> std::collections::BTreeMap<String, (f64, bool)> {
        each!(self, device => device.source_positions())
    }

    pub(super) fn pause_source(&mut self, id: &str) {
        each!(self, device => device.pause_source(id))
    }

    pub(super) fn resume_source(&mut self, id: &str) -> bool {
        each!(self, device => device.resume_source(id))
    }

    pub(super) fn set_source(&mut self, id: &str, values: Values) {
        each!(self, device => device.set_source(id, values))
    }

    pub(super) fn fade_source(&mut self, id: &str, volume: f32, seconds: f32, curve: Curve) {
        each!(self, device => device.fade_source(id, volume, seconds, curve))
    }

    pub(super) fn play(
        &mut self,
        id: &str,
        clip: &ResolvedSound,
        request: VoiceRequest,
    ) -> OutputStatus {
        each!(self, device => device.play(id, clip, request))
    }

    pub(super) fn render(&mut self, samples: &mut [f32]) {
        match self {
            Self::Offline(device) => device.render(samples),
            Self::Live(_) => samples.fill(0.0),
        }
    }
}
