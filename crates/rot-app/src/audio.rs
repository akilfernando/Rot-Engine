//! Cross-platform device output for committed cues and Audio Source commands.
use rot_assets::ResolvedSound;
use rot_behavior::Runtime;
use rot_scene::{
    audio_beat::{BeatClock, BeatUnit},
    audio_mixer::{AudioMixerState, SFX_BUS, UI_BUS},
    component_audio::{
        AtBeat, AudioCommand, AudioFrame, AudioMotion, AudioPose, BeatOrder, SourceAction,
        SourceFade, Variation,
    },
    localization::assets::AssetChoices,
    SceneDrawFrame,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Instant,
};

mod beat;
mod bus_effects;
mod click;
mod device;
mod duck;
mod gain;
mod meter;
mod mixer;
mod offline;
use beat::{Ending, Gate};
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

/// The tempo and first beat of each sound that has them, for the scene's
/// beat clock.
pub fn sound_beats(sounds: &Sounds) -> rot_behavior::SoundBeats {
    sounds
        .iter()
        .filter_map(|(id, clip)| Some((id.clone(), clip.beat()?)))
        .collect()
}

/// A play held while its bus is paused.
#[derive(Clone, Copy, Debug)]
struct Pending {
    variation: Variation,
    /// The fade in it starts with.
    fade: Option<SourceFade>,
    at: Option<BeatStart>,
}

/// A play on a beat.
#[derive(Clone, Copy, Debug)]
struct BeatStart {
    /// The run of the clock, the beat's number and its unit.
    beat: (u64, i64, BeatUnit),
    /// Seconds into the clip.
    position: f32,
    fade: f32,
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
        let buses = &self.mixer.settings.buses;
        buses.iter().find(|bus| bus.id == bus_id)?;
        let base = self.mixer.effects(bus_id).reverb;
        let target = self
            .listener_position
            .zip(self.frame.as_ref())
            .filter(|_| bus_id != rot_scene::audio_mixer::MASTER_BUS)
            .map_or(base, |(position, frame)| {
                rot_scene::audio_zone::zone_reverb(
                    base,
                    bus_id,
                    &frame.zones,
                    glam::DVec3::from_array(position.map(f64::from)),
                )
            });
        Some(ReverbTarget { base, target })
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
    /// Renders into memory at this rate instead of the audio output.
    offline: Option<u32>,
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
    /// Plays held while their bus is paused.
    pending_plays: BTreeMap<String, Pending>,
    /// The scene's beat clock at the last tick, and whether the source that
    /// sets it started then.
    clock: Option<(BeatClock, bool)>,
    /// The commit the clock was last read at.
    clock_commit: Option<u64>,
    /// Held while a commit is written, so the mixer reads all of it at one
    /// place in the sound.
    gate: Option<Gate>,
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

    /// Hold these sounds from now on. A voice that plays another goes on.
    pub fn set_sounds(&mut self, sounds: Sounds) {
        self.sounds = sounds;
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
        self.clock_commit = None;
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
            offline: Some(OFFLINE_SAMPLE_RATE),
            ..Self::default()
        }
    }

    /// The same at another sample rate.
    #[cfg(test)]
    fn offline_at(sounds: Sounds, sample_rate: u32) -> Self {
        Self {
            offline: Some(sample_rate),
            ..Self::offline(sounds)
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

    /// Play a committed tick: its frame, mixer, beat clock and sounds. The
    /// mixer reads them together. `paused` is the host's own pause, when it
    /// sets that with each tick.
    pub fn commit(&mut self, runtime: &Runtime, at: Instant, paused: Option<bool>) {
        self.gated(|output| {
            output.frame(runtime.draw_frame(), at);
            let batch = runtime.audio_batch();
            let revision = runtime.commit_revision();
            if output.clock_commit.is_none_or(|last| last < revision) {
                output.clock_commit = Some(revision);
                let commands = batch.map_or(&[][..], |batch| &batch.commands);
                output.set_clock(runtime.beat_clock(), runtime.beat_source(), commands);
            }
            output.set_mixer(
                runtime.audio_mixer(),
                runtime.ui_session().paused || runtime.time_scale() == 0.0,
            );
            if let Some(paused) = paused {
                output.pause(paused);
            }
            if let Some(batch) = batch {
                output.consume_frame(
                    batch.commit_revision,
                    &batch.commands,
                    batch
                        .cues
                        .iter()
                        .map(|cue| (cue.asset_id.as_str(), cue.gain, cue.pan, cue.position)),
                );
            }
        });
    }

    /// Have the mixer read what `change` sends at one time.
    fn gated(&mut self, change: impl FnOnce(&mut Self)) {
        let outer = self.gate.is_none();
        if let (true, Some(device)) = (outer, &self.device) {
            self.gate = Some(device.line().commit());
        }
        change(self);
        if outer {
            self.gate = None;
        }
    }

    fn set_clock(
        &mut self,
        clock: Option<&BeatClock>,
        source: Option<&str>,
        commands: &[AudioCommand],
    ) {
        let leads = commands.iter().any(|command| {
            Some(command.source_id.as_str()) == source
                && match command.action {
                    SourceAction::Play | SourceAction::PlayVariation(_) => true,
                    SourceAction::Fade(fade) => fade.start.is_some(),
                    _ => false,
                }
        });
        self.clock = clock.map(|clock| (*clock, leads));
        if let Some(device) = &mut self.device {
            device.set_clock(clock, leads);
        }
    }

    /// Host pause also covers the debugger and single-step.
    pub fn pause(&mut self, paused: bool) {
        if self.hard_paused != paused {
            self.hard_paused = paused;
            self.gated(|output| output.sync_mixer(true));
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
            self.gated(|output| output.sync_mixer(pause_changed));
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
            for (id, play) in std::mem::take(&mut self.pending_plays) {
                self.start_source(&id, None, play);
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
        self.gated(|output| output.play_frame(revision, commands, cues));
    }

    fn play_frame<'a>(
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
                    at: None,
                    follows: false,
                },
            );
        }
    }

    fn command(&mut self, id: &str, action: SourceAction) {
        match action {
            SourceAction::AtBeat(at) => self.at_beat(id, at),
            SourceAction::CancelBeat => {
                self.pending_plays.remove(id);
                if let Some(device) = &mut self.device {
                    device.cancel_beat(id);
                }
            }
            // Scripts' requests; rot-behavior gives each its beat.
            SourceAction::OnBeat(..) | SourceAction::Clock(_) => {}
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

    /// Do something on a beat. A sound asked for while its bus is paused
    /// waits as one asked for now does.
    fn at_beat(&mut self, id: &str, at: AtBeat) {
        let beat = (at.run, at.beat, at.on);
        let ending = match at.what {
            BeatOrder::Start {
                pick,
                position,
                fade,
            } => {
                let play = Pending {
                    variation: pick,
                    fade: None,
                    at: Some(BeatStart {
                        beat,
                        position,
                        fade,
                    }),
                };
                return self.start_source(id, None, play);
            }
            BeatOrder::OneShot {
                gain,
                pick,
                position,
            } => {
                let play = Pending {
                    variation: pick,
                    fade: None,
                    at: Some(BeatStart {
                        beat,
                        position,
                        fade: 0.0,
                    }),
                };
                return self.start_source(id, Some(gain), play);
            }
            BeatOrder::Stop => Ending::Stop,
            BeatOrder::FadeOut(seconds) => Ending::FadeOut(seconds),
        };
        if let Some(device) = &mut self.device {
            device.end_source(id, beat, ending);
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
        if let Some(pending) = self
            .pending_plays
            .get_mut(id)
            .and_then(|play| play.fade.as_mut())
        {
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
        let play = Pending {
            variation,
            fade,
            at: None,
        };
        self.start_source(id, one_shot, play);
    }

    fn start_source(&mut self, id: &str, one_shot: Option<f32>, play: Pending) {
        let Pending {
            variation,
            fade,
            at,
        } = play;
        let Some(emitter) = self.frame.as_ref().and_then(|frame| frame.emitters.get(id)) else {
            return;
        };
        let Some(clip) = emitter.source.clip_at(variation.clip).map(str::to_owned) else {
            return;
        };
        if self.bus_paused(&emitter.source.bus) {
            if one_shot.is_none() {
                self.pending_plays.insert(id.into(), play);
            }
            return;
        }
        let bus = emitter.source.bus.clone();
        let sets_beat = emitter.source.sets_beat;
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
            if let (Some(device), None) = (&mut self.device, at) {
                if device.resume_source(id) {
                    return;
                }
                device.stop_source(id);
            }
            Some(id.to_owned())
        };
        let follows = managed.is_some()
            && (sets_beat
                || at.is_some()
                || self
                    .sounds
                    .get(self.heard(&clip))
                    .is_some_and(|sound| sound.beat().is_some()));
        let fades = fade.is_some() || at.is_some_and(|at| at.fade > 0.0);
        let position = at.map(|at| at.position).or(fade.map(|fade| fade.position));
        self.play_voice(
            &clip,
            VoiceRequest {
                managed,
                bus,
                route: Route::Source(id.to_owned()),
                values,
                variation,
                silent: fades,
                start_position: position.map_or(0.0, f64::from),
                at: at.map(|at| at.beat),
                follows,
            },
        );
        if let (Some(fade), Some(device)) = (fade, &mut self.device) {
            device.fade_source(id, fade.level, fade.seconds, curve(fade));
        }
        if let (Some(at), Some(device)) = (at.filter(|_| fades), &mut self.device) {
            device.fade_waiting(id, at.fade);
        }
    }

    /// The one place a sound the game names becomes the one the shown
    /// language plays. A voice already playing keeps its clip.
    fn heard<'a>(&'a self, id: &'a str) -> &'a str {
        self.language.as_ref().map_or(id, |choices| {
            choices.pick(id, |id| self.sounds.contains_key(id))
        })
    }

    fn play_voice(&mut self, id: &str, request: VoiceRequest) {
        if self.status() == OutputStatus::Unavailable {
            return;
        }
        let heard = self.heard(id).to_owned();
        let Some(clip) = self.sounds.get(&heard) else {
            self.status = Some(OutputStatus::MissingAsset);
            return;
        };
        if self.device.is_none() {
            let mut device = match Sink::open(self.offline, self.guard.clone(), &self.mixer) {
                Ok(device) => device,
                Err(error) => {
                    self.unavailable = true;
                    log::warn!(target: "rot_audio", "Audio output unavailable: {error}");
                    return;
                }
            };
            self.gate = Some(device.line().commit());
            if let Some((clock, leads)) = &self.clock {
                device.set_clock(Some(clock), *leads);
            }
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

    /// With `click`, a click sounds on each beat of a clip that has them.
    pub fn play_with_click(
        &mut self,
        clip: Arc<ResolvedSound>,
        click: bool,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        self.start(clip, (1.0, 1.0), click, wake)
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
        self.start(clip, (gain, pitch), false, wake)
    }

    fn start(
        &mut self,
        clip: Arc<ResolvedSound>,
        levels: (f64, f32),
        click: bool,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        if self.task.is_some() {
            return Err("The previous preview is still closing. Try again.".into());
        }
        self.task = Some(audition::Task::start(clip, levels, click, wake)?);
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
        click::ClickTrack,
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
            levels: (f64, f32),
            click: bool,
            wake: impl FnOnce() + Send + 'static,
        ) -> Result<Self, String> {
            let live = Arc::new(AtomicBool::new(true));
            let worker_live = live.clone();
            let (done, result) = mpsc::sync_channel(1);
            let worker = thread::Builder::new()
                .name("rot-sound-preview".into())
                .spawn(move || {
                    let mut result = audition(&worker_live, &clip, levels, click);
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
        (gain, pitch): (f64, f32),
        click: bool,
    ) -> Result<(), String> {
        if !live.load(Ordering::Acquire) {
            return Ok(());
        }
        let guard = live.clone();
        let guard = Arc::new(move || guard.load(Ordering::Acquire));
        let mut device = Device::open(Some(guard), &Default::default())?;
        if !live.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut clicks = click
            .then(|| ClickTrack::start(clip, &mut device))
            .flatten();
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
                at: None,
                follows: true,
            },
        ) != OutputStatus::Ready
        {
            return Err("The audio output could not start the preview.".into());
        }
        while live.load(Ordering::Acquire) {
            if device.failed() {
                return Err("The audio output disconnected during preview.".into());
            }
            if let Some(clicks) = &mut clicks {
                clicks.feed(&mut device);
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
