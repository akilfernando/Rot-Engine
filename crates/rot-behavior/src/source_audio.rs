//! Committed source transport. Lua reads this snapshot and stages commands.
use rot_scene::component_audio::{AudioCommand, AudioFrame, AudioSource, SourceAction, Variation};
use std::{collections::BTreeMap, sync::Arc};

pub type SoundDurations = BTreeMap<String, f64>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transport {
    Stopped,
    Paused,
    Playing,
}

#[derive(Clone, Debug)]
pub(super) struct SourcePlayback {
    authored: Arc<AudioSource>,
    pub(super) volume: f32,
    pub(super) pitch: f32,
    pub(super) looping: bool,
    transport: Transport,
    seconds: f64,
    /// The clip and offsets of the current play.
    playing: Variation,
    /// This source's own random stream for its variations, seeded from its
    /// ID, so scripts' `math.random` sequence never moves.
    random: u64,
    /// The clip of the last pick, which the next never repeats.
    last_clip: Option<u16>,
}

impl SourcePlayback {
    fn new(id: &str, authored: &Arc<AudioSource>) -> Self {
        Self {
            volume: authored.volume,
            pitch: authored.pitch,
            looping: authored.looping,
            transport: Transport::Stopped,
            authored: Arc::clone(authored),
            seconds: 0.0,
            playing: Variation::NONE,
            random: variation_seed(id),
            last_clip: None,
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

    pub(super) fn is_playing(&self) -> bool {
        self.transport == Transport::Playing
    }

    fn apply(&mut self, action: SourceAction) {
        match action {
            SourceAction::Play | SourceAction::PlayVariation(_) => {
                if self.authored.clip.is_none() {
                    return;
                }
                if self.transport != Transport::Paused {
                    self.seconds = 0.0;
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
            SourceAction::Pause if self.is_playing() => {
                self.transport = Transport::Paused;
            }
            SourceAction::Pause | SourceAction::OneShot(_) | SourceAction::OneShotVariation(..) => {
            }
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
            volume: state.volume,
            pitch: state.pitch,
            looping: state.looping,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct SourceRuntime {
    pub(super) states: Arc<SourceStates>,
}

impl SourceRuntime {
    pub(super) fn commit(
        &mut self,
        frame: Option<&AudioFrame>,
        durations: &SoundDurations,
        dt: f64,
        staged: &[AudioCommand],
    ) -> Vec<AudioCommand> {
        let mut commands = Vec::new();
        if frame.is_none() && self.states.is_empty() {
            return commands;
        }
        let states = Arc::make_mut(&mut self.states);
        let emitters = frame.map(|frame| &frame.emitters);
        states.retain(|id, playback| {
            let keep = emitters.is_some_and(|emitters| emitters.contains_key(id));
            if !keep && playback.transport != Transport::Stopped {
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
            if state.is_playing() {
                let (clip, rate) = state.playing_clip();
                let duration = clip.and_then(|id| durations.get(id)).copied();
                state.seconds += dt * rate;
                if let Some(duration) = duration.as_ref() {
                    if state.seconds >= *duration {
                        if state.looping {
                            state.seconds %= duration;
                        } else {
                            state.apply(SourceAction::Stop);
                        }
                    }
                }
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
                    ] {
                        if changed {
                            state.apply(action);
                            commands.push(command(id, action));
                        }
                    }
                }
            }
        }
        for change in staged {
            if let Some(state) = states.get_mut(&change.source_id) {
                let action = state.pick(change.action);
                state.apply(action);
                commands.push(command(&change.source_id, action));
            }
        }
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

fn command(id: &str, action: SourceAction) -> AudioCommand {
    AudioCommand {
        source_id: id.to_owned(),
        action,
    }
}
