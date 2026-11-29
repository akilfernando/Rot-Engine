//! Committed source transport. Lua reads this snapshot and stages commands.
use rot_scene::component_audio::{AudioCommand, AudioFrame, AudioSource, SourceAction};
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
}

impl SourcePlayback {
    fn new(authored: &Arc<AudioSource>) -> Self {
        Self {
            volume: authored.volume,
            pitch: authored.pitch,
            looping: authored.looping,
            transport: Transport::Stopped,
            authored: Arc::clone(authored),
            seconds: 0.0,
        }
    }

    pub(super) fn is_playing(&self) -> bool {
        self.transport == Transport::Playing
    }

    fn apply(&mut self, action: SourceAction) {
        match action {
            SourceAction::Play => {
                if self.authored.clip.is_none() {
                    return;
                }
                if self.transport != Transport::Paused {
                    self.seconds = 0.0;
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
            SourceAction::Pause | SourceAction::OneShot(_) => {}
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
                let mut playback = SourcePlayback::new(source);
                if source.play_on_start && source.clip.is_some() {
                    playback.apply(SourceAction::Play);
                    commands.push(command(id, SourceAction::Play));
                }
                playback
            });
            if state.is_playing() {
                state.seconds += dt * f64::from(state.pitch);
                if let Some(duration) = state
                    .authored
                    .clip
                    .as_ref()
                    .and_then(|id| durations.get(id))
                {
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
                    *state = SourcePlayback::new(source);
                    if source.play_on_start && source.clip.is_some() {
                        state.apply(SourceAction::Play);
                        commands.push(command(id, SourceAction::Play));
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
                state.apply(change.action);
                commands.push(change.clone());
            }
        }
        commands
    }
}

fn command(id: &str, action: SourceAction) -> AudioCommand {
    AudioCommand {
        source_id: id.to_owned(),
        action,
    }
}
