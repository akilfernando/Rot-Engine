//! Plays Timeline components: each tick, before animators and scripts, every
//! playing timeline advances and poses the objects its tracks key.
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use std::borrow::Cow;
use std::collections::BTreeMap;

use rot_scene::animation_clip::{apply_mask, ChannelMask};
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_audio::{AudioCommand, SourceAction};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::timeline::{Timeline, TimelineAnimation, TimelineAudio, TimelineEventValue};
use rot_scene::Transform;

use super::animator::{AnimatorWrite, ResolvedAnimatorMode, ResolvedComponentAnimation};
use super::lua_component::CallbackWrites;
use super::particles::{Action as ParticleAction, Command as ParticleCommand};
use super::runtime_camera::{raise_camera, CameraSwitch};
use super::same_transform;
use super::timeline_property::{self, Present, PropertySlot, PropertyWrites};

/// What playing timelines ask of the scene in a tick, beyond poses. Staged
/// like a script's writes and committed only with the tick.
#[derive(Debug, Default)]
pub(crate) struct TimelineWrites {
    /// Objects to switch, by index, where that differs from the scene.
    pub(crate) object_enabled: BTreeMap<usize, bool>,
    /// One-shots reached and sound clips started, faded, paused or
    /// stopped, in time order.
    pub(crate) audio: Vec<AudioCommand>,
    /// The last camera cut reached: Camera component ID and blend seconds.
    pub(crate) camera: Option<(String, f64)>,
    /// Animator states started, one per Animator: the last reached wins.
    pub(crate) animator: Vec<AnimatorWrite>,
    /// Values of property tracks that differ from what shows.
    pub(crate) properties: PropertyWrites,
    /// The clip each Animator shows in place of its own pose, one per
    /// Animator: the last Timeline to name it wins.
    pub(crate) clips: Vec<ClipShown>,
}

/// A Timeline clip an Animator shows this tick.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClipShown {
    /// Index of the Animator among the active ones.
    pub(crate) animator: usize,
    /// The clip's asset ID, a key of the Animator's Timeline clips.
    pub(crate) clip: String,
    /// Clip seconds shown.
    pub(crate) seconds: f64,
    /// Clip seconds shown the tick before, when playback moved on through
    /// the same clip since: the root's travel is between the two. `None`
    /// on the clip's first tick, after a jump or while paused.
    pub(crate) from: Option<f64>,
}

impl TimelineWrites {
    fn show(&mut self, shown: ClipShown) {
        self.clips
            .retain(|earlier| earlier.animator != shown.animator);
        self.clips.push(shown);
    }
}

/// The clips `timeline` shows at pose time `time`, with the time shown
/// before when playback moved on continuously from it.
fn clips_shown(
    timeline: &Timeline,
    animators: &[ResolvedComponentAnimation],
    time: f64,
    before: Option<f64>,
    writes: &mut TimelineWrites,
) {
    let mut named: Vec<&str> = timeline
        .clips
        .iter()
        .map(|clip| clip.animator.as_str())
        .collect();
    named.sort_unstable();
    named.dedup();
    for animator in named {
        let Some(entry) = rot_scene::timeline::clip_at(&timeline.clips, animator, time) else {
            continue;
        };
        let Some(index) = animators.iter().position(|resolved| {
            resolved.component_id == animator && resolved.timeline_clips.contains_key(&entry.clip)
        }) else {
            continue;
        };
        let from = before
            .filter(|&before| before <= time)
            .filter(|&before| {
                rot_scene::timeline::clip_at(&timeline.clips, animator, before)
                    .is_some_and(|earlier| std::ptr::eq(earlier, entry))
            })
            .map(|before| entry.clip_time(before));
        writes.show(ClipShown {
            animator: index,
            clip: entry.clip.clone(),
            seconds: entry.clip_time(time),
            from,
        });
    }
}

impl TimelineWrites {
    /// Move the switches, the animator plays and the camera cut into
    /// `writes`, before scripts add theirs. A cut to a camera that is off, or
    /// whose object or a parent is off, is skipped. Returns whether anything
    /// was staged.
    pub(crate) fn stage(
        &mut self,
        writes: &mut CallbackWrites,
        scene: &ComponentScene,
        parents: &[Option<usize>],
    ) -> bool {
        let toggled = !self.object_enabled.is_empty() || !self.animator.is_empty();
        let toggled = self.properties.stage(writes) | toggled;
        // Ahead of any script's write in this tick, so the script's wins.
        writes.animator_writes.splice(0..0, self.animator.drain(..));
        writes.object_enabled.append(&mut self.object_enabled);
        let Some((target, seconds)) = self.camera.take() else {
            return toggled;
        };
        let on = |index: usize| {
            writes
                .object_enabled
                .get(&index)
                .copied()
                .unwrap_or(scene.objects[index].enabled)
        };
        let cameras = || {
            scene
                .objects
                .iter()
                .enumerate()
                .flat_map(|(owner, object)| {
                    object
                        .components
                        .iter()
                        .filter_map(move |component| match &component.kind {
                            Component::Camera {
                                priority, output, ..
                            } => Some((owner, component, *priority, output)),
                            _ => None,
                        })
                })
        };
        let Some((owner, ..)) = cameras().find(|(_, component, _, output)| {
            component.id == target && component.enabled && CameraOutput::is_primary(output.as_ref())
        }) else {
            return toggled;
        };
        let mut chain = Some(owner);
        while let Some(index) = chain {
            if !on(index) {
                return toggled;
            }
            chain = parents[index];
        }
        raise_camera(
            &target,
            cameras()
                .filter(|(_, _, _, output)| CameraOutput::is_primary(output.as_ref()))
                .map(|(_, component, priority, _)| (component.id.as_str(), priority)),
            &mut writes.cameras.priorities,
        );
        writes.cameras.switch = Some(CameraSwitch { target, seconds });
        true
    }

    /// The writes of a tick with no script callback, if there are any.
    pub(crate) fn staged(
        &mut self,
        scene: &ComponentScene,
        parents: &[Option<usize>],
    ) -> Option<CallbackWrites> {
        if self.object_enabled.is_empty()
            && self.camera.is_none()
            && self.animator.is_empty()
            && self.properties.is_empty()
        {
            return None;
        }
        let mut writes = CallbackWrites::default();
        self.stage(&mut writes, scene, parents).then_some(writes)
    }

    /// The one-shots to commit: the timelines' first, then the scripts'.
    pub(crate) fn audio<'a>(&self, scripts: &'a [AudioCommand]) -> Cow<'a, [AudioCommand]> {
        if self.audio.is_empty() {
            Cow::Borrowed(scripts)
        } else {
            Cow::Owned(self.audio.iter().chain(scripts).cloned().collect())
        }
    }

    /// Start an Animator state, replacing one reached earlier this tick for
    /// the same Animator.
    fn play(&mut self, play: AnimatorWrite) {
        let AnimatorWrite::Play { animator_index, .. } = play else {
            return;
        };
        self.animator.retain(|earlier| {
            !matches!(earlier, AnimatorWrite::Play { animator_index: other, .. } if *other == animator_index)
        });
        self.animator.push(play);
    }
}

/// The write that starts an entry's state, if its Animator is active and
/// has that state.
fn animator_play(
    animators: &[ResolvedComponentAnimation],
    entry: &TimelineAnimation,
) -> Option<AnimatorWrite> {
    let animator_index = animators
        .iter()
        .position(|animator| animator.component_id == entry.animator)?;
    let ResolvedAnimatorMode::StateMachine(machine) = &animators[animator_index].mode else {
        return None;
    };
    Some(AnimatorWrite::Play {
        animator_index,
        state_index: *machine.state_indices.get(&entry.state)?,
        crossfade: f64::from(entry.crossfade),
    })
}

/// Indices of the moments in `times` that playback reached, in time order:
/// those after `shown` up to `now`. After a wrap: those up to the end, then
/// those from the start. With nothing shown yet, only one exactly at `now`.
fn reached<T>(
    items: &[T],
    time: impl Fn(&T) -> f32,
    (shown, wrapped, now): (Option<f64>, bool, f64),
) -> Vec<usize> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut reached: Vec<(u8, f64, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let at = f64::from(time(item));
            let rank = match shown {
                None => (at == now).then_some(0),
                Some(shown) if wrapped => {
                    if at > shown {
                        Some(0)
                    } else {
                        (at <= now).then_some(1)
                    }
                }
                Some(shown) => (at > shown && at <= now).then_some(0),
            };
            rank.map(|rank| (rank, at, index))
        })
        .collect();
    reached.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    reached.into_iter().map(|(_, _, index)| index).collect()
}

/// The sound clips heard at the time last shown: started and not yet
/// stopped.
fn sounding(timeline: &Timeline, shown: Option<f64>) -> impl Iterator<Item = &TimelineAudio> {
    timeline.audio.iter().filter(move |cue| {
        shown.is_some_and(|shown| cue.clip().is_some_and(|clip| clip.sounds_at(shown)))
    })
}

/// What a sound clip asks of its source as playback moves from `shown` to
/// `now`: start where the Timeline is inside it, with what is left of its
/// fade in; fade out from its fade-out time; stop at its end. A jump or a
/// loop's wrap into a clip restarts it at the matching offset. Fade lengths
/// are Timeline seconds played at `speed`.
fn sound_clip(
    cue: &TimelineAudio,
    (shown, wrapped, now): (Option<f64>, bool, f64),
    speed: f64,
    audio: &mut Vec<AudioCommand>,
) {
    let Some(clip) = cue.clip() else {
        return;
    };
    let was = shown.is_some_and(|shown| clip.sounds_at(shown));
    let is = clip.sounds_at(now);
    let continuing = was && is && !wrapped;
    let real = |seconds: f64| {
        (if speed > 0.0 {
            seconds / speed
        } else {
            seconds
        }) as f32
    };
    let mut push = |action| {
        audio.push(AudioCommand {
            source_id: cue.source.clone(),
            action,
        })
    };
    let fade_out = || SourceAction::FadeOut {
        seconds: real(f64::from(clip.end) - now),
        equal_power: false,
    };
    let fading = clip.fade_out > 0.0 && now >= clip.fade_out_start();
    if is && !continuing {
        let elapsed = now - f64::from(clip.start);
        push(SourceAction::PlayAt {
            at: clip.position(now) as f32,
            fade_in: real((f64::from(clip.fade_in) - elapsed).max(0.0)),
            gain: cue.volume,
        });
        if fading {
            push(fade_out());
        }
    } else if continuing {
        if fading && shown.is_some_and(|shown| shown < clip.fade_out_start()) {
            push(fade_out());
        }
    } else if was {
        push(SourceAction::Stop);
    }
}

/// Apply one request to a Timeline's state. Sound clips heard follow the
/// Timeline: a pause pauses them, a play resumes them, and a stop or a jump
/// stops them; a stop or a jump also clears its effects.
fn command(
    state: &mut TimelineState,
    timeline: Option<&Timeline>,
    command: TimelineCommand,
    writes: &mut TimelineWrites,
) {
    let heard = match command {
        TimelineCommand::Play if !state.playing => Some(SourceAction::Play),
        TimelineCommand::Pause if state.playing => Some(SourceAction::Pause),
        TimelineCommand::Stop | TimelineCommand::Time(_) => Some(SourceAction::Stop),
        TimelineCommand::Play | TimelineCommand::Pause | TimelineCommand::Speed(_) => None,
    };
    if let (Some(action), Some(timeline)) = (heard, timeline) {
        writes
            .audio
            .extend(sounding(timeline, state.shown).map(|cue| AudioCommand {
                source_id: cue.source.clone(),
                action,
            }));
    }
    // Playing on from the new time starts the effects it is inside.
    if let (TimelineCommand::Stop | TimelineCommand::Time(_), Some(timeline)) = (command, timeline)
    {
        if state.effects_at.take().is_some() {
            clear_effects(timeline, &mut writes.properties.particles);
        }
    }
    match command {
        TimelineCommand::Play => (state.playing, state.stopped) = (true, false),
        TimelineCommand::Pause => state.playing = false,
        TimelineCommand::Stop => {
            state.playing = false;
            state.time = 0.0;
            state.dirty = true;
            (state.shown, state.wrapped) = (None, false);
            state.stopped = true;
        }
        TimelineCommand::Time(time) => {
            state.time = f64::from(time);
            state.dirty = true;
            (state.shown, state.wrapped) = (None, false);
            state.stopped = false;
        }
        TimelineCommand::Speed(speed) => state.speed = Some(speed),
    }
}

/// `driven` once a Timeline played inside another has left its entries.
const HELD: u16 = u16::MAX;

/// Set each Timeline played inside another from its driver's playhead,
/// drivers first. Returns those whose entry ended this tick by playing on,
/// with the time to hold: they play this tick to their entry's end, so
/// what is left there fires, and pause after it.
fn drive_nested(
    scene: &ComponentScene,
    slots: &[Slot],
    states: &mut TimelineStates,
    enabled: &impl Fn(usize) -> bool,
    writes: &mut TimelineWrites,
) -> Vec<(usize, f64)> {
    use rot_scene::timeline_cues::{Played, TimelineNested};
    let mut finishing = Vec::new();
    let mut order: Vec<usize> = (0..slots.len())
        .filter(|&index| slots[index].driver.is_some())
        .collect();
    order.sort_by_key(|&index| slots[index].depth);
    for index in order {
        let child = &slots[index];
        let Some(driver) = child.driver.map(|driver| &slots[driver]) else {
            continue;
        };
        let (Some(outer), Some(inner)) = (timeline_of(scene, driver), timeline_of(scene, child))
        else {
            continue;
        };
        let on = |slot: &Slot| {
            scene.objects[slot.owner].components[slot.component].enabled && enabled(slot.owner)
        };
        let (Some(&parent), true) = (states.get(&driver.id), on(driver) && on(child)) else {
            continue;
        };
        let Some(state) = states.get_mut(&child.id) else {
            continue;
        };
        let played = Played {
            duration: f64::from(inner.duration),
            speed: f64::from(state.speed.unwrap_or(inner.speed)),
            looping: inner.looping,
        };
        let inside_before = state.driven.is_some_and(|number| number != HELD);
        if !(parent.playing || parent.dirty) {
            // An idle driver holds what it plays where it is.
            if inside_before && state.playing {
                command(state, Some(inner), TimelineCommand::Pause, writes);
            }
            continue;
        }
        let time = parent.time.clamp(0.0, f64::from(outer.duration));
        let continuous = parent.shown.is_some();
        let jumped = parent.dirty && parent.shown.is_none();
        let entries: Vec<(usize, &TimelineNested)> = outer
            .timelines
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.timeline == child.id)
            .collect();
        let inside = entries
            .iter()
            .rev()
            .find(|(_, entry)| entry.holds(time, outer.duration, played));
        match inside {
            Some(&(number, entry)) => {
                let at = entry.child_time(time, played);
                let carried = continuous
                    && !parent.wrapped
                    && state.driven == Some(number as u16)
                    && state.shown.is_some();
                if carried {
                    state.wrapped = state.shown.is_some_and(|shown| at < shown);
                    state.time = at;
                } else {
                    command(state, Some(inner), TimelineCommand::Time(at as f32), writes);
                    state.time = at;
                    if continuous {
                        // Entered by playing on: from just before its start,
                        // so what it passed on the way in fires.
                        state.shown = Some(-1.0);
                    }
                }
                if state.playing != parent.playing {
                    let request = if parent.playing {
                        TimelineCommand::Play
                    } else {
                        TimelineCommand::Pause
                    };
                    command(state, Some(inner), request, writes);
                }
                state.dirty = true;
                state.driven = Some(number as u16);
            }
            None => {
                let edge = TimelineNested::edge(
                    &entries.iter().map(|(_, entry)| *entry).collect::<Vec<_>>(),
                    time,
                    outer.duration,
                    played,
                );
                match state.driven {
                    None => {}
                    Some(HELD) if !jumped => {}
                    Some(number) if number != HELD && continuous && !parent.wrapped => {
                        // Left by playing on: to the entry's end this tick.
                        let entry = &outer.timelines[usize::from(number)];
                        let end = entry.child_time(entry.until(outer.duration, played), played);
                        state.wrapped = state.shown.is_some_and(|shown| end < shown);
                        state.time = end;
                        state.dirty = true;
                        state.driven = Some(HELD);
                        finishing.push((index, end));
                    }
                    Some(_) => {
                        // A jump outside its entries: shown, paused, where
                        // the driver's time puts it.
                        command(
                            state,
                            Some(inner),
                            TimelineCommand::Time(edge as f32),
                            writes,
                        );
                        command(state, Some(inner), TimelineCommand::Pause, writes);
                        state.driven = Some(HELD);
                    }
                }
            }
        }
    }
    finishing
}

/// For each Timeline slot, the slot of the Timeline that plays it and how
/// many Timelines are above it. The first Timeline in the scene to name
/// another drives it; one named again, a loop, or a chain deeper than
/// [`MAX_NESTED_DEPTH`] is refused with a warning.
fn link_nested(scene: &ComponentScene, slots: &mut [Slot], warnings: &mut Vec<String>) {
    use rot_scene::timeline_cues::{plays, MAX_NESTED_DEPTH};
    let index_of: HashMap<String, usize> = slots
        .iter()
        .enumerate()
        .map(|(index, slot)| (slot.id.clone(), index))
        .collect();
    let mut refuse = |warning: String| {
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
    };
    let links: Vec<(usize, usize)> = (0..slots.len())
        .flat_map(|parent| {
            timeline_of(scene, &slots[parent])
                .into_iter()
                .flat_map(|timeline| &timeline.timelines)
                .filter_map(|entry| index_of.get(&entry.timeline))
                .map(move |&child| (parent, child))
                .collect::<Vec<_>>()
        })
        .collect();
    for (parent, child) in links {
        let (id, played) = (&slots[parent].id, &slots[child].id);
        if child == parent || plays(scene, played, id) {
            refuse(format!(
                "Timeline {id} plays Timeline {played}, which plays it back; it is not played."
            ));
        } else if slots[child].driver.is_some_and(|driver| driver != parent) {
            refuse(format!(
                "Timeline {played} is played by more than one Timeline; only the first plays it."
            ));
        } else {
            slots[child].driver = Some(parent);
        }
    }
    let depth = |slots: &[Slot], index: usize| {
        let mut depth = 0;
        let mut above = slots[index].driver;
        while let Some(driver) = above {
            depth += 1;
            if depth >= MAX_NESTED_DEPTH {
                break;
            }
            above = slots[driver].driver;
        }
        depth
    };
    for index in 0..slots.len() {
        if depth(slots, index) >= MAX_NESTED_DEPTH {
            refuse(format!(
                "Timeline {} is more than {MAX_NESTED_DEPTH} Timelines deep; it is not played.",
                slots[index].id
            ));
            slots[index].driver = None;
        }
    }
    for index in 0..slots.len() {
        slots[index].depth = depth(slots, index) as u8;
    }
}

/// What a Timeline's effects ask of their Particle Systems as playback
/// moves from `before`, the time they were last placed at (`None` at the
/// start and after a jump or a stop), to `now`. Playing on into an effect
/// starts its system from empty; playing on past its end stops emitting
/// and lets the particles live out. After a loop's wrap or a jump, a
/// system inside its effect plays from empty at the new time and one
/// outside is emptied.
fn effect_commands(
    timeline: &Timeline,
    (before, continuous, wrapped, now): (Option<f64>, bool, bool, f64),
    out: &mut Vec<ParticleCommand>,
) {
    use rot_scene::timeline_cues::Stretch::{After, Before, During};
    for effect in &timeline.effects {
        let mut push = |action| {
            out.push(ParticleCommand {
                id: effect.system.clone(),
                action,
            })
        };
        let is = effect.stretch(now, timeline.duration);
        match before.map(|before| effect.stretch(before, timeline.duration)) {
            Some(was) if continuous && !wrapped => match (was, is) {
                (Before, During) => push(ParticleAction::Restart),
                (Before, After) => {
                    push(ParticleAction::Restart);
                    push(ParticleAction::Stop);
                }
                (During, After) => push(ParticleAction::Stop),
                _ => {}
            },
            Some(_) if continuous => match is {
                Before => push(ParticleAction::Clear),
                During => push(ParticleAction::Restart),
                After => {
                    push(ParticleAction::Restart);
                    push(ParticleAction::Stop);
                }
            },
            was => match is {
                During => push(ParticleAction::Restart),
                Before | After if was.is_some() => push(ParticleAction::Clear),
                Before | After => {}
            },
        }
    }
}

/// Empty every system a Timeline's effects play.
fn clear_effects(timeline: &Timeline, out: &mut Vec<ParticleCommand>) {
    out.extend(timeline.effects.iter().map(|effect| ParticleCommand {
        id: effect.system.clone(),
        action: ParticleAction::Clear,
    }));
}

/// What a script asked of a timeline during a tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum TimelineCommand {
    Play,
    Pause,
    /// Back to the start, paused.
    Stop,
    Time(f32),
    Speed(f32),
}

/// One timeline's progress during Play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TimelineState {
    pub(crate) time: f64,
    pub(crate) playing: bool,
    /// Speed set from a script, replacing the authored one for this Play.
    pub(crate) speed: Option<f32>,
    /// The pose must be applied once although the timeline is not playing.
    dirty: bool,
    /// The time last shown while playing; events up to it have fired. `None`
    /// at the start and after a jump.
    shown: Option<f64>,
    /// A loop passed its end since `shown`.
    wrapped: bool,
    /// The time of the pose last shown, playing or not; its clips hold
    /// their Animators while the Timeline is paused or stopped there.
    posed: Option<f64>,
    /// `stop` was the last request: the Timeline's fades are cleared.
    stopped: bool,
    /// The time the effects were last placed at while playing; `None` at
    /// the start and after a jump or a stop.
    effects_at: Option<f64>,
    /// For a Timeline played inside another, the entry playing it, or
    /// [`HELD`] once it has left them; `None` before any.
    driven: Option<u16>,
}

/// An event reached this tick: the object's index, the event's name and
/// value.
pub(crate) type FiredEvent = (usize, String, Option<TimelineEventValue>);

/// An Animation Player's clip resolved for its object, or a Timeline file
/// bound to the scene: the Timeline that plays it and, for a clip, the
/// numbers of the pose it writes.
#[derive(Debug)]
struct PlayerClip {
    timeline: Timeline,
    mask: Option<ChannelMask>,
}

/// A Timeline component, or an Animation Player, as the runtime addresses
/// it.
#[derive(Clone, Debug)]
struct Slot {
    id: String,
    owner: usize,
    component: usize,
    /// Property tracks Play can follow; empty for most Timelines.
    properties: Vec<PropertySlot>,
    /// For an Animation Player, its clip; for a Timeline file, the file
    /// bound to the scene.
    clip: Option<Arc<PlayerClip>>,
    /// The Timeline plays model clips on Animators.
    has_clips: bool,
    /// The Timeline fades the screen.
    has_fades: bool,
    /// The slot of the Timeline that plays this one inside it.
    driver: Option<usize>,
    /// How many Timelines play this one, through others.
    depth: u8,
}

pub(crate) type TimelineStates = HashMap<String, TimelineState>;

/// Timeline state of one Play session.
#[derive(Clone, Debug, Default)]
pub(crate) struct TimelineRuntime {
    /// The scene the slots were read from.
    scene: Weak<ComponentScene>,
    slots: Arc<Vec<Slot>>,
    /// Per Timeline component ID.
    pub(crate) states: Arc<TimelineStates>,
    /// Requests from scripts, applied at the start of the next tick.
    pub(crate) pending: Vec<(String, TimelineCommand)>,
    active: usize,
    /// Timelines with clips that have shown a pose, so hold an Animator
    /// even when idle.
    holding: usize,
    /// The scene whose clips were last checked against the Animators.
    checked: Weak<ComponentScene>,
    /// Console warnings found reading the scene, not yet logged: clips
    /// that are missing and property tracks with no component to key.
    pub(crate) unlogged: Vec<String>,
}

fn timeline_of<'a>(scene: &'a ComponentScene, slot: &'a Slot) -> Option<&'a Timeline> {
    if let Some(clip) = &slot.clip {
        return Some(&clip.timeline);
    }
    match &scene
        .objects
        .get(slot.owner)?
        .components
        .get(slot.component)?
        .kind
    {
        Component::Timeline(timeline) => Some(timeline),
        _ => None,
    }
}

impl TimelineRuntime {
    pub(crate) fn new(scene: &Arc<ComponentScene>) -> Self {
        let mut runtime = Self::default();
        runtime.sync(scene);
        runtime
    }

    /// Whether the scene has no timelines, so a tick has nothing to play.
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Read the timelines of a scene that replaced the last one. A timeline
    /// that was there before keeps its progress; a new one starts as authored.
    pub(crate) fn sync(&mut self, scene: &Arc<ComponentScene>) -> bool {
        if std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene)) {
            return false;
        }
        self.scene = Arc::downgrade(scene);
        let mut slots = Vec::new();
        let mut states = TimelineStates::new();
        let mut indices: Option<HashMap<&str, usize>> = None;
        for (owner, object) in scene.objects.iter().enumerate() {
            for (component, instance) in object.components.iter().enumerate() {
                let (authored, clip) = match &instance.kind {
                    Component::Timeline(timeline) if timeline.sequence.is_empty() => {
                        (Some(timeline), None)
                    }
                    Component::Timeline(timeline) => {
                        let resolved = rot_scene::timeline_sequence::resolve_timeline(
                            timeline,
                            &scene.timeline_sequences,
                            &scene.objects,
                            &object.id,
                        );
                        self.unlogged.extend(resolved.warnings);
                        (
                            None,
                            Some(Arc::new(PlayerClip {
                                timeline: resolved.timeline,
                                mask: None,
                            })),
                        )
                    }
                    Component::AnimationPlayer(player) if !player.clip.is_empty() => {
                        let Some(clip) = scene.animation_clips.get(&player.clip) else {
                            self.unlogged.push(format!(
                                "Animation Player {} on {} names clip {}, which is not in the project; it plays nothing.",
                                instance.id, object.name, player.clip
                            ));
                            continue;
                        };
                        let resolved = clip.resolve(player, object);
                        self.unlogged.extend(resolved.warnings);
                        (
                            None,
                            Some(Arc::new(PlayerClip {
                                timeline: resolved.timeline,
                                mask: Some(resolved.mask),
                            })),
                        )
                    }
                    _ => continue,
                };
                let Some(timeline) = authored.or(clip.as_deref().map(|clip| &clip.timeline)) else {
                    continue;
                };
                let state = self
                    .states
                    .get(&instance.id)
                    .copied()
                    .unwrap_or(TimelineState {
                        time: 0.0,
                        playing: timeline.play_on_start,
                        speed: None,
                        dirty: false,
                        shown: None,
                        wrapped: false,
                        posed: None,
                        stopped: false,
                        effects_at: None,
                        driven: None,
                    });
                states.insert(instance.id.clone(), state);
                let properties = if timeline.property_tracks.is_empty() {
                    Vec::new()
                } else {
                    let indices = indices.get_or_insert_with(|| {
                        scene
                            .objects
                            .iter()
                            .enumerate()
                            .map(|(index, object)| (object.id.as_str(), index))
                            .collect()
                    });
                    timeline_property::resolve(scene, timeline, indices)
                };
                let has_clips = !timeline.clips.is_empty();
                let has_fades = !timeline.fades.is_empty();
                slots.push(Slot {
                    id: instance.id.clone(),
                    owner,
                    component,
                    properties,
                    clip,
                    has_clips,
                    has_fades,
                    driver: None,
                    depth: 0,
                });
            }
        }
        link_nested(scene, &mut slots, &mut self.unlogged);
        // A Timeline played inside another ignores its own Play On Start.
        for slot in slots.iter().filter(|slot| slot.driver.is_some()) {
            if !self.states.contains_key(&slot.id) {
                if let Some(state) = states.get_mut(&slot.id) {
                    state.playing = false;
                }
            }
        }
        self.slots = Arc::new(slots);
        self.states = Arc::new(states);
        self.count_active();
        true
    }

    /// The fade over the game picture: of the Timelines that have shown a
    /// time and were not stopped, the strongest fade at that time. Read
    /// after a tick commits; it changes nothing scripts see.
    pub(crate) fn screen_fade(
        &self,
        scene: &ComponentScene,
        enabled: impl Fn(usize) -> bool,
    ) -> Option<[f32; 4]> {
        if !self.slots.iter().any(|slot| slot.has_fades) {
            return None;
        }
        rot_scene::timeline_cues::strongest(self.slots.iter().filter(|slot| slot.has_fades).map(
            |slot| {
                let timeline = timeline_of(scene, slot)?;
                let state = self.states.get(&slot.id)?;
                let instance = &scene
                    .objects
                    .get(slot.owner)?
                    .components
                    .get(slot.component)?;
                if state.stopped || !instance.enabled || !enabled(slot.owner) {
                    return None;
                }
                rot_scene::timeline_cues::fade_at(&timeline.fades, state.posed?)
            },
        ))
    }

    /// Where a Timeline is, for a run that draws it to pictures.
    pub(crate) fn progress(&self, id: &str) -> Option<crate::TimelineProgress> {
        let scene = self.scene.upgrade()?;
        let slot = self.slots.iter().find(|slot| slot.id == id)?;
        let timeline = timeline_of(&scene, slot)?;
        let state = self.states.get(id)?;
        Some(crate::TimelineProgress {
            shown: state.posed.filter(|_| !state.stopped),
            playing: state.playing,
            looping: timeline.looping,
            duration: f64::from(timeline.duration),
            speed: f64::from(state.speed.unwrap_or(timeline.speed)),
        })
    }

    /// For each Timeline, the index of the one that plays it.
    #[cfg(test)]
    pub(crate) fn drivers(&self) -> Vec<Option<usize>> {
        self.slots.iter().map(|slot| slot.driver).collect()
    }

    fn count_active(&mut self) {
        self.active = self
            .states
            .values()
            .filter(|state| state.playing || state.dirty)
            .count();
        self.holding = self
            .slots
            .iter()
            .filter(|slot| {
                slot.has_clips && self.states.get(&slot.id).is_some_and(|s| s.posed.is_some())
            })
            .count();
    }

    /// Warn of Timeline clips no active Animator can show: one not loaded,
    /// or not of the Animator's model.
    fn warn_unshown_clips(
        &mut self,
        scene: &ComponentScene,
        animators: &[ResolvedComponentAnimation],
    ) {
        for slot in self.slots.iter().filter(|slot| slot.has_clips) {
            let Some(timeline) = timeline_of(scene, slot) else {
                continue;
            };
            for entry in &timeline.clips {
                let Some(animator) = animators
                    .iter()
                    .find(|resolved| resolved.component_id == entry.animator)
                else {
                    continue;
                };
                if !animator.timeline_clips.contains_key(&entry.clip) {
                    let warning = format!(
                        "Timeline {} plays clip {} on the Animator on {}, which is not one of its model's clips; it shows nothing.",
                        slot.id, entry.clip, animator.object_id
                    );
                    if !self.unlogged.contains(&warning) {
                        self.unlogged.push(warning);
                    }
                }
            }
        }
    }

    /// Apply the requests waiting from the last tick, advance every playing
    /// timeline by `dt`, and write its poses into `staged` and the objects it
    /// switches into `writes`. Returns the state to install when the tick
    /// commits, or `None` when nothing changed. With `fire`, the events
    /// playback reached are added to `fired` in time order, and its sounds,
    /// camera cuts and Animator states (among the active `animators`) to
    /// `writes`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &self,
        scene: &Arc<ComponentScene>,
        indices: &HashMap<String, usize>,
        committed: &[Transform],
        animators: &[ResolvedComponentAnimation],
        dt: f64,
        enabled: impl Fn(usize) -> bool,
        staged: &mut Option<Vec<Transform>>,
        fire: bool,
        fired: &mut Vec<FiredEvent>,
        writes: &mut TimelineWrites,
        present: &Present<'_>,
    ) -> Option<Self> {
        let synced = std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene));
        if synced
            && self.unlogged.is_empty()
            && (self.slots.is_empty()
                || (self.active == 0 && self.holding == 0 && self.pending.is_empty()))
        {
            return None;
        }
        let mut next = self.clone();
        next.sync(scene);
        if !std::ptr::eq(next.checked.as_ptr(), Arc::as_ptr(scene)) {
            next.checked = Arc::downgrade(scene);
            next.warn_unshown_clips(scene, animators);
        }
        let pending = std::mem::take(&mut next.pending);
        let mut states = (*next.states).clone();
        for (id, request) in &pending {
            let Some(state) = states.get_mut(id) else {
                continue;
            };
            let timeline = next
                .slots
                .iter()
                .find(|slot| slot.id == *id)
                .and_then(|slot| timeline_of(scene, slot));
            command(state, timeline, *request, writes);
        }
        let finishing = if next.slots.iter().any(|slot| slot.driver.is_some()) {
            drive_nested(scene, &next.slots, &mut states, &enabled, writes)
        } else {
            Vec::new()
        };
        for slot in next.slots.iter() {
            let (Some(timeline), Some(state)) =
                (timeline_of(scene, slot), states.get_mut(&slot.id))
            else {
                continue;
            };
            let instance = &scene.objects[slot.owner].components[slot.component];
            if !instance.enabled || !enabled(slot.owner) {
                continue;
            }
            if !(state.playing || state.dirty) {
                // An idle Timeline holds its clips' poses where it stopped.
                if let (true, Some(posed)) = (slot.has_clips, state.posed) {
                    clips_shown(timeline, animators, posed, None, writes);
                }
                continue;
            }
            let duration = f64::from(timeline.duration);
            state.time = state.time.clamp(0.0, duration);
            if slot.has_clips {
                // Root travel only while playing on from the pose before,
                // with no jump between.
                let before = state
                    .posed
                    .filter(|_| state.playing && state.shown.is_some() && !state.wrapped);
                clips_shown(timeline, animators, state.time, before, writes);
            }
            state.posed = Some(state.time);
            // The pose for this tick is the one at the current time; time then
            // moves on, so a timeline starts on its first key.
            for track in &timeline.tracks {
                let Some(&target) = indices.get(&track.target) else {
                    continue;
                };
                if !enabled(target) {
                    continue;
                }
                let Some(pose) = track.sample(state.time as f32) else {
                    continue;
                };
                let current = &staged.as_deref().unwrap_or(committed)[target];
                // A clip writes only the numbers it changes, so a script may
                // move the others.
                let pose = match slot.clip.as_ref().and_then(|clip| clip.mask.as_ref()) {
                    Some(mask) => apply_mask(current, &pose, mask),
                    None => pose,
                };
                if !same_transform(current, &pose) {
                    staged.get_or_insert_with(|| committed.to_vec())[target] = pose;
                }
            }
            // Keyed fields follow, written where a script's setter writes.
            if !slot.properties.is_empty() {
                let present = Present {
                    timelines: Some(&next.states),
                    ..*present
                };
                writes.properties.sample(
                    scene,
                    timeline,
                    &slot.properties,
                    state.time as f32,
                    &present,
                    &enabled,
                );
                writes.audio.append(&mut writes.properties.audio);
            }
            // Activation follows the pose: on inside a range, off outside.
            for (number, range) in timeline.activations.iter().enumerate() {
                let Some(&target) = indices.get(&range.target) else {
                    continue;
                };
                if timeline.activations[..number]
                    .iter()
                    .any(|earlier| earlier.target == range.target)
                {
                    continue;
                }
                let on = timeline.activation_at(&range.target, state.time as f32) == Some(true);
                if on == scene.objects[target].enabled {
                    writes.object_enabled.remove(&target);
                } else {
                    writes.object_enabled.insert(target, on);
                }
            }
            state.dirty = false;
            if !state.playing {
                continue;
            }
            if fire {
                // Events, sounds and cuts between the time last shown and this
                // one, in time order.
                let now = state.time;
                let pass = (state.shown, state.wrapped, now);
                fired.extend(
                    reached(&timeline.events, |event| event.time, pass)
                        .into_iter()
                        .map(|index| {
                            let event = &timeline.events[index];
                            (slot.owner, event.name.clone(), event.value.clone())
                        }),
                );
                let speed = f64::from(state.speed.unwrap_or(timeline.speed));
                let mut sounds = reached(&timeline.audio, |cue| cue.time, pass);
                sounds.retain(|&index| timeline.audio[index].length.is_none());
                for index in sounds {
                    let cue = &timeline.audio[index];
                    writes.audio.push(AudioCommand {
                        source_id: cue.source.clone(),
                        action: SourceAction::OneShot(cue.volume),
                    });
                }
                for cue in &timeline.audio {
                    sound_clip(cue, pass, speed, &mut writes.audio);
                }
                if !timeline.effects.is_empty() {
                    let moved = (state.effects_at, state.shown.is_some(), state.wrapped, now);
                    effect_commands(timeline, moved, &mut writes.properties.particles);
                    state.effects_at = Some(now);
                }
                if let Some(&index) = reached(&timeline.camera_cuts, |cut| cut.time, pass).last() {
                    let cut = &timeline.camera_cuts[index];
                    writes.camera = Some((cut.camera.clone(), f64::from(cut.blend)));
                }
                for index in reached(&timeline.animations, |entry| entry.time, pass) {
                    let entry = &timeline.animations[index];
                    if let Some(play) = animator_play(animators, entry) {
                        writes.play(play);
                    }
                }
                (state.shown, state.wrapped) = (Some(now), false);
            }
            if state.time >= duration && !timeline.looping {
                // The last pose has now been shown.
                state.playing = false;
                continue;
            }
            let speed = f64::from(state.speed.unwrap_or(timeline.speed));
            state.time += dt * speed;
            if state.time >= duration {
                // A loop carries the remainder over, so its period is exactly
                // its duration. A one-shot stops on its last key.
                state.time = if timeline.looping {
                    state.wrapped = true;
                    state.time % duration
                } else {
                    duration
                };
            }
        }
        for (index, end) in finishing {
            let slot = &next.slots[index];
            if let Some(state) = states.get_mut(&slot.id) {
                command(
                    state,
                    timeline_of(scene, slot),
                    TimelineCommand::Pause,
                    writes,
                );
                state.time = end;
            }
        }
        next.states = Arc::new(states);
        next.count_active();
        Some(next)
    }
}
