//! The beat clock as ticks count it, and what sources do on its beats.
//!
//! What a script reads comes from here alone: the clock moves by the tick's
//! unscaled time while sound is not paused, so a replayed Play Check and a
//! run with no audio device see the same beats. The mixer is told each
//! request with the number of its beat and counts samples to it.
use super::{command, Fade, SourcePlayback, SourceStates, Transport};
use rot_assets::SoundBeat;
use rot_scene::{
    audio_beat::{BeatChange, BeatClock, BeatUnit, START_LEAD_SECONDS},
    component_audio::{
        AtBeat, AudioCommand, BeatOrder, BeatRequest, ClockRequest, SourceAction, Variation,
    },
    localization::assets::AssetChoices,
};
use std::collections::BTreeMap;

/// The beat of each sound whose import settings give one, by sound ID.
pub type SoundBeats = BTreeMap<String, SoundBeat>;

/// A start waiting for its beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Next {
    beat: i64,
    on: BeatUnit,
    pick: Variation,
    /// Where in the clip it starts: its First Beat.
    position: f32,
    fade: f32,
}

/// A stop, or a fade out over `fade` seconds, waiting for its beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct End {
    beat: i64,
    on: BeatUnit,
    fade: f32,
}

/// The same request without a clock to wait for.
pub(super) fn now(what: BeatRequest) -> SourceAction {
    match what {
        BeatRequest::Play => SourceAction::Play,
        BeatRequest::OneShot(gain) => SourceAction::OneShot(gain),
        BeatRequest::Stop => SourceAction::Stop,
        BeatRequest::FadeIn(seconds) => SourceAction::FadeIn {
            seconds,
            equal_power: true,
        },
        BeatRequest::FadeOut(seconds) => SourceAction::FadeOut {
            seconds,
            equal_power: true,
        },
    }
}

/// What a commit knows of the sounds.
pub(super) struct Sounds<'a> {
    pub(super) durations: &'a super::SoundDurations,
    pub(super) beats: &'a SoundBeats,
    pub(super) language: Option<&'a AssetChoices>,
}

impl Sounds<'_> {
    /// The sound the shown language plays for a clip.
    pub(super) fn heard<'a>(&'a self, clip: &'a str) -> &'a str {
        self.language.map_or(clip, |choices| {
            choices.pick(clip, |id| self.durations.contains_key(id))
        })
    }

    fn beat(&self, clip: &str) -> Option<(SoundBeat, Option<f64>)> {
        let heard = self.heard(clip);
        let beat = *self.beats.get(heard)?;
        Some((beat, self.durations.get(heard).copied()))
    }
}

impl SourcePlayback {
    /// The clips the mixer holds voices of for this source.
    pub(super) fn held_clips(&self) -> impl Iterator<Item = &str> {
        let playing = (self.transport != Transport::Stopped).then_some(self.playing.clip);
        let next = self.next.map(|next| next.pick.clip);
        playing
            .into_iter()
            .chain(next)
            .filter_map(|clip| self.authored.clip_at(clip))
    }

    /// Whether what it plays goes with the clock, or will.
    fn uses_clock(&self) -> bool {
        self.next.is_some() || self.on_clock && self.transport != Transport::Stopped
    }

    /// An action for now replaces what waits for a beat.
    pub(super) fn drop_waiting(
        &mut self,
        id: &str,
        action: SourceAction,
        commands: &mut Vec<AudioCommand>,
    ) {
        let replaces = matches!(
            action,
            SourceAction::Play
                | SourceAction::Stop
                | SourceAction::Pause
                | SourceAction::FadeIn { .. }
                | SourceAction::FadeOut { .. }
                | SourceAction::PlayAt { .. }
        );
        if !replaces || self.next.is_none() && self.end.is_none() {
            return;
        }
        self.next = None;
        self.end = None;
        commands.push(command(id, SourceAction::CancelBeat));
    }

    /// Give a request the beat it is for and tell the mixer. A later
    /// request for the same beat replaces an earlier one.
    pub(super) fn stage_on_beat(
        &mut self,
        id: &str,
        (on, what): (BeatUnit, BeatRequest),
        clock: &BeatClock,
        sounds: &Sounds<'_>,
        commands: &mut Vec<AudioCommand>,
    ) {
        let (run, beat) = (clock.run, clock.count.next(on));
        let order = |what, commands: &mut Vec<AudioCommand>| {
            let at = AtBeat {
                run,
                beat,
                on,
                what,
            };
            commands.push(command(id, SourceAction::AtBeat(at)));
        };
        let first_beat = |pick: Variation, source: &Self| {
            let clip = source.authored.clip_at(pick.clip)?;
            Some(sounds.beat(clip)?.0.first_beat as f32)
        };
        match what {
            BeatRequest::Play | BeatRequest::FadeIn(_) => {
                if self.authored.clip.is_none() {
                    return;
                }
                let fade = match what {
                    BeatRequest::FadeIn(seconds) => seconds,
                    _ => 0.0,
                };
                let pick = self.pick_fresh();
                let position = first_beat(pick, self).unwrap_or_default();
                // A stop before it still ends what sounds now.
                self.end = self.end.filter(|end| end.beat < beat);
                self.next = Some(Next {
                    beat,
                    on,
                    pick,
                    position,
                    fade,
                });
                let start = BeatOrder::Start {
                    pick,
                    position,
                    fade,
                };
                order(start, commands);
            }
            BeatRequest::OneShot(gain) => {
                if self.authored.clip.is_none() {
                    return;
                }
                let pick = match self.pick(SourceAction::OneShot(gain)) {
                    SourceAction::OneShotVariation(_, pick) => pick,
                    _ => Variation::NONE,
                };
                let position = first_beat(pick, self).unwrap_or_default();
                let one_shot = BeatOrder::OneShot {
                    gain,
                    pick,
                    position,
                };
                order(one_shot, commands);
            }
            BeatRequest::Stop | BeatRequest::FadeOut(_) => {
                if self.next.is_some_and(|next| next.beat >= beat) {
                    self.next = None;
                    self.end = None;
                    commands.push(command(id, SourceAction::CancelBeat));
                }
                if !self.is_started() {
                    return;
                }
                let fade = match what {
                    BeatRequest::FadeOut(seconds) if self.transport != Transport::Paused => seconds,
                    _ => 0.0,
                };
                self.end = Some(End { beat, on, fade });
                let end = if fade > 0.0 {
                    BeatOrder::FadeOut(fade)
                } else {
                    BeatOrder::Stop
                };
                order(end, commands);
            }
        }
    }

    /// The pick for a start, whatever plays now.
    fn pick_fresh(&mut self) -> Variation {
        let transport = std::mem::replace(&mut self.transport, Transport::Stopped);
        let playing = self.playing;
        let picked = self.pick(SourceAction::Play);
        self.transport = transport;
        self.playing = playing;
        match picked {
            SourceAction::PlayVariation(pick) => pick,
            _ => Variation::NONE,
        }
    }

    /// Do what waited for a beat the clock has reached. The mixer does the
    /// same by itself, on the sample.
    pub(super) fn reach_beats(
        &mut self,
        id: &str,
        clock: &BeatClock,
        commands: &mut Vec<AudioCommand>,
    ) {
        let reached = clock.count.index();
        let since = |beat: i64| -clock.count.seconds_to(beat as f64).min(0.0);
        for _ in 0..2 {
            let next = self.next.map_or(i64::MAX, |next| next.beat);
            if let Some(end) = self.end.filter(|end| end.beat <= reached.min(next)) {
                self.end = None;
                if end.fade > 0.0 {
                    self.start_fade(0.0, end.fade, true, true);
                    self.advance_fade(id, since(end.beat), commands);
                } else {
                    self.fade = None;
                    self.gain = 1.0;
                    self.apply(SourceAction::Stop);
                }
            } else if let Some(next) = self.next.take_if(|next| next.beat <= reached) {
                self.transport = Transport::Stopped;
                self.apply(SourceAction::PlayVariation(next.pick));
                // The clock already counts it.
                self.began = None;
                self.on_clock = true;
                self.gain = 1.0;
                let late = since(next.beat);
                self.seconds = f64::from(next.position) + late * self.playing_clip().1;
                self.fade = (next.fade > 0.0).then_some(Fade {
                    from: 0.0,
                    to: self.volume,
                    seconds: f64::from(next.fade),
                    elapsed: late,
                    equal_power: true,
                    out: false,
                });
            }
        }
    }
}

/// The scene's beat clock, and the source that sets it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BeatState {
    pub(crate) clock: Option<BeatClock>,
    /// The Audio Source whose stop stops the clock and whose pause holds it.
    pub(crate) owner: Option<String>,
    /// The source that takes over at a beat.
    heir: Option<(i64, String)>,
    /// How many clocks have run.
    runs: u64,
}

impl BeatState {
    /// Count a tick. Returns each beat it reached, from 1.
    pub(crate) fn tick(&mut self, seconds: f64) -> Vec<(i64, i64)> {
        let Some(clock) = &mut self.clock else {
            return Vec::new();
        };
        let beats = clock.tick(seconds);
        let reached = clock.count.index();
        if let Some((_, id)) = self.heir.take_if(|(beat, _)| *beat <= reached) {
            self.owner = Some(id);
        }
        beats
    }

    fn start(&mut self, origin: f64, tempo: f64, beats_in_bar: u32) {
        self.runs += 1;
        self.clock = Some(BeatClock::new(self.runs, origin, tempo, beats_in_bar));
        self.owner = None;
        self.heir = None;
    }

    /// A script's start, stop or tempo.
    pub(super) fn request(
        &mut self,
        request: ClockRequest,
        states: &mut SourceStates,
        commands: &mut Vec<AudioCommand>,
    ) {
        match request {
            ClockRequest::Start {
                tempo,
                beats_in_bar,
            } => {
                self.start(-START_LEAD_SECONDS * tempo / 60.0, tempo, beats_in_bar);
                self.renumber(states);
            }
            ClockRequest::Stop => self.stop(states, commands),
            ClockRequest::Tempo(tempo) => {
                // A source that sets the beat, or is about to, brings its
                // own tempo.
                if self.owner.is_some() || self.heir.is_some() {
                    return;
                }
                if let Some(clock) = &mut self.clock {
                    clock.count.change = Some(BeatChange {
                        beat: clock.count.next(BeatUnit::Beat),
                        tempo,
                        beats_in_bar: None,
                    });
                }
            }
        }
    }

    /// The same for a scene with no Audio Source.
    pub(super) fn request_all(&mut self, staged: &[AudioCommand]) {
        for change in staged {
            if let SourceAction::Clock(request) = change.action {
                self.request(request, &mut SourceStates::new(), &mut Vec::new());
            }
        }
    }

    /// A new count gives what waits the next beat or bar in it.
    fn renumber(&self, states: &mut SourceStates) {
        let Some(clock) = &self.clock else {
            return;
        };
        for state in states.values_mut() {
            if let Some(next) = &mut state.next {
                next.beat = clock.count.next(next.on);
            }
            if let Some(end) = &mut state.end {
                end.beat = clock.count.next(end.on);
            }
        }
    }

    /// The end of the clock: starts that wait are dropped, stops and fades
    /// that wait happen now.
    fn stop(&mut self, states: &mut SourceStates, commands: &mut Vec<AudioCommand>) {
        self.clock = None;
        self.owner = None;
        self.heir = None;
        for (id, state) in states {
            let end = state.end;
            if state.next.take().is_some() || state.end.take().is_some() {
                state.end = None;
                commands.push(command(id, SourceAction::CancelBeat));
            }
            if let Some(end) = end.filter(|_| state.transport != Transport::Stopped) {
                let end = if end.fade > 0.0 {
                    now(BeatRequest::FadeOut(end.fade))
                } else {
                    SourceAction::Stop
                };
                state.stage(id, end, commands);
            }
        }
    }

    /// Start the clock with a source that sets the beat and began this pass.
    pub(super) fn lead(&mut self, id: &str, state: &mut SourcePlayback, sounds: &Sounds<'_>) {
        let Some(at) = state.began.take() else {
            return;
        };
        if !state.authored.sets_beat {
            return;
        }
        if let Some((tempo, beat)) = state.tempo(state.playing, sounds) {
            let (_, rate) = state.playing_clip();
            let origin = (at - beat.first_beat) / rate * tempo / 60.0;
            self.start(origin, tempo, beat.beats_in_bar);
            self.owner = Some(id.to_owned());
            state.on_clock = true;
        }
    }

    /// After a pass: hand over to a source that starts on a beat, follow
    /// the pitch and pauses of the source that sets the beat, and stop with
    /// it.
    pub(super) fn settle(
        &mut self,
        states: &mut SourceStates,
        sounds: &Sounds<'_>,
        commands: &mut Vec<AudioCommand>,
    ) {
        // A clock that started this pass renumbers what waits.
        if self
            .clock
            .is_some_and(|clock| clock.count.position == clock.origin)
        {
            self.renumber(states);
        }
        self.follow_heir(states, sounds);
        let Some(clock) = &mut self.clock else {
            return;
        };
        let owner = self.owner.as_ref().map(|id| (id, states.get(id)));
        clock.held = false;
        match owner {
            None => {}
            Some((_, Some(state))) if state.is_started() => {
                clock.held = state.transport == Transport::Paused;
                if let (true, Some((tempo, _))) =
                    (state.sounding(), state.tempo(state.playing, sounds))
                {
                    clock.count.tempo = tempo;
                }
            }
            Some(_) => self.stop(states, commands),
        }
    }

    /// The source that sets the beat and starts soonest takes over at its
    /// beat, with its own tempo and a new bar.
    fn follow_heir(&mut self, states: &SourceStates, sounds: &Sounds<'_>) {
        let Some(clock) = &mut self.clock else {
            return;
        };
        let heir = states
            .iter()
            .filter(|(_, state)| state.authored.sets_beat)
            .filter_map(|(id, state)| {
                let next = state.next?;
                let (tempo, beat) = state.tempo(next.pick, sounds)?;
                Some((next.beat, id, tempo, beat.beats_in_bar))
            })
            .min_by_key(|(beat, ..)| *beat);
        if let Some((beat, id, tempo, beats_in_bar)) = heir {
            self.heir = Some((beat, id.clone()));
            // A script's tempo before then comes first.
            let earlier = |change: BeatChange| change.beats_in_bar.is_none() && change.beat < beat;
            if clock.count.change.is_some_and(earlier) {
                return;
            }
            clock.count.change = Some(BeatChange {
                beat,
                tempo,
                beats_in_bar: Some(beats_in_bar),
            });
        } else if self.heir.take().is_some() {
            clock.count.change = None;
        }
    }

    /// The clock for the next scene, if a source kept into it uses it.
    pub(crate) fn kept(&self, states: &SourceStates) -> Self {
        let owner = self.owner.clone().filter(|id| states.contains_key(id));
        if owner.is_none() && !states.values().any(SourcePlayback::uses_clock) {
            return Self {
                runs: self.runs,
                ..Self::default()
            };
        }
        let mut kept = Self {
            owner,
            ..self.clone()
        };
        if kept
            .heir
            .take_if(|(_, id)| !states.contains_key(id))
            .is_some()
        {
            if let Some(clock) = &mut kept.clock {
                clock.count.change = None;
            }
        }
        if let Some(clock) = kept.clock.as_mut().filter(|_| kept.owner.is_none()) {
            clock.held = false;
        }
        kept
    }
}

impl SourcePlayback {
    /// The clock's tempo for a pick of this source, with its pitch.
    fn tempo(&self, pick: Variation, sounds: &Sounds<'_>) -> Option<(f64, SoundBeat)> {
        let clip = self.authored.clip_at(pick.clip)?;
        let (beat, duration) = sounds.beat(clip)?;
        let rate = f64::from((self.pitch * pick.pitch).clamp(0.1, 3.0));
        Some((beat.clock_tempo(duration, self.looping) * rate, beat))
    }
}
