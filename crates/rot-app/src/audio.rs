//! Cross-platform device output for committed cues and Audio Source commands.
use rot_assets::ResolvedSound;
use rot_scene::{
    audio_mixer::{AudioMixerState, SFX_BUS, UI_BUS},
    component_audio::{
        AudioCommand, AudioFrame, AudioMotion, AudioPose, SourceAction, SourceFade, Variation,
    },
    localization::assets::AssetChoices,
    SceneDrawFrame,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

mod bus_effects;
mod device;
mod duck;
mod gain;
mod meter;
mod mixer;
mod offline;
use gain::Curve;
use mixer::{Route, Values, VoiceRequest};
use offline::Sink;
pub use offline::OFFLINE_SAMPLE_RATE;

pub const MAX_ACTIVE_VOICES: usize = 64;
pub type Sounds = BTreeMap<String, Arc<ResolvedSound>>;
pub type PlaybackGuard = Arc<dyn Fn() -> bool + Send + Sync>;

pub fn sound_durations(sounds: &Sounds) -> BTreeMap<String, f64> {
    sounds
        .iter()
        .map(|(id, clip)| (id.clone(), clip.duration_seconds()))
        .collect()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputStatus {
    Idle,
    Ready,
    Paused,
    Unavailable,
    MissingAsset,
    VoiceLimit,
}

/// The editor's Mute and Solo per bus, for listening while the game plays.
/// Like Mute Audio it is not saved, never changes a bus's volume or what
/// scripts read back, and a built game never sets it. A bus is heard when it
/// is not muted and either no bus is soloed or it is. Master is never
/// soloed, so sources routed straight to Master are silent during a Solo;
/// Master's own mute is Mute Audio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BusMonitor {
    pub muted: BTreeSet<String>,
    pub soloed: BTreeSet<String>,
}

impl BusMonitor {
    pub fn heard(&self, bus: &str) -> bool {
        !self.muted.contains(bus) && (self.soloed.is_empty() || self.soloed.contains(bus))
    }
}

/// The mixer inputs applied at a committed game tick. Resolving a bus uses
/// those inputs without opening a device or advancing the mixer's fades.
#[derive(Clone, Debug)]
pub struct MixSnapshot {
    mixer: Arc<AudioMixerState>,
    frame: Option<Arc<AudioFrame>>,
    pub listener_position: Option<[f32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbTarget {
    pub base: f32,
    pub target: f32,
}

impl MixSnapshot {
    pub fn reverb(&self, bus_id: &str) -> Option<ReverbTarget> {
        let bus = self
            .mixer
            .settings
            .buses
            .iter()
            .find(|bus| bus.id == bus_id)?;
        let target = self
            .listener_position
            .zip(self.frame.as_ref())
            .filter(|_| bus_id != rot_scene::audio_mixer::MASTER_BUS)
            .map_or(bus.reverb, |(position, frame)| {
                rot_scene::audio_zone::zone_reverb(
                    bus.reverb,
                    bus_id,
                    &frame.zones,
                    glam::DVec3::from_array(position.map(f64::from)),
                )
            });
        Some(ReverbTarget {
            base: bus.reverb,
            target,
        })
    }
}

#[derive(Default)]
pub struct Output {
    sounds: Sounds,
    guard: Option<PlaybackGuard>,
    last_commit: Option<u64>,
    hard_paused: bool,
    game_paused: bool,
    mixer: Arc<AudioMixerState>,
    status: Option<OutputStatus>,
    unavailable: bool,
    device: Option<Sink>,
    /// Renders into memory instead of the audio output.
    offline: bool,
    /// Mute Audio: everything is silenced after Master. Bus volumes, fades
    /// and what scripts read back are unchanged.
    muted: bool,
    /// The editor's Mute and Solo per bus.
    monitor: BusMonitor,
    frame: Option<Arc<AudioFrame>>,
    listener: Option<AudioPose>,
    /// The frame's shifts from motion, for a device opened later.
    motion: Option<Arc<AudioMotion>>,
    /// What the shown language plays instead of the sounds the game names.
    language: Option<Arc<AssetChoices>>,
    values: BTreeMap<String, Values>,
    /// Plays held while their bus is paused, with what each picked and the
    /// fade in each starts with.
    pending_plays: BTreeMap<String, (Variation, Option<SourceFade>)>,
}

impl Output {
    pub fn reset(&mut self, sounds: Sounds) {
        self.reset_scoped(sounds, None);
    }

    pub fn reset_scoped(&mut self, sounds: Sounds, guard: Option<PlaybackGuard>) {
        *self = Self {
            sounds,
            guard,
            offline: self.offline,
            muted: self.muted,
            monitor: std::mem::take(&mut self.monitor),
            ..Self::default()
        };
    }

    /// Start the next scene's run on this output, keeping the voices of
    /// the Audio Sources in `kept` (those that arrived on kept objects; see
    /// `rot_behavior::Runtime::kept_sounds`) where they are, and retiring
    /// every other voice. The next scene's commit revisions count from the
    /// start again. With nothing kept this is [`Output::reset_scoped`].
    pub fn carry(&mut self, sounds: Sounds, guard: Option<PlaybackGuard>, kept: &BTreeSet<String>) {
        if kept.is_empty() {
            return self.reset_scoped(sounds, guard);
        }
        if let Some(device) = &mut self.device {
            device.keep_sources(kept);
        }
        self.sounds = sounds;
        self.guard = guard;
        self.last_commit = None;
        self.values.retain(|id, _| kept.contains(id));
        self.pending_plays.retain(|id, _| kept.contains(id));
    }

    /// Each Audio Source voice the output holds: its position in seconds in
    /// its clip, and whether it is paused. Empty with no device. An offline
    /// output moves only as [`Output::render`] renders.
    pub fn source_positions(&self) -> BTreeMap<String, (f64, bool)> {
        self.device
            .as_ref()
            .map(Sink::source_positions)
            .unwrap_or_default()
    }

    pub fn stop(&mut self) {
        *self = Self {
            offline: self.offline,
            muted: self.muted,
            monitor: std::mem::take(&mut self.monitor),
            ..Self::default()
        };
    }

    /// Silence or restore everything this output plays, over the short ramp
    /// a bus volume change takes. Voices keep playing while muted, so
    /// unmuting in the middle of a sound is heard from where it is.
    pub fn set_muted(&mut self, muted: bool) {
        if self.muted != muted {
            self.muted = muted;
            if let Some(device) = &mut self.device {
                device.set_muted(muted, false);
            }
        }
    }

    pub fn muted(&self) -> bool {
        self.muted
    }

    /// The editor's Mute and Solo; see [`BusMonitor`]. A change ramps as
    /// Mute Audio does, and it survives the per-run rebuild.
    pub fn set_monitor(&mut self, monitor: &BusMonitor) {
        if &self.monitor != monitor {
            self.monitor = monitor.clone();
            if let Some(device) = &mut self.device {
                device.set_monitor(monitor);
            }
        }
    }

    pub fn monitor(&self) -> &BusMonitor {
        &self.monitor
    }

    /// The peak sample each bus played since the last call, by bus ID,
    /// with Master after its volume and before Mute Audio. Reading resets
    /// them. Empty with no device; a bus with no voices is left out.
    pub fn peaks(&self) -> BTreeMap<String, f32> {
        self.device.as_ref().map(Sink::peaks).unwrap_or_default()
    }

    /// How far each compressor pulled its bus down since the last call, in
    /// decibels, by bus ID: Master and each bus with a compressor and
    /// voices. Reading resets them. Empty with no device.
    pub fn reductions(&self) -> BTreeMap<String, f32> {
        self.device
            .as_ref()
            .map(Sink::reductions)
            .unwrap_or_default()
    }

    /// How far each Duck held its bus down since the last call, in
    /// decibels, by bus ID: each bus with a Duck and voices. Reading resets
    /// them. Empty with no device. Only the Audio Mixer pane reads it.
    pub fn ducks(&self) -> BTreeMap<String, f32> {
        self.device.as_ref().map(Sink::ducks).unwrap_or_default()
    }

    /// An output that renders into memory at [`OFFLINE_SAMPLE_RATE`] and
    /// opens no device. Read what it played with [`Output::render`].
    pub fn offline(sounds: Sounds) -> Self {
        Self {
            sounds,
            offline: true,
            ..Self::default()
        }
    }

    /// The next `frames` stereo frames an offline output plays, interleaved.
    /// Silence before its first voice, and from an output on a device.
    pub fn render(&mut self, frames: usize) -> Vec<f32> {
        let mut samples = vec![0.0; frames * 2];
        if let Some(device) = &mut self.device {
            device.render(&mut samples);
        }
        samples
    }

    /// Host pause also covers the debugger and single-step.
    pub fn pause(&mut self, paused: bool) {
        if self.hard_paused != paused {
            self.hard_paused = paused;
            self.sync_mixer(true);
        }
    }

    pub fn set_mixer(&mut self, mixer: &Arc<AudioMixerState>, game_paused: bool) {
        let changed = !Arc::ptr_eq(&self.mixer, mixer);
        let pause_changed =
            (self.game_paused || self.mixer.paused) != (game_paused || mixer.paused);
        if changed {
            self.mixer = Arc::clone(mixer);
        }
        self.game_paused = game_paused;
        if changed || pause_changed {
            self.sync_mixer(pause_changed);
        }
    }

    fn sync_mixer(&mut self, pause_changed: bool) {
        let paused = self.hard_paused || self.game_paused || self.mixer.paused;
        if let Some(device) = self.device.as_mut() {
            device.set_mixer(&self.mixer, self.hard_paused, self.game_paused);
            if pause_changed {
                self.status = Some(if paused {
                    OutputStatus::Paused
                } else {
                    OutputStatus::Ready
                });
            }
        }
        if pause_changed && !self.hard_paused {
            for (id, (variation, fade)) in std::mem::take(&mut self.pending_plays) {
                self.play_source(&id, None, variation, fade);
            }
        }
    }

    fn bus_paused(&self, bus: &str) -> bool {
        self.hard_paused
            || ((self.game_paused || self.mixer.paused) && self.mixer.settings.route(bus) != UI_BUS)
    }

    pub fn frame(&mut self, frame: &SceneDrawFrame, presented_at: Instant) {
        self.listener = frame.audio_listener(presented_at);
        let next = frame.audio();
        let changed = match (&self.frame, next) {
            (None, None) => false,
            (Some(previous), Some(next)) => !Arc::ptr_eq(previous, next),
            _ => true,
        };
        if changed {
            self.values.retain(|id, _| {
                let before = self.frame.as_ref().and_then(|frame| frame.emitters.get(id));
                let after = next.and_then(|frame| frame.emitters.get(id));
                before
                    .zip(after)
                    .is_some_and(|(before, after)| before.source.clip == after.source.clip)
            });
            self.pending_plays
                .retain(|id, _| next.is_some_and(|frame| frame.emitters.contains_key(id)));
            self.frame = next.cloned();
        }
        self.motion = frame.audio_motion().cloned();
        self.language = frame.language_assets().cloned();
        if let Some(device) = &mut self.device {
            device.frame(next, self.listener);
            device.set_motion(self.motion.as_ref());
        }
    }

    pub fn mix_snapshot(&self) -> MixSnapshot {
        MixSnapshot {
            mixer: Arc::clone(&self.mixer),
            frame: self.frame.clone(),
            listener_position: self.listener.map(|pose| pose.position),
        }
    }

    /// Consume a committed tick once. Single-step one-shots stay silent while
    /// paused, while a source started during Step is ready when Play resumes.
    pub fn consume<'a>(&mut self, revision: u64, cues: impl IntoIterator<Item = (&'a str, f64)>) {
        self.consume_spatial(
            revision,
            cues.into_iter().map(|(id, gain)| (id, gain, None)),
        );
    }

    pub fn consume_spatial<'a>(
        &mut self,
        revision: u64,
        cues: impl IntoIterator<Item = (&'a str, f64, Option<f64>)>,
    ) {
        self.consume_frame(
            revision,
            &[],
            cues.into_iter()
                .map(|(id, gain, pan)| (id, gain, pan, None)),
        );
    }

    pub fn consume_frame<'a>(
        &mut self,
        revision: u64,
        commands: &[AudioCommand],
        cues: impl IntoIterator<Item = (&'a str, f64, Option<f64>, Option<[f32; 3]>)>,
    ) {
        if self.last_commit.is_some_and(|last| revision <= last)
            || self.guard.as_ref().is_some_and(|guard| !guard())
        {
            return;
        }
        self.last_commit = Some(revision);
        for command in commands {
            self.command(&command.source_id, command.action);
        }
        if self.bus_paused(SFX_BUS) {
            return;
        }
        for (id, gain, pan, position) in cues {
            if pan.is_some() && gain <= 0.0 {
                continue;
            }
            self.play_voice(
                id,
                VoiceRequest {
                    managed: None,
                    bus: SFX_BUS.into(),
                    route: position.map_or(Route::Flat(pan.map(|p| p as f32)), Route::Point),
                    values: Values {
                        volume: gain as f32,
                        pitch: 1.0,
                        looping: false,
                    },
                    variation: Variation::NONE,
                    silent: false,
                    start_position: 0.0,
                },
            );
        }
    }

    fn command(&mut self, id: &str, action: SourceAction) {
        match action {
            SourceAction::Play => self.play_source(id, None, Variation::NONE, None),
            SourceAction::OneShot(gain) => self.play_source(id, Some(gain), Variation::NONE, None),
            SourceAction::PlayVariation(variation) => self.play_source(id, None, variation, None),
            SourceAction::OneShotVariation(gain, variation) => {
                self.play_source(id, Some(gain), variation, None)
            }
            SourceAction::Fade(fade) => self.fade_source(id, fade),
            // Scripts' requests; rot-behavior lowers them to `Fade`.
            SourceAction::FadeIn { .. }
            | SourceAction::FadeOut { .. }
            | SourceAction::FadeTo { .. }
            | SourceAction::PlayAt { .. } => {}
            // The runtime keeps it; the shift arrives with each frame's
            // `AudioMotion`.
            SourceAction::SetDoppler(_) | SourceAction::SetOcclusion(_) => {}
            SourceAction::Stop => {
                self.pending_plays.remove(id);
                if let Some(device) = &mut self.device {
                    device.stop_source(id);
                }
            }
            SourceAction::Pause => {
                self.pending_plays.remove(id);
                if let Some(device) = &mut self.device {
                    device.pause_source(id);
                }
            }
            SourceAction::SetVolume(_)
            | SourceAction::SetPitch(_)
            | SourceAction::SetLooping(_) => {
                let Some(emitter) = self.frame.as_ref().and_then(|frame| frame.emitters.get(id))
                else {
                    return;
                };
                let values = self
                    .values
                    .entry(id.into())
                    .or_insert_with(|| Values::from(emitter.source.as_ref()));
                match action {
                    SourceAction::SetVolume(volume) => values.volume = volume,
                    SourceAction::SetPitch(pitch) => values.pitch = pitch,
                    SourceAction::SetLooping(looping) => values.looping = looping,
                    _ => unreachable!(),
                }
                if let Some(device) = &mut self.device {
                    device.set_source(id, *values);
                }
            }
        }
    }

    /// Move a source's level from where it is. A fade that starts a stopped
    /// source plays it from silence.
    fn fade_source(&mut self, id: &str, fade: SourceFade) {
        let Some(emitter) = self.frame.as_ref().and_then(|frame| frame.emitters.get(id)) else {
            return;
        };
        self.values
            .entry(id.into())
            .or_insert_with(|| Values::from(emitter.source.as_ref()))
            .volume = fade.level;
        if let Some(start) = fade.start {
            self.play_source(id, None, start, Some(fade));
            return;
        }
        if let Some((_, Some(pending))) = self.pending_plays.get_mut(id) {
            pending.level = fade.level;
            pending.seconds = fade.seconds;
            pending.equal_power = fade.equal_power;
        }
        if let Some(device) = &mut self.device {
            device.fade_source(id, fade.level, fade.seconds, curve(fade));
        }
    }

    fn play_source(
        &mut self,
        id: &str,
        one_shot: Option<f32>,
        variation: Variation,
        fade: Option<SourceFade>,
    ) {
        let Some(emitter) = self.frame.as_ref().and_then(|frame| frame.emitters.get(id)) else {
            return;
        };
        let Some(clip) = emitter.source.clip_at(variation.clip).map(str::to_owned) else {
            return;
        };
        if self.bus_paused(&emitter.source.bus) {
            if one_shot.is_none() {
                self.pending_plays.insert(id.into(), (variation, fade));
            }
            return;
        }
        let bus = emitter.source.bus.clone();
        let mut values = self
            .values
            .get(id)
            .copied()
            .unwrap_or_else(|| Values::from(emitter.source.as_ref()));
        let managed = if let Some(gain) = one_shot {
            values.volume *= gain;
            values.looping = false;
            None
        } else {
            if let Some(device) = &mut self.device {
                if device.resume_source(id) {
                    return;
                }
                device.stop_source(id);
            }
            Some(id.to_owned())
        };
        self.play_voice(
            &clip,
            VoiceRequest {
                managed,
                bus,
                route: Route::Source(id.to_owned()),
                values,
                variation,
                silent: fade.is_some(),
                start_position: fade.map_or(0.0, |fade| f64::from(fade.position)),
            },
        );
        if let (Some(fade), Some(device)) = (fade, &mut self.device) {
            device.fade_source(id, fade.level, fade.seconds, curve(fade));
        }
    }

    fn play_voice(&mut self, id: &str, request: VoiceRequest) {
        if self.status() == OutputStatus::Unavailable {
            return;
        }
        // The one place a sound the game names becomes the one the shown
        // language plays. A voice already playing keeps its clip.
        let heard = self
            .language
            .as_ref()
            .map_or(id, |choices| {
                choices.pick(id, |id| self.sounds.contains_key(id))
            })
            .to_owned();
        let Some(clip) = self.sounds.get(&heard) else {
            self.status = Some(OutputStatus::MissingAsset);
            return;
        };
        if self.device.is_none() {
            let mut device = match Sink::open(self.offline, self.guard.clone()) {
                Ok(device) => device,
                Err(error) => {
                    self.unavailable = true;
                    log::warn!(target: "rot_audio", "Audio output unavailable: {error}");
                    return;
                }
            };
            device.set_mixer(&self.mixer, self.hard_paused, self.game_paused);
            if self.muted {
                device.set_muted(true, true);
            }
            device.set_monitor(&self.monitor);
            device.frame(self.frame.as_ref(), self.listener);
            device.set_motion(self.motion.as_ref());
            self.device = Some(device);
        }
        self.status = self
            .device
            .as_mut()
            .map(|device| device.play(&heard, clip, request));
    }

    pub fn status(&mut self) -> OutputStatus {
        if self.device.as_mut().is_some_and(Sink::failed) {
            self.device = None;
            self.unavailable = true;
        }
        if self.unavailable {
            return OutputStatus::Unavailable;
        }
        self.status.unwrap_or(OutputStatus::Idle)
    }
}
/// One editor preview. It opens output only on explicit request and releases
/// the stream as soon as the voice ends or its owner cancels it.
#[derive(Default)]
pub struct Audition {
    task: Option<audition::Task>,
}

impl Audition {
    pub fn active(&self) -> bool {
        self.task.as_ref().is_some_and(|task| task.active())
    }

    pub fn play(
        &mut self,
        clip: Arc<ResolvedSound>,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        self.play_at_gain(clip, 1.0, wake)
    }

    pub fn play_at_gain(
        &mut self,
        clip: Arc<ResolvedSound>,
        gain: f64,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        self.play_source(clip, gain, 1.0, wake)
    }

    pub fn play_source(
        &mut self,
        clip: Arc<ResolvedSound>,
        gain: f64,
        pitch: f32,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        if !(0.0..=1.0).contains(&gain) || !(0.1..=3.0).contains(&pitch) {
            return Err("Invalid preview gain or pitch.".into());
        }
        if self.task.is_some() {
            return Err("The previous preview is still closing. Try again.".into());
        }
        self.task = Some(audition::Task::start(clip, gain, pitch, wake)?);
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Some(task) = &self.task {
            task.stop();
        }
    }

    pub fn poll(&mut self) -> Option<Result<(), String>> {
        let result = self.task.as_ref()?.completed()?;
        self.task = None;
        Some(result)
    }
}

mod audition {
    use super::{
        mixer::{Device, Route, Values, VoiceRequest},
        OutputStatus, ResolvedSound,
    };
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::{self, Receiver, TryRecvError},
            Arc,
        },
        thread::{self, Thread},
        time::Duration,
    };

    pub(super) struct Task {
        live: Arc<AtomicBool>,
        worker: Thread,
        result: Receiver<Result<(), String>>,
    }

    impl Task {
        pub(super) fn start(
            clip: Arc<ResolvedSound>,
            gain: f64,
            pitch: f32,
            wake: impl FnOnce() + Send + 'static,
        ) -> Result<Self, String> {
            let live = Arc::new(AtomicBool::new(true));
            let worker_live = live.clone();
            let (done, result) = mpsc::sync_channel(1);
            let worker = thread::Builder::new()
                .name("rot-sound-preview".into())
                .spawn(move || {
                    let mut result = audition(&worker_live, &clip, gain, pitch);
                    if !worker_live.load(Ordering::Acquire) {
                        result = Ok(());
                    }
                    let _ = done.send(result);
                    wake();
                })
                .map_err(|error| error.to_string())?;
            Ok(Self {
                live,
                worker: worker.thread().clone(),
                result,
            })
        }

        pub(super) fn active(&self) -> bool {
            self.live.load(Ordering::Acquire)
        }

        pub(super) fn stop(&self) {
            self.live.store(false, Ordering::Release);
            self.worker.unpark();
        }

        pub(super) fn completed(&self) -> Option<Result<(), String>> {
            match self.result.try_recv() {
                Ok(result) if self.active() => Some(result),
                Ok(_) => Some(Ok(())),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    Some(Err("The audio preview could not finish.".into()))
                }
            }
        }
    }

    impl Drop for Task {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn audition(
        live: &Arc<AtomicBool>,
        clip: &ResolvedSound,
        gain: f64,
        pitch: f32,
    ) -> Result<(), String> {
        if !live.load(Ordering::Acquire) {
            return Ok(());
        }
        let guard = live.clone();
        let mut device = Device::open(Some(Arc::new(move || guard.load(Ordering::Acquire))))?;
        if !live.load(Ordering::Acquire) {
            return Ok(());
        }
        if device.play(
            "preview",
            clip,
            VoiceRequest {
                managed: None,
                bus: rot_scene::audio_mixer::MASTER_BUS.into(),
                route: Route::Flat(None),
                values: Values {
                    volume: gain as f32,
                    pitch,
                    looping: false,
                },
                variation: rot_scene::component_audio::Variation::NONE,
                silent: false,
                start_position: 0.0,
            },
        ) != OutputStatus::Ready
        {
            return Err("The audio output could not start the preview.".into());
        }
        while live.load(Ordering::Acquire) {
            if device.failed() {
                return Err("The audio output disconnected during preview.".into());
            }
            if !device.has_active_voice() {
                return Ok(());
            }
            thread::park_timeout(Duration::from_millis(10));
        }
        Ok(())
    }
}

fn curve(fade: SourceFade) -> Curve {
    if fade.equal_power {
        Curve::EqualPower
    } else {
        Curve::Linear
    }
}
