//! Committed source transport. Lua reads this snapshot and stages commands.
mod beat;
pub(super) use beat::BeatState;
pub use beat::SoundBeats;
use rot_scene::audio_mixer::{AudioMixerState, UI_BUS};
use rot_scene::component_audio::{
    fade_level, AudioCommand, AudioFrame, AudioSource, SourceAction, SourceFade, Variation,
};
use rot_scene::localization::assets::AssetChoices;
use std::{collections::BTreeMap, sync::Arc};

pub type SoundDurations = BTreeMap<String, f64>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transport {
    Stopped,
    Paused,
    Playing,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SourcePlayback {
    authored: Arc<AudioSource>,
    pub(super) volume: f32,
    pub(super) pitch: f32,
    pub(super) looping: bool,
    /// The Doppler in force: the authored one, or a script's.
    pub(super) doppler: f32,
    /// The Occlusion in force: the authored one, or a script's.
    pub(super) occlusion: f32,
    transport: Transport,
    seconds: f64,
    /// The clip and offsets of the current play.
    playing: Variation,
    /// The sound the shown language plays for it, or none for the original.
    /// Fixed when the play's first tick is counted: a later change of
    /// language is heard from the next play.
    heard: Option<Option<String>>,
    /// This source's own random stream for its variations, seeded from its
    /// ID, so scripts' `math.random` sequence never moves.
    random: u64,
    /// The clip of the last pick, which the next never repeats.
    last_clip: Option<u16>,
    /// A fade in progress. `volume` already holds where it ends, except
    /// for a fade out, which keeps the volume to play at next time.
    fade: Option<Fade>,
    /// A Timeline sound clip's volume, times `volume` while it plays; 1
    /// otherwise. The mixer is given `volume` back when the clip ends.
    gain: f32,
    /// A start that waits for a beat of the clock.
    next: Option<beat::Next>,
    /// A stop or fade out that waits for a beat.
    end: Option<beat::End>,
    /// What plays now started on a beat, so it goes with the clock.
    on_clock: bool,
    /// Set by a start this pass, to where in the clip it started.
    began: Option<f64>,
}

/// A fade as the runtime counts it: the mixer makes the same ramp sample by
/// sample, and both count unscaled time that stops while the source or its
/// bus is paused.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    from: f32,
    to: f32,
    seconds: f64,
    elapsed: f64,
    equal_power: bool,
    /// A fade out: stop and rewind at the end.
    out: bool,
}

impl Fade {
    fn level(&self) -> f32 {
        if self.seconds <= 0.0 {
            return self.to;
        }
        fade_level(
            self.from,
            self.to,
            (self.elapsed / self.seconds) as f32,
            self.equal_power,
        )
    }
}

impl SourcePlayback {
    fn new(id: &str, authored: &Arc<AudioSource>) -> Self {
        Self {
            volume: authored.volume,
            pitch: authored.pitch,
            looping: authored.looping,
            doppler: authored.doppler,
            occlusion: authored.occlusion,
            transport: Transport::Stopped,
            authored: Arc::clone(authored),
            seconds: 0.0,
            playing: Variation::NONE,
            heard: None,
            random: variation_seed(id),
            last_clip: None,
            fade: None,
            gain: 1.0,
            next: None,
            end: None,
            on_clock: false,
            began: None,
        }
    }

    /// The level now: the Volume, or how far a fade has brought it.
    pub(super) fn level(&self) -> f32 {
        self.fade
            .map_or(self.volume * self.gain, |fade| fade.level())
    }

    /// End a fade early. A fade out, or a Timeline clip's volume, gives the
    /// mixer back the Volume it had, so the next play is heard at it.
    fn end_fade(&mut self, id: &str, commands: &mut Vec<AudioCommand>) {
        let out = self.fade.take().is_some_and(|fade| fade.out);
        if out || self.gain != 1.0 {
            self.gain = 1.0;
            commands.push(command(id, SourceAction::SetVolume(self.volume)));
        }
    }

    fn start_fade(&mut self, to: f32, seconds: f32, equal_power: bool, out: bool) {
        let from = self.level();
        self.fade = (seconds > 0.0).then_some(Fade {
            from,
            to,
            seconds: f64::from(seconds),
            elapsed: 0.0,
            equal_power,
            out,
        });
    }

    /// Turn one staged request into what the mixer is told, updating the
    /// committed state. Rules for a fade in progress: `play` on a paused
    /// source resumes it and the fade goes on; `play` on a playing source
    /// restarts the clip at its Volume and ends the fade; `stop` stops at
    /// once and ends it; `set_volume` ends it at the new Volume; `pause`
    /// holds it where it is.
    fn stage(&mut self, id: &str, action: SourceAction, commands: &mut Vec<AudioCommand>) {
        self.drop_waiting(id, action, commands);
        match action {
            SourceAction::FadeIn {
                seconds,
                equal_power,
            } => {
                if self.authored.clip.is_none() {
                    return;
                }
                let to = self.volume;
                if self.transport == Transport::Stopped {
                    self.end_fade(id, commands);
                    let start = match self.pick(SourceAction::Play) {
                        SourceAction::PlayVariation(variation) => variation,
                        _ => Variation::NONE,
                    };
                    self.apply(SourceAction::PlayVariation(start));
                    self.fade = (seconds > 0.0).then_some(Fade {
                        from: 0.0,
                        to,
                        seconds: f64::from(seconds),
                        elapsed: 0.0,
                        equal_power,
                        out: false,
                    });
                    commands.push(fade(id, to, seconds, equal_power, Some(start)));
                } else {
                    if self.transport == Transport::Paused {
                        self.apply(SourceAction::Play);
                        commands.push(command(id, SourceAction::Play));
                    }
                    self.start_fade(to, seconds, equal_power, false);
                    self.gain = 1.0;
                    commands.push(fade(id, to, seconds, equal_power, None));
                }
            }
            SourceAction::FadeOut {
                seconds,
                equal_power,
            } => {
                if self.transport == Transport::Stopped {
                    return;
                }
                if seconds <= 0.0 {
                    self.stage(id, SourceAction::Stop, commands);
                    return;
                }
                self.start_fade(0.0, seconds, equal_power, true);
                commands.push(fade(id, 0.0, seconds, equal_power, None));
            }
            SourceAction::FadeTo { volume, seconds } => {
                if self.transport == Transport::Stopped {
                    self.stage(id, SourceAction::SetVolume(volume), commands);
                    return;
                }
                self.start_fade(volume, seconds, false, false);
                self.volume = volume;
                self.gain = 1.0;
                commands.push(fade(id, volume, seconds, false, None));
            }
            SourceAction::Stop => {
                self.apply(SourceAction::Stop);
                commands.push(command(id, SourceAction::Stop));
                self.end_fade(id, commands);
            }
            SourceAction::PlayAt { at, fade_in, gain } => {
                if self.authored.clip.is_none() {
                    return;
                }
                // A clip restarts: the mixer resumes a paused voice and
                // would not move a playing one.
                if self.is_started() {
                    self.stage(id, SourceAction::Stop, commands);
                }
                self.end_fade(id, commands);
                let start = match self.pick(SourceAction::Play) {
                    SourceAction::PlayVariation(variation) => variation,
                    _ => Variation::NONE,
                };
                self.apply(SourceAction::PlayVariation(start));
                self.seconds = f64::from(at);
                self.began = Some(self.seconds);
                self.gain = gain;
                let to = self.volume * gain;
                self.fade = (fade_in > 0.0).then_some(Fade {
                    from: 0.0,
                    to,
                    seconds: f64::from(fade_in),
                    elapsed: 0.0,
                    equal_power: false,
                    out: false,
                });
                commands.push(command(
                    id,
                    SourceAction::Fade(SourceFade {
                        level: to,
                        seconds: fade_in,
                        equal_power: false,
                        start: Some(start),
                        position: at,
                    }),
                ));
            }
            SourceAction::SetVolume(volume) => {
                self.fade = None;
                self.gain = 1.0;
                self.apply(action);
                commands.push(command(id, SourceAction::SetVolume(volume)));
            }
            SourceAction::Play if self.transport != Transport::Paused => {
                self.end_fade(id, commands);
                let action = self.pick(action);
                self.apply(action);
                commands.push(command(id, action));
            }
            _ => {
                let action = self.pick(action);
                self.apply(action);
                commands.push(command(id, action));
            }
        }
    }

    /// Count a tick of a fade. A finished fade out stops the source.
    fn advance_fade(&mut self, id: &str, dt: f64, commands: &mut Vec<AudioCommand>) {
        let Some(fade) = &mut self.fade else {
            return;
        };
        fade.elapsed += dt;
        if fade.elapsed + 1e-9 < fade.seconds {
            return;
        }
        if fade.out && self.next.is_some() {
            // The mixer holds it silent until the start that waits.
            self.apply(SourceAction::Stop);
            self.fade = None;
        } else if fade.out {
            self.stage(id, SourceAction::Stop, commands);
        } else {
            self.fade = None;
        }
    }

    /// A play or one shot with the source's variations picked, so the
    /// mixer and a replay play the same. Play on a paused source resumes and
    /// picks nothing.
    fn pick(&mut self, action: SourceAction) -> SourceAction {
        if !self.authored.has_variations() {
            return action;
        }
        let fresh = match action {
            SourceAction::Play if self.transport != Transport::Paused => true,
            SourceAction::OneShot(_) => false,
            _ => return action,
        };
        let random = &mut self.random;
        let variation = self.authored.pick(self.last_clip, || next_random(random));
        self.last_clip = Some(variation.clip);
        if fresh {
            self.playing = variation;
            SourceAction::PlayVariation(variation)
        } else if let SourceAction::OneShot(gain) = action {
            SourceAction::OneShotVariation(gain, variation)
        } else {
            action
        }
    }

    /// The clip playing now and its rate.
    fn playing_clip(&self) -> (Option<&str>, f64) {
        let pitch = (self.pitch * self.playing.pitch).clamp(0.1, 3.0);
        (self.authored.clip_at(self.playing.clip), f64::from(pitch))
    }

    /// Playing, or waiting for the beat it starts on.
    pub(super) fn is_playing(&self) -> bool {
        self.sounding() || self.next.is_some()
    }

    fn sounding(&self) -> bool {
        self.transport == Transport::Playing
    }

    /// Seconds into the clip playing now.
    #[cfg(test)]
    pub(super) fn seconds(&self) -> f64 {
        self.seconds
    }

    /// The variation playing now: its clip and pitch and volume factors.
    #[cfg(test)]
    pub(super) fn variation(&self) -> Variation {
        self.playing
    }

    /// Seconds left of a fade in progress.
    #[cfg(test)]
    pub(super) fn fade_left(&self) -> Option<f64> {
        self.fade.map(|fade| fade.seconds - fade.elapsed)
    }

    /// Playing, paused or waiting: the mixer holds a voice for it.
    pub(super) fn is_started(&self) -> bool {
        self.transport != Transport::Stopped || self.next.is_some()
    }

    fn apply(&mut self, action: SourceAction) {
        match action {
            SourceAction::Play | SourceAction::PlayVariation(_) => {
                if self.authored.clip.is_none() {
                    return;
                }
                if self.transport != Transport::Paused {
                    self.seconds = 0.0;
                    self.began = Some(0.0);
                    self.on_clock = false;
                    self.heard = None;
                    self.playing = match action {
                        SourceAction::PlayVariation(variation) => variation,
                        _ => Variation::NONE,
                    };
                }
                self.transport = Transport::Playing;
            }
            SourceAction::Stop => {
                self.seconds = 0.0;
                self.transport = Transport::Stopped;
            }
            SourceAction::Pause if self.sounding() => {
                self.transport = Transport::Paused;
            }
            SourceAction::Pause
            | SourceAction::OneShot(_)
            | SourceAction::OneShotVariation(..)
            | SourceAction::Fade(_)
            | SourceAction::FadeIn { .. }
            | SourceAction::FadeOut { .. }
            | SourceAction::FadeTo { .. }
            | SourceAction::PlayAt { .. }
            | SourceAction::OnBeat(..)
            | SourceAction::Clock(_)
            | SourceAction::AtBeat(_)
            | SourceAction::CancelBeat => {}
            SourceAction::SetDoppler(doppler) => self.doppler = doppler,
            SourceAction::SetOcclusion(occlusion) => self.occlusion = occlusion,
            SourceAction::SetVolume(volume) => self.volume = volume,
            SourceAction::SetPitch(pitch) => self.pitch = pitch,
            SourceAction::SetLooping(looping) => self.looping = looping,
        }
    }
}

pub(super) type SourceStates = BTreeMap<String, SourcePlayback>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioSourceSnapshot {
    pub playing: bool,
    pub volume: f32,
    pub pitch: f32,
    pub looping: bool,
}

impl From<&SourcePlayback> for AudioSourceSnapshot {
    fn from(state: &SourcePlayback) -> Self {
        Self {
            playing: state.is_playing(),
            volume: state.level(),
            pitch: state.pitch,
            looping: state.looping,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct SourceRuntime {
    pub(super) states: Arc<SourceStates>,
    /// What the shown language plays instead of the clips sources name.
    pub(super) language: Option<Arc<AssetChoices>>,
    /// Where sources and the listener were, for Doppler. Never saved.
    pub(super) motion: crate::audio_motion::MotionState,
    /// The scene's beat clock and who sets it.
    pub(super) beat: BeatState,
    /// The beat each sound's import settings give it.
    pub(super) beats: Arc<SoundBeats>,
}

impl SourceRuntime {
    /// A scene's sources as it starts: those that arrived on kept objects
    /// keep the state they left with, so Play On Start does not pick again
    /// and a fade in progress goes on.
    pub(super) fn arriving(
        arrived: Option<(&Arc<SourceStates>, &BeatState)>,
        beats: &Arc<SoundBeats>,
    ) -> Self {
        Self {
            states: arrived
                .map(|(states, _)| Arc::clone(states))
                .unwrap_or_default(),
            language: None,
            motion: Default::default(),
            beat: arrived.map(|(_, beat)| beat.clone()).unwrap_or_default(),
            beats: Arc::clone(beats),
        }
    }

    /// Stop each playing or paused source whose clip this scene has no
    /// sound for. Returns their component IDs.
    pub(super) fn stop_missing(
        &mut self,
        durations: &SoundDurations,
        commands: &mut Vec<AudioCommand>,
    ) -> Vec<String> {
        let missing: Vec<String> = self
            .states
            .iter()
            .filter(|(_, state)| {
                state.is_started() && state.held_clips().any(|clip| !durations.contains_key(clip))
            })
            .map(|(id, _)| id.clone())
            .collect();
        if !missing.is_empty() {
            let states = Arc::make_mut(&mut self.states);
            for id in &missing {
                if let Some(state) = states.get_mut(id) {
                    state.stage(id, SourceAction::Stop, commands);
                }
            }
        }
        missing
    }

    /// Measure how sources and the listener moved over the tick's `dt`
    /// and put the sound output's shifts in `frame`. Call after
    /// [`Self::commit`], so sources started this tick have their shift.
    pub(super) fn publish_motion(
        &mut self,
        frame: &mut rot_scene::SceneDrawFrame,
        dt: f64,
        walls: Option<crate::audio_motion::Walls<'_>>,
    ) {
        self.motion.publish(frame, &self.states, dt, walls);
    }

    pub(super) fn commit(
        &mut self,
        frame: Option<&AudioFrame>,
        durations: &SoundDurations,
        dt: f64,
        staged: &[AudioCommand],
        mixer: &AudioMixerState,
        game_paused: bool,
    ) -> Vec<AudioCommand> {
        let mut commands = Vec::new();
        if frame.is_none() && self.states.is_empty() {
            self.beat.request_all(staged);
            return commands;
        }
        let states = Arc::make_mut(&mut self.states);
        let emitters = frame.map(|frame| &frame.emitters);
        let sounds = beat::Sounds {
            durations,
            beats: &self.beats,
            language: self.language.as_deref(),
        };
        let clock = &mut self.beat;
        states.retain(|id, playback| {
            let keep = emitters.is_some_and(|emitters| emitters.contains_key(id));
            if !keep && playback.is_started() {
                commands.push(command(id, SourceAction::Stop));
            }
            keep
        });
        for (id, emitter) in emitters.into_iter().flatten() {
            let source = &emitter.source;
            let state = states.entry(id.clone()).or_insert_with(|| {
                let mut playback = SourcePlayback::new(id, source);
                if source.play_on_start && source.clip.is_some() {
                    let play = playback.pick(SourceAction::Play);
                    playback.apply(play);
                    commands.push(command(id, play));
                }
                playback
            });
            if state.sounding() && !(game_paused && mixer.settings.route(&source.bus) != UI_BUS) {
                state.advance_fade(id, dt, &mut commands);
            }
            if state.sounding() {
                if state.heard.is_none() {
                    state.heard = Some(state.playing_clip().0.and_then(|clip| {
                        let heard = sounds.heard(clip);
                        (heard != clip).then(|| heard.to_owned())
                    }));
                }
                let (clip, rate) = state.playing_clip();
                let heard = state.heard.as_ref().and_then(Option::as_deref);
                // A sound kept from the last scene may not be loaded here.
                let duration = heard
                    .and_then(|id| durations.get(id))
                    .or_else(|| clip.and_then(|id| durations.get(id)))
                    .copied();
                state.seconds += dt * rate;
                if let Some(duration) = duration.as_ref() {
                    if state.seconds >= *duration {
                        if state.looping {
                            state.seconds %= duration;
                        } else {
                            state.apply(SourceAction::Stop);
                            state.end_fade(id, &mut commands);
                        }
                    }
                }
            }
            if let Some(clock) = &clock.clock {
                state.reach_beats(id, clock, &mut commands);
            }
            if !Arc::ptr_eq(&state.authored, source) && state.authored != *source {
                let previous = Arc::clone(&state.authored);
                if previous.clip != source.clip {
                    commands.push(command(id, SourceAction::Stop));
                    *state = SourcePlayback::new(id, source);
                    if source.play_on_start && source.clip.is_some() {
                        let play = state.pick(SourceAction::Play);
                        state.apply(play);
                        commands.push(command(id, play));
                    }
                } else {
                    state.authored = Arc::clone(source);
                    for (changed, action) in [
                        (
                            previous.volume != source.volume,
                            SourceAction::SetVolume(source.volume),
                        ),
                        (
                            previous.pitch != source.pitch,
                            SourceAction::SetPitch(source.pitch),
                        ),
                        (
                            previous.looping != source.looping,
                            SourceAction::SetLooping(source.looping),
                        ),
                        (
                            previous.doppler != source.doppler,
                            SourceAction::SetDoppler(source.doppler),
                        ),
                        (
                            previous.occlusion != source.occlusion,
                            SourceAction::SetOcclusion(source.occlusion),
                        ),
                    ] {
                        if changed {
                            state.apply(action);
                            commands.push(command(id, action));
                        }
                    }
                }
            }
            clock.lead(id, state, &sounds);
        }
        for change in staged {
            let id = &change.source_id;
            if let SourceAction::Clock(request) = change.action {
                clock.request(request, states, &mut commands);
            } else if let Some(state) = states.get_mut(id) {
                match (change.action, &mut clock.clock) {
                    (SourceAction::OnBeat(on, what), Some(clock)) => {
                        state.stage_on_beat(id, (on, what), clock, &sounds, &mut commands);
                    }
                    (SourceAction::OnBeat(_, what), None) => {
                        state.stage(id, beat::now(what), &mut commands);
                    }
                    (action, _) => state.stage(id, action, &mut commands),
                }
                clock.lead(id, state, &sounds);
            }
        }
        clock.settle(states, &sounds, &mut commands);
        commands
    }
}

/// The start of a source's variation stream: FNV-1a of its component ID.
fn variation_seed(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The next number in `[0, 1)` of a SplitMix64 stream.
fn next_random(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 * (1.0 / 16_777_216.0)
}

fn fade(
    id: &str,
    level: f32,
    seconds: f32,
    equal_power: bool,
    start: Option<Variation>,
) -> AudioCommand {
    command(
        id,
        SourceAction::Fade(SourceFade {
            level,
            seconds,
            equal_power,
            start,
            position: 0.0,
        }),
    )
}

fn command(id: &str, action: SourceAction) -> AudioCommand {
    AudioCommand {
        source_id: id.to_owned(),
        action,
    }
}
