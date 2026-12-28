//! The Timeline's sheet, as in Unity's Timeline and Unreal's Sequencer: a
//! time ruler, one row per track and per list, a mark for every key and
//! entry, and the preview's playhead. A mark reaches the Inspector draft only
//! when its drag ends, so one drag is one Undo step.
use super::name_of;
use crate::scene_editor::component_field;
use crate::scene_editor::component_workspace::component_animation_preview::PreviewEdit;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::timeline::Timeline;
use rot_scene::timeline_cues::FadeDirection;
use ui_kit::tokens::{FOCUS_RING, RADIUS_CONTROL, ROW_HEIGHT, SPACE_S, SPACE_XS, TEXT_SMALL};

/// One tick of the fixed 60 Hz step: what the arrow keys move.
const FRAME: f32 = 1.0 / 60.0;
/// The least gap between neighbouring keys, whose times must rise.
const KEY_GAP: f32 = 0.001;
/// A dragged mark lands on hundredths of a second.
const DRAG_STEP: f32 = 0.01;
/// Rows shown before the sheet scrolls.
const VISIBLE_ROWS: usize = 8;
/// Half the width by which a mark is grabbed: 10 points, 8 px or more at any
/// UI scale.
const HIT: f32 = 5.0;
/// Least room between two labelled ticks on the ruler.
const TICK_SPACING: f32 = 48.0;
/// Seconds between labelled ticks, finest first.
const STEPS: [f32; 20] = [
    0.01, 0.02, 0.05, 0.1, 0.2, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0,
    600.0, 900.0, 1800.0, 3600.0,
];

/// A list of timed entries. A further list in `Timeline` is one more variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum List {
    Events,
    Activations,
    Audio,
    CameraCuts,
    Animations,
    Clips,
    Fades,
    Effects,
    Timelines,
}

/// The shortest a sound clip or an animation clip is trimmed to.
const CLIP_LENGTH: f32 = 0.01;

impl List {
    /// The lists in sheet order, below the tracks.
    const ALL: [Self; 9] = [
        Self::Events,
        Self::Activations,
        Self::Audio,
        Self::CameraCuts,
        Self::Animations,
        Self::Clips,
        Self::Fades,
        Self::Effects,
        Self::Timelines,
    ];

    fn label(self) -> Text {
        match self {
            Self::Events => Text::TimelineEvents,
            Self::Activations => Text::TimelineActivations,
            Self::Audio => Text::TimelineAudio,
            Self::CameraCuts => Text::TimelineCameraCuts,
            Self::Animations => Text::TimelineAnimations,
            Self::Clips => Text::TimelineClips,
            Self::Fades => Text::TimelineFades,
            Self::Effects => Text::TimelineEffects,
            Self::Timelines => Text::TimelineNested,
        }
    }

    /// Whether an entry is a stretch of time rather than a moment: an
    /// activation, a clip, a fade, or a sound, an effect or a Timeline with
    /// a length.
    fn ranged(self, timeline: &Timeline, index: usize) -> bool {
        match self {
            Self::Activations | Self::Clips | Self::Fades => true,
            Self::Audio => timeline.audio[index].length.is_some(),
            Self::Effects => timeline.effects[index].end.is_some(),
            Self::Timelines => timeline.timelines[index].end.is_some(),
            Self::Events | Self::CameraCuts | Self::Animations => false,
        }
    }

    /// The least length a ranged entry is trimmed to, and the earliest its
    /// start may be trimmed back to: a clip cannot start before its sound or
    /// animation does.
    fn trim_limits(self, timeline: &Timeline, index: usize) -> (f32, f32) {
        match self {
            Self::Audio => {
                let cue = &timeline.audio[index];
                (CLIP_LENGTH, cue.time - cue.offset.unwrap_or(0.0))
            }
            Self::Clips => {
                let clip = &timeline.clips[index];
                (CLIP_LENGTH, clip.time - clip.offset / clip.speed)
            }
            Self::Events
            | Self::Activations
            | Self::CameraCuts
            | Self::Animations
            | Self::Fades
            | Self::Effects
            | Self::Timelines => (KEY_GAP, 0.0),
        }
    }

    fn len(self, timeline: &Timeline) -> usize {
        match self {
            Self::Events => timeline.events.len(),
            Self::Activations => timeline.activations.len(),
            Self::Audio => timeline.audio.len(),
            Self::CameraCuts => timeline.camera_cuts.len(),
            Self::Animations => timeline.animations.len(),
            Self::Clips => timeline.clips.len(),
            Self::Fades => timeline.fades.len(),
            Self::Effects => timeline.effects.len(),
            Self::Timelines => timeline.timelines.len(),
        }
    }

    /// Start and end of an entry; a moment's are the same.
    fn span(self, timeline: &Timeline, index: usize) -> (f32, f32) {
        let moment = |time| (time, time);
        match self {
            Self::Events => moment(timeline.events[index].time),
            Self::Activations => {
                let range = &timeline.activations[index];
                (range.start, range.end)
            }
            Self::Audio => {
                let cue = &timeline.audio[index];
                (cue.time, cue.time + cue.length.unwrap_or(0.0))
            }
            Self::CameraCuts => moment(timeline.camera_cuts[index].time),
            Self::Animations => moment(timeline.animations[index].time),
            Self::Clips => {
                let clip = &timeline.clips[index];
                (clip.time, clip.time + clip.length)
            }
            Self::Fades => {
                let fade = &timeline.fades[index];
                (fade.start, fade.end)
            }
            Self::Effects => {
                let effect = &timeline.effects[index];
                (effect.start, effect.end.unwrap_or(effect.start))
            }
            Self::Timelines => {
                let entry = &timeline.timelines[index];
                (entry.start, entry.end.unwrap_or(entry.start))
            }
        }
    }

    fn set_span(self, timeline: &mut Timeline, index: usize, (start, end): (f32, f32)) {
        match self {
            Self::Events => timeline.events[index].time = start,
            Self::Activations => {
                let range = &mut timeline.activations[index];
                (range.start, range.end) = (start, end);
            }
            Self::Audio => {
                let cue = &mut timeline.audio[index];
                let Some(length) = cue.length else {
                    cue.time = start;
                    return;
                };
                let trimmed = trim(cue.time, length, (start, end), timeline.duration);
                (cue.time, cue.length) = (start, Some(trimmed.length));
                if trimmed.clip_in != 0.0 {
                    let offset = (cue.offset.unwrap_or(0.0) + trimmed.clip_in).max(0.0);
                    cue.offset = (offset > 0.0).then_some(offset);
                }
                // Fades shorten to fit: the fade out first, as a trimmed end
                // cuts into it.
                if let Some(fade) = cue.fade_out.as_mut() {
                    *fade = fade.min(trimmed.length);
                }
                let room = trimmed.length - cue.fade_out.unwrap_or(0.0);
                cue.fade_in = cue
                    .fade_in
                    .map(|fade| fade.min(room))
                    .filter(|fade| *fade > 0.0);
            }
            Self::CameraCuts => timeline.camera_cuts[index].time = start,
            Self::Animations => timeline.animations[index].time = start,
            Self::Clips => {
                let clip = &mut timeline.clips[index];
                let trimmed = trim(clip.time, clip.length, (start, end), timeline.duration);
                (clip.time, clip.length) = (start, trimmed.length);
                clip.offset = (clip.offset + trimmed.clip_in * clip.speed).max(0.0);
            }
            Self::Fades => {
                let fade = &mut timeline.fades[index];
                (fade.start, fade.end) = (start, end);
            }
            Self::Effects => {
                let latest = (timeline.duration - KEY_GAP).max(0.0);
                let effect = &mut timeline.effects[index];
                set_start_and_end(&mut effect.start, &mut effect.end, (start, end), latest);
            }
            Self::Timelines => {
                let latest = (timeline.duration - KEY_GAP).max(0.0);
                let entry = &mut timeline.timelines[index];
                set_start_and_end(&mut entry.start, &mut entry.end, (start, end), latest);
            }
        }
    }

    fn remove(self, timeline: &mut Timeline, index: usize) {
        match self {
            Self::Events => drop(timeline.events.remove(index)),
            Self::Activations => drop(timeline.activations.remove(index)),
            Self::Audio => drop(timeline.audio.remove(index)),
            Self::CameraCuts => drop(timeline.camera_cuts.remove(index)),
            Self::Animations => drop(timeline.animations.remove(index)),
            Self::Clips => drop(timeline.clips.remove(index)),
            Self::Fades => drop(timeline.fades.remove(index)),
            Self::Effects => drop(timeline.effects.remove(index)),
            Self::Timelines => drop(timeline.timelines.remove(index)),
        }
    }

    /// What a creator calls an entry: its name, or the object it plays.
    fn name<'a>(self, timeline: &'a Timeline, index: usize, objects: &'a [ObjectNode]) -> &'a str {
        match self {
            Self::Events => &timeline.events[index].name,
            Self::Activations => name_of(objects, &timeline.activations[index].target),
            Self::Audio => holder(objects, &timeline.audio[index].source),
            Self::CameraCuts => holder(objects, &timeline.camera_cuts[index].camera),
            Self::Animations => &timeline.animations[index].state,
            Self::Clips => holder(objects, &timeline.clips[index].animator),
            Self::Fades => match timeline.fades[index].direction {
                FadeDirection::Out => Text::TimelineFadeDirectionOut.plain(),
                FadeDirection::In => Text::TimelineFadeDirectionIn.plain(),
            },
            Self::Effects => holder(objects, &timeline.effects[index].system),
            Self::Timelines => holder(objects, &timeline.timelines[index].timeline),
        }
    }
}

/// An effect's or a played Timeline's new span: one with an End takes
/// both; one without moves its Start, which stays before the end.
fn set_start_and_end(start: &mut f32, end: &mut Option<f32>, span: (f32, f32), latest: f32) {
    match end {
        Some(end) => (*start, *end) = span,
        None => *start = span.0.min(latest),
    }
}

/// A ranged entry's new length, and how far its start was trimmed into
/// (or, when negative, out of) what it plays.
struct Trimmed {
    length: f32,
    clip_in: f32,
}

/// An entry at `time` lasting `length` now spans `after`. Moving the start
/// alone trims the entry: what it plays stays where it was in time, as in
/// Unity's Timeline and Unreal's Sequencer. Moving both keeps the length.
fn trim(time: f32, length: f32, after: (f32, f32), duration: f32) -> Trimmed {
    let end = time + length;
    let (mut length, clip_in) = if after.1 == end {
        (after.1 - after.0, after.0 - time)
    } else if after.0 == time {
        (after.1 - after.0, 0.0)
    } else {
        (length, 0.0)
    };
    // The end stays within the duration despite rounding.
    while after.0 + length > duration {
        length = length.next_down();
    }
    Trimmed { length, clip_in }
}

/// `time` moved by whole steps of float rounding until `end - start` is at
/// least `least`: a trimmed entry keeps its least length exactly.
fn keep_apart(start: f32, end: f32, least: f32, move_start: bool) -> f32 {
    let (mut start, mut end) = (start, end);
    while end - start < least {
        if move_start {
            start = start.next_down();
        } else {
            end = end.next_up();
        }
    }
    if move_start {
        start
    } else {
        end
    }
}

/// The name of the object holding a component.
fn holder<'a>(objects: &'a [ObjectNode], component: &'a str) -> &'a str {
    objects
        .iter()
        .find(|object| object.components.iter().any(|part| part.id == component))
        .map_or(component, |object| object.name.as_str())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Track(usize),
    /// A property track, below the transform tracks.
    Property(usize),
    List(List),
}

fn row_count(timeline: &Timeline) -> usize {
    timeline.tracks.len() + timeline.property_tracks.len() + List::ALL.len()
}

fn row(timeline: &Timeline, number: usize) -> Row {
    let tracks = timeline.tracks.len();
    let properties = timeline.property_tracks.len();
    if number < tracks {
        Row::Track(number)
    } else if number < tracks + properties {
        Row::Property(number - tracks)
    } else {
        Row::List(List::ALL[number - tracks - properties])
    }
}

fn row_number(timeline: &Timeline, row: Row) -> usize {
    match row {
        Row::Track(track) => track,
        Row::Property(track) => timeline.tracks.len() + track,
        Row::List(list) => {
            timeline.tracks.len()
                + timeline.property_tracks.len()
                + List::ALL.iter().position(|each| *each == list).unwrap_or(0)
        }
    }
}

/// What a row is called at its left: a track's object, a property track's
/// object and field, or a list's name.
fn row_name(timeline: &Timeline, row: Row, objects: &[ObjectNode]) -> String {
    match row {
        Row::Track(track) => name_of(objects, &timeline.tracks[track].target).to_owned(),
        Row::Property(track) => {
            let track = &timeline.property_tracks[track];
            format!("{} · {}", name_of(objects, &track.target), track.field)
        }
        Row::List(list) => list.label().plain().to_owned(),
    }
}

/// A property track's value at `time`, as the Timeline sets it, for the
/// right of its row: a number, On or Off, or a colour in hex. Shown for
/// every field, so one the views do not draw, such as a sound's volume,
/// is seen while scrubbing.
fn row_value(timeline: &Timeline, row: Row, objects: &[ObjectNode], time: f32) -> Option<String> {
    use rot_scene::timeline_property::{self as property, TimelineValue};
    let Row::Property(index) = row else {
        return None;
    };
    let track = timeline.property_tracks.get(index)?;
    let part = objects
        .iter()
        .find(|object| object.id == track.target)?
        .components
        .iter()
        .find(|part| part.id == track.component)?;
    let field = property::keyable(property::component_type(&part.kind), &track.field).ok()?;
    let hex = |channels: &[f32]| {
        channels.iter().fold(String::from("#"), |text, channel| {
            format!(
                "{text}{:02X}",
                (channel.clamp(0.0, 1.0) * 255.0).round() as u8
            )
        })
    };
    Some(match track.sample(time, field)? {
        TimelineValue::Toggle(true) => Text::TimelineValueOn.plain().to_owned(),
        TimelineValue::Toggle(false) => Text::TimelineValueOff.plain().to_owned(),
        TimelineValue::Number(number) if field.kind == property::FieldKind::Whole => {
            format!("{number:.0}")
        }
        TimelineValue::Number(number) => format!("{number:.2}"),
        TimelineValue::Rgb(rgb) => hex(&rgb),
        TimelineValue::Rgba(rgba) => hex(&rgba),
    })
}

fn mark_count(timeline: &Timeline, row: Row) -> usize {
    match row {
        Row::Track(track) => timeline
            .tracks
            .get(track)
            .map_or(0, |track| track.keys.len()),
        Row::Property(track) => timeline
            .property_tracks
            .get(track)
            .map_or(0, |track| track.keys.len()),
        Row::List(list) => list.len(timeline),
    }
}

/// A key or an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    row: Row,
    index: usize,
}

impl Mark {
    fn exists(self, timeline: &Timeline) -> bool {
        self.index < mark_count(timeline, self.row)
    }

    fn span(self, timeline: &Timeline) -> (f32, f32) {
        match self.row {
            Row::Track(track) => {
                let time = timeline.tracks[track].keys[self.index].time;
                (time, time)
            }
            Row::Property(track) => {
                let time = timeline.property_tracks[track].keys[self.index].time;
                (time, time)
            }
            Row::List(list) => list.span(timeline, self.index),
        }
    }

    fn set(self, timeline: &mut Timeline, span: (f32, f32)) {
        match self.row {
            Row::Track(track) => timeline.tracks[track].keys[self.index].time = span.0,
            Row::Property(track) => {
                timeline.property_tracks[track].keys[self.index].time = span.0;
            }
            Row::List(list) => list.set_span(timeline, self.index, span),
        }
    }

    /// Remove the mark. A track keeps its last key.
    fn remove(self, timeline: &mut Timeline) -> bool {
        match self.row {
            Row::Track(track) => {
                let keys = &mut timeline.tracks[track].keys;
                if keys.len() < 2 {
                    return false;
                }
                keys.remove(self.index);
            }
            Row::Property(track) => {
                let keys = &mut timeline.property_tracks[track].keys;
                if keys.len() < 2 {
                    return false;
                }
                keys.remove(self.index);
            }
            Row::List(list) => list.remove(timeline, self.index),
        }
        true
    }

    fn move_label(self) -> Text {
        match self.row {
            Row::Track(_) | Row::Property(_) => Text::TimelineMoveKey,
            Row::List(_) => Text::TimelineMoveEntry,
        }
    }

    fn delete_label(self) -> Text {
        match self.row {
            Row::Track(_) | Row::Property(_) => Text::TimelineDeleteKey,
            Row::List(_) => Text::TimelineDeleteEntry,
        }
    }

    /// The hover text: what the mark is and when.
    fn describe(self, timeline: &Timeline, objects: &[ObjectNode]) -> String {
        let (start, end) = self.span(timeline);
        let name = match self.row {
            Row::Track(_) | Row::Property(_) => {
                return format!("{} {start:.2} s", Text::TimelineKey.plain());
            }
            Row::List(list) => list.name(timeline, self.index, objects),
        };
        if start == end {
            Text::TimelineSheetMark
                .plain()
                .replace("{name}", name)
                .replace("{time}", &format!("{start:.2}"))
        } else {
            Text::TimelineSheetRange
                .plain()
                .replace("{name}", name)
                .replace("{start}", &format!("{start:.2}"))
                .replace("{end}", &format!("{end:.2}"))
        }
    }
}

/// Which part of a mark is held: an activation's ends drag separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Whole,
    Start,
    End,
}

/// The dock's visible interval in seconds. A fitted view follows changes
/// to the sequence duration; zoom and pan are transient editor state.
#[derive(Clone, Copy, Default)]
pub(in crate::scene_editor) struct TimelineSheetViewport {
    window: Option<egui::Rangef>,
}

impl TimelineSheetViewport {
    pub(in crate::scene_editor) fn fit(&mut self) {
        self.window = None;
    }

    fn range(self, duration: f32) -> egui::Rangef {
        self.window
            .map_or(egui::Rangef::new(0.0, duration), |window| {
                Self::bounded(duration, window.min, window.span())
            })
    }

    fn bounded(duration: f32, start: f32, width: f32) -> egui::Rangef {
        let width = width.clamp(duration.min(FRAME), duration);
        let start = start.clamp(0.0, duration - width);
        egui::Rangef::new(start, (start + width).min(duration))
    }

    fn set(&mut self, duration: f32, start: f32, width: f32) {
        self.window = (width < duration).then(|| Self::bounded(duration, start, width));
    }

    fn zoom(&mut self, axis: TimeAxis, x: f32, steps: f32) {
        let fraction = axis.fraction(x);
        let anchor = axis.window.min + fraction * axis.window.span();
        let width =
            (axis.window.span() * (-steps).exp2()).clamp(axis.duration.min(FRAME), axis.duration);
        self.set(axis.duration, anchor - fraction * width, width);
    }

    fn reveal(&mut self, duration: f32, time: f32) {
        let window = self.range(duration);
        if !window.contains(time) {
            let start = time.min(window.min).max(time - window.span());
            self.set(duration, start, window.span());
        }
    }
}

#[derive(Clone, Copy)]
struct TimeAxis {
    duration: f32,
    span: egui::Rangef,
    window: egui::Rangef,
}

impl TimeAxis {
    fn new(duration: f32, span: egui::Rangef, viewport: Option<&TimelineSheetViewport>) -> Self {
        let duration = duration.max(0.0);
        Self {
            duration,
            span,
            window: viewport.copied().unwrap_or_default().range(duration),
        }
    }

    fn fraction(self, x: f32) -> f32 {
        ((x - self.span.min) / self.span.span().max(1.0)).clamp(0.0, 1.0)
    }

    fn time(self, x: f32) -> f32 {
        (self.window.min + self.fraction(x) * self.window.span()).min(self.duration)
    }

    fn x(self, time: f32) -> f32 {
        let fraction = (time.clamp(0.0, self.duration) - self.window.min)
            / self.window.span().max(f32::EPSILON);
        self.span.min + fraction * self.span.span()
    }

    fn seconds_for_points(self, points: f32) -> f32 {
        points * self.window.span() / self.span.span().max(1.0)
    }

    fn intersects(self, start: f32, end: f32) -> bool {
        start <= self.window.max && end >= self.window.min
    }

    fn ticks(self, step: f32) -> impl Iterator<Item = f32> {
        let first = ((self.window.min / step) - 1e-3).ceil() as usize;
        let last = ((self.window.max / step) + 1e-3).floor() as usize;
        (first..=last).map(move |index| index as f32 * step)
    }
}

/// Seconds between labelled ticks: the finest step that leaves `spacing`
/// points between labels.
fn tick_step(duration: f32, width: f32, spacing: f32) -> f32 {
    let per_second = width / duration.max(f32::EPSILON);
    STEPS
        .into_iter()
        .find(|step| step * per_second >= spacing)
        .unwrap_or(STEPS[STEPS.len() - 1])
}

/// The mark in a row nearest `x`, within `hit` points, and the part held.
fn mark_at(
    timeline: &Timeline,
    row: Row,
    x: f32,
    axis: TimeAxis,
    hit: f32,
) -> Option<(usize, Part)> {
    let mut best: Option<(f32, usize, Part)> = None;
    for index in 0..mark_count(timeline, row) {
        let (start, end) = Mark { row, index }.span(timeline);
        if !axis.intersects(start, end) {
            continue;
        }
        let (left, right) = (axis.x(start), axis.x(end));
        let found = if start == end {
            let distance = (x - left).abs();
            (distance <= hit).then_some((distance, Part::Whole))
        } else {
            // A narrow bar gives each end a third of its width.
            let edge = hit.min((right - left) / 3.0);
            let (to_start, to_end) = ((x - left).abs(), (x - right).abs());
            if x > left + edge && x < right - edge {
                Some((0.0, Part::Whole))
            } else if to_start <= to_end {
                (to_start <= hit).then_some((to_start, Part::Start))
            } else {
                (to_end <= hit).then_some((to_end, Part::End))
            }
        };
        if let Some((distance, part)) = found {
            if best.is_none_or(|(nearest, _, _)| distance < nearest) {
                best = Some((distance, index, part));
            }
        }
    }
    best.map(|(_, index, part)| (index, part))
}

/// A key's time moved to `time`, kept in the timeline and strictly between
/// its neighbours. A key with no room keeps `original`.
pub(super) fn clamp_key(
    time: f32,
    previous: Option<f32>,
    next: Option<f32>,
    duration: f32,
    original: f32,
) -> f32 {
    let low = previous.map_or(0.0, |time| time + KEY_GAP);
    let high = next.map_or(duration, |time| time - KEY_GAP).min(duration);
    if low > high {
        original
    } else {
        time.clamp(low, high)
    }
}

/// Where a mark lands when its `part` moves `delta` seconds from `original`,
/// rounded to `step` when it is above zero.
fn moved(
    timeline: &Timeline,
    mark: Mark,
    part: Part,
    original: (f32, f32),
    delta: f32,
    step: f32,
) -> (f32, f32) {
    let duration = timeline.duration;
    let round = |time: f32| {
        if step > 0.0 {
            (time / step).round() * step
        } else {
            time
        }
    };
    let (start, end) = original;
    match mark.row {
        Row::Track(track) => {
            let keys = &timeline.tracks[track].keys;
            let time = clamp_key(
                round(start + delta),
                mark.index.checked_sub(1).map(|index| keys[index].time),
                keys.get(mark.index + 1).map(|key| key.time),
                duration,
                start,
            );
            (time, time)
        }
        Row::Property(track) => {
            let keys = &timeline.property_tracks[track].keys;
            let time = clamp_key(
                round(start + delta),
                mark.index.checked_sub(1).map(|index| keys[index].time),
                keys.get(mark.index + 1).map(|key| key.time),
                duration,
                start,
            );
            (time, time)
        }
        Row::List(list) if list.ranged(timeline, mark.index) => {
            let (least, earliest) = list.trim_limits(timeline, mark.index);
            match part {
                Part::Whole => {
                    let length = end - start;
                    let moved = round(start + delta).clamp(0.0, (duration - length).max(0.0));
                    (moved, (moved + length).min(duration))
                }
                Part::Start => {
                    let latest = keep_apart(end - least, end, least, true);
                    (round(start + delta).min(latest).max(earliest.max(0.0)), end)
                }
                Part::End => {
                    let soonest = keep_apart(start, start + least, least, false);
                    (start, round(end + delta).max(soonest).min(duration))
                }
            }
        }
        Row::List(_) => {
            let time = round(start + delta).clamp(0.0, duration);
            (time, time)
        }
    }
}

/// The nearest mark strictly before or after `time`, and its time.
fn adjacent_mark(timeline: &Timeline, time: f32, forward: bool) -> Option<(f32, Mark)> {
    let mut best: Option<(f32, Mark)> = None;
    for number in 0..row_count(timeline) {
        let row = row(timeline, number);
        for index in 0..mark_count(timeline, row) {
            let mark = Mark { row, index };
            let (start, end) = mark.span(timeline);
            for at in [start, end] {
                let beyond = if forward {
                    at > time + KEY_GAP / 2.0
                } else {
                    at < time - KEY_GAP / 2.0
                };
                let closer = best.is_none_or(
                    |(nearest, _)| {
                        if forward {
                            at < nearest
                        } else {
                            at > nearest
                        }
                    },
                );
                if beyond && closer {
                    best = Some((at, mark));
                }
            }
        }
    }
    best
}

/// The same mark navigation used by the dock's transport.
pub(in crate::scene_editor) fn adjacent_timeline_time(
    timeline: &Timeline,
    time: f32,
    forward: bool,
) -> Option<f32> {
    adjacent_mark(timeline, time, forward).map(|(time, _)| time)
}

/// What the pointer holds while dragging.
#[derive(Clone, Copy, Debug)]
enum Grab {
    Playhead,
    Pan {
        window: egui::Rangef,
    },
    Mark {
        mark: Mark,
        part: Part,
        original: (f32, f32),
        value: (f32, f32),
    },
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    sheet: egui::Id,
    grab: Grab,
    /// Where the press began.
    origin: f32,
    /// Escape cancelled it; the release writes nothing.
    cancelled: bool,
    frame: u64,
}

fn drag_id() -> egui::Id {
    egui::Id::unique("timeline-sheet-drag")
}

/// A mark is being dragged: Escape belongs to the sheet.
pub(in crate::scene_editor) fn drag_active(ctx: &egui::Context) -> bool {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|data| data.get_temp::<Drag>(drag_id()))
        .is_some_and(|drag| {
            !drag.cancelled
                && matches!(drag.grab, Grab::Mark { .. })
                && frame.saturating_sub(drag.frame) <= 1
        })
}

/// Take one press of `key` whose Alt and Ctrl match exactly.
fn take_key(ui: &egui::Ui, key: egui::Key, alt: bool, ctrl: bool) -> bool {
    ui.input_mut(|input| {
        let before = input.events.len();
        input.events.retain(|event| {
            !matches!(event, egui::Event::Key { key: pressed, pressed: true, modifiers, .. }
                if *pressed == key
                    && modifiers.alt == alt
                    && (modifiers.ctrl || modifiers.command) == ctrl)
        });
        input.events.len() != before
    })
}

/// Draw the sheet and handle it. Returns a preview seek, and the sheet's
/// rectangle so the preview can scroll it into view.
pub(super) fn sheet(
    ui: &mut egui::Ui,
    component_id: &str,
    timeline: &mut Timeline,
    objects: &[ObjectNode],
    playhead: Option<f32>,
    enabled: bool,
) -> (Option<PreviewEdit>, egui::Rect) {
    let access = TimelineSheetAccess {
        seek: enabled,
        edit: true,
    };
    let (edit, rect, _) =
        sheet_with_view(ui, component_id, timeline, objects, playhead, access, None);
    (edit, rect)
}

/// The sheet of a Timeline whose keys are not edited here, such as a
/// Timeline file's: it scrubs, and drags change nothing.
pub(super) fn read_only_sheet(
    ui: &mut egui::Ui,
    component_id: &str,
    timeline: &mut Timeline,
    objects: &[ObjectNode],
    playhead: Option<f32>,
    enabled: bool,
) -> (Option<PreviewEdit>, egui::Rect) {
    let access = TimelineSheetAccess {
        seek: enabled,
        edit: false,
    };
    let (edit, rect, _) =
        sheet_with_view(ui, component_id, timeline, objects, playhead, access, None);
    (edit, rect)
}

fn sheet_id(component_id: &str, docked: bool) -> egui::Id {
    let scope = if docked {
        "docked-timeline-sheet"
    } else {
        "timeline-sheet"
    };
    egui::Id::unique((scope, component_id))
}

pub(in crate::scene_editor) fn docked_timeline_has_focus(
    ctx: &egui::Context,
    component_id: &str,
) -> bool {
    ctx.memory(|memory| memory.has_focus(sheet_id(component_id, true)))
}

pub(in crate::scene_editor) struct TimelineSheetAccess {
    pub seek: bool,
    pub edit: bool,
}

pub(in crate::scene_editor) fn docked_timeline_sheet(
    ui: &mut egui::Ui,
    component_id: &str,
    timeline: &mut Timeline,
    objects: &[ObjectNode],
    playhead: Option<f32>,
    access: TimelineSheetAccess,
    viewport: &mut TimelineSheetViewport,
) -> (Option<PreviewEdit>, egui::Rect, bool) {
    sheet_with_view(
        ui,
        component_id,
        timeline,
        objects,
        playhead,
        access,
        Some(viewport),
    )
}

fn sheet_with_view(
    ui: &mut egui::Ui,
    component_id: &str,
    timeline: &mut Timeline,
    objects: &[ObjectNode],
    playhead: Option<f32>,
    access: TimelineSheetAccess,
    mut viewport: Option<&mut TimelineSheetViewport>,
) -> (Option<PreviewEdit>, egui::Rect, bool) {
    let docked = viewport.is_some();
    let TimelineSheetAccess {
        seek: enabled,
        edit: edit_marks,
    } = access;
    let id = sheet_id(component_id, docked);
    let rows = row_count(timeline);
    let width = ui.available_width().max(0.0);
    let available_height = ui.available_height().max(0.0);
    let shown = if docked && available_height.is_finite() {
        rows.min(((available_height / ROW_HEIGHT).floor() as usize).saturating_sub(1))
    } else {
        rows.min(VISIBLE_ROWS)
    };
    let label_width = if docked {
        ui_kit::label_column(ui).min(width * 0.45)
    } else {
        ui_kit::label_column(ui)
    };
    let height = ROW_HEIGHT * (shown + 1) as f32;
    let height = if docked {
        height.min(available_height)
    } else {
        height
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let scrolls = shown != 0 && rows > shown;
    let bar = if scrolls { SPACE_S } else { 0.0 };
    let right = (rect.right() - bar).max(rect.left() + label_width + 1.0);
    let right = if docked {
        right.min(rect.right())
    } else {
        right
    };
    let ruler = egui::Rect::from_min_max(
        egui::pos2(rect.left() + label_width, rect.top()),
        egui::pos2(right, (rect.top() + ROW_HEIGHT).min(rect.bottom())),
    );
    let lanes = egui::Rect::from_min_max(
        egui::pos2(rect.left(), ruler.bottom()),
        egui::pos2(right, rect.bottom()),
    );
    let inset = SPACE_S.min((ruler.width() - 1.0).max(0.0) / 2.0);
    let span = egui::Rangef::new(ruler.left() + inset, ruler.right() - inset);
    let duration = timeline.duration.max(0.0);
    let mut axis = TimeAxis::new(duration, span, viewport.as_deref());
    let plot = egui::Rect::from_min_max(ruler.left_top(), lanes.right_bottom());
    #[cfg(test)]
    ui.data_mut(|data| data.insert_temp(id.with("test-geometry"), (ruler, lanes, span)));

    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    let frame = ui.ctx().cumulative_frame_nr();
    let selected_id = id.with("selected");
    let mut selected = ui
        .data(|data| data.get_temp::<Mark>(selected_id))
        .filter(|mark| mark.exists(timeline));
    let mut drag = ui
        .data(|data| data.get_temp::<Drag>(drag_id()))
        .filter(|drag| drag.sheet == id);
    let mut seek: Option<(f32, bool)> = None;

    let plot_hover = response.hover_pos().filter(|pos| plot.contains(*pos));
    // The plot wheel operates on time in the dock. Scroll on row labels to
    // move vertically, as in the Inspector sheet.
    if let (Some(viewport), Some(pointer)) = (viewport.as_deref_mut(), plot_hover) {
        if drag.is_none() {
            let wheel = ui.input(|input| input.smooth_scroll_delta);
            if wheel.x.is_finite() && wheel.x != 0.0 {
                viewport.set(
                    duration,
                    axis.window.min - axis.seconds_for_points(wheel.x),
                    axis.window.span(),
                );
                axis = TimeAxis::new(duration, span, Some(viewport));
                ui.input_mut(|input| input.smooth_scroll_delta.x = 0.0);
            }
            if wheel.y.is_finite() && wheel.y != 0.0 {
                viewport.zoom(axis, pointer.x, wheel.y / 120.0);
                axis = TimeAxis::new(duration, span, Some(viewport));
                ui.input_mut(|input| input.smooth_scroll_delta.y = 0.0);
            }
        }
    }

    // Scrolling rows, by wheel or by the bar at the right.
    let scroll_id = id.with("scroll");
    let max_scroll = rows.saturating_sub(shown) as f32 * ROW_HEIGHT;
    let mut scroll = ui
        .data(|data| data.get_temp::<f32>(scroll_id))
        .unwrap_or(0.0)
        .clamp(0.0, max_scroll);
    let bar_rect = egui::Rect::from_min_max(egui::pos2(right, lanes.top()), rect.right_bottom());
    if scrolls {
        let wheel = ui.input(|input| input.smooth_scroll_delta.y);
        if response.hovered() && (!docked || plot_hover.is_none()) && wheel != 0.0 {
            let next = (scroll - wheel).clamp(0.0, max_scroll);
            if next != scroll {
                scroll = next;
                ui.input_mut(|input| input.smooth_scroll_delta.y = 0.0);
            }
        }
        let thumb = ui.interact(bar_rect, id.with("scroll-bar"), egui::Sense::DRAG);
        if thumb.dragged() {
            scroll =
                (scroll + thumb.drag_delta().y * rows as f32 / shown as f32).clamp(0.0, max_scroll);
        }
    }
    let row_at = |y: f32, scroll: f32| {
        let number = ((y - lanes.top() + scroll) / ROW_HEIGHT).floor();
        (number >= 0.0 && (number as usize) < rows).then_some(number as usize)
    };
    let in_lanes = |pos: egui::Pos2| lanes.contains(pos) && pos.x >= ruler.left();

    // Escape cancels a mark drag before anything else sees it.
    if let Some(held) = drag
        .as_mut()
        .filter(|held| !held.cancelled && matches!(held.grab, Grab::Mark { .. }))
    {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            held.cancelled = true;
        }
    }
    let press = ui.input(|input| input.pointer.press_origin());
    // A press in the ruler moves the playhead at once.
    if enabled
        && response.is_pointer_button_down_on()
        && ui.input(|input| input.pointer.primary_pressed())
    {
        if let Some(pos) = press.filter(|pos| ruler.contains(*pos)) {
            seek = Some((axis.time(pos.x), true));
        }
    }
    let pan_started = docked && response.drag_started_by(egui::PointerButton::Middle);
    if pan_started || response.drag_started_by(egui::PointerButton::Primary) {
        response.request_focus();
        drag = press.and_then(|pos| {
            let grab = if pan_started {
                plot.contains(pos).then_some(Grab::Pan {
                    window: axis.window,
                })?
            } else if ruler.contains(pos) {
                enabled.then_some(Grab::Playhead)?
            } else if edit_marks && in_lanes(pos) {
                let row = row(timeline, row_at(pos.y, scroll)?);
                let (index, part) = mark_at(timeline, row, pos.x, axis, HIT)?;
                let mark = Mark { row, index };
                selected = Some(mark);
                let original = mark.span(timeline);
                Grab::Mark {
                    mark,
                    part,
                    original,
                    value: original,
                }
            } else {
                return None;
            };
            Some(Drag {
                sheet: id,
                grab,
                origin: pos.x,
                cancelled: false,
                frame,
            })
        });
    }
    if let Some(held) = drag.as_mut() {
        if let Some(pointer) = response
            .interact_pointer_pos()
            .filter(|_| response.dragged())
        {
            match &mut held.grab {
                Grab::Playhead if enabled => seek = Some((axis.time(pointer.x), true)),
                Grab::Playhead => {}
                Grab::Pan { window } => {
                    let viewport = viewport.as_deref_mut().expect("only the dock can pan");
                    let moved = (pointer.x - held.origin) * window.span() / span.span().max(1.0);
                    viewport.set(duration, window.min - moved, window.span());
                    axis = TimeAxis::new(duration, span, Some(viewport));
                    response.ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                Grab::Mark {
                    mark,
                    part,
                    original,
                    value,
                } if edit_marks && !held.cancelled => {
                    let moved_by = pointer.x - held.origin;
                    *value = if moved_by.abs() < 0.5 {
                        *original
                    } else {
                        let delta = axis.seconds_for_points(moved_by);
                        moved(timeline, *mark, *part, *original, delta, DRAG_STEP)
                    };
                }
                Grab::Mark { .. } => {}
            }
            held.frame = frame;
        }
    }
    // The release writes the draft once.
    if response.drag_stopped() {
        if let Some(Drag {
            grab:
                Grab::Mark {
                    mark,
                    original,
                    value,
                    ..
                },
            cancelled: false,
            ..
        }) = drag
        {
            if edit_marks && value != original {
                mark.set(timeline, value);
                component_field::note(ui, mark.move_label());
            }
        }
        drag = None;
    } else if !response.dragged() {
        drag = None;
    }
    if response.clicked() {
        response.request_focus();
        if let Some(pos) = response.interact_pointer_pos().filter(|pos| in_lanes(*pos)) {
            selected = row_at(pos.y, scroll).and_then(|number| {
                let row = row(timeline, number);
                mark_at(timeline, row, pos.x, axis, HIT).map(|(index, _)| Mark { row, index })
            });
        }
    }

    // Keyboard, only while the sheet has focus.
    let mut reveal = None;
    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        if let Some(mark) = selected.filter(|_| edit_marks) {
            let back = take_key(ui, egui::Key::ArrowLeft, true, false);
            let ahead = take_key(ui, egui::Key::ArrowRight, true, false);
            if back || ahead {
                let original = mark.span(timeline);
                let delta = if back { -FRAME } else { FRAME };
                let nudged = moved(timeline, mark, Part::Whole, original, delta, 0.0);
                if nudged != original {
                    mark.set(timeline, nudged);
                    component_field::note(ui, mark.move_label());
                }
            }
            if take_key(ui, egui::Key::Delete, false, false) && mark.remove(timeline) {
                component_field::note(ui, mark.delete_label());
                selected = None;
            }
        }
        if enabled {
            let current = playhead.unwrap_or(0.0);
            for (key, forward) in [(egui::Key::ArrowLeft, false), (egui::Key::ArrowRight, true)] {
                if take_key(ui, key, false, true) || (docked && take_key(ui, key, false, false)) {
                    if let Some((time, mark)) = adjacent_mark(timeline, current, forward) {
                        seek = Some((time, false));
                        selected = Some(mark);
                        reveal = Some(row_number(timeline, mark.row));
                    }
                } else if !docked && take_key(ui, key, false, false) {
                    let step = if forward { FRAME } else { -FRAME };
                    seek = Some(((current + step).clamp(0.0, duration), false));
                }
            }
        }
    }
    if let Some(number) = reveal {
        let top = number as f32 * ROW_HEIGHT;
        scroll = scroll
            .min(top)
            .max(top + ROW_HEIGHT - shown as f32 * ROW_HEIGHT)
            .clamp(0.0, max_scroll);
    }
    if let (Some(viewport), Some((time, false))) = (viewport, seek) {
        viewport.reveal(duration, time);
        axis = TimeAxis::new(duration, span, Some(viewport));
    }
    ui.data_mut(|data| {
        data.insert_temp(scroll_id, scroll);
        match selected {
            Some(mark) => {
                data.insert_temp(selected_id, mark);
            }
            None => data.remove::<Mark>(selected_id),
        }
        if let Some(held) = drag {
            data.insert_temp(drag_id(), held);
        } else if data
            .get_temp::<Drag>(drag_id())
            .is_some_and(|held| held.sheet == id)
        {
            data.remove::<Drag>(drag_id());
        }
    });

    // The playhead snaps to frames when placed by the pointer.
    let seek = seek.map(|(time, pointer)| {
        let time = if pointer {
            ((time / FRAME).round() * FRAME).min(duration)
        } else {
            time
        };
        time.clamp(0.0, duration)
    });
    let shown_playhead = seek.or(playhead);
    let edit = seek
        .filter(|time| playhead != Some(*time))
        .map(|time| PreviewEdit::Seek(component_id.into(), f64::from(time)));

    if ui.is_rect_visible(rect) {
        let held = drag.and_then(|held| match held.grab {
            Grab::Mark { mark, value, .. } if !held.cancelled => Some((mark, value)),
            _ => None,
        });
        paint(
            ui,
            &response,
            Layout {
                rect,
                ruler,
                lanes,
                bar: scrolls.then_some(bar_rect),
                axis,
                label_width,
                scroll,
                max_scroll,
            },
            timeline,
            objects,
            shown_playhead,
            selected,
            held,
        );
    }
    tooltip(
        &response,
        ruler,
        lanes,
        label_width,
        axis,
        scroll,
        docked,
        timeline,
        objects,
    );
    response.widget_info(|| {
        egui::WidgetInfo::slider(
            response.enabled(),
            f64::from(shown_playhead.unwrap_or(0.0)),
            Text::TimelineSheet.plain(),
        )
    });
    (edit, rect, response.has_focus())
}

#[derive(Clone, Copy)]
struct Layout {
    rect: egui::Rect,
    ruler: egui::Rect,
    lanes: egui::Rect,
    bar: Option<egui::Rect>,
    axis: TimeAxis,
    label_width: f32,
    scroll: f32,
    max_scroll: f32,
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &egui::Ui,
    response: &egui::Response,
    layout: Layout,
    timeline: &Timeline,
    objects: &[ObjectNode],
    playhead: Option<f32>,
    selected: Option<Mark>,
    held: Option<(Mark, (f32, f32))>,
) {
    let Layout {
        rect,
        ruler,
        lanes,
        bar,
        axis,
        label_width,
        scroll,
        max_scroll,
    } = layout;
    let palette = ui_kit::colors(ui);
    let painter = ui.painter_at(rect);
    let thin = egui::Stroke::new(1.0, palette.divider);
    let track_area =
        egui::Rect::from_min_max(egui::pos2(ruler.left(), lanes.top()), lanes.right_bottom());
    painter.rect_filled(ruler, 0, palette.raised);
    painter.rect_filled(track_area, 0, palette.field);

    // Ruler: labelled ticks, and finer ones where there is room.
    let step = tick_step(axis.window.span(), axis.span.span(), TICK_SPACING);
    let per_second = axis.span.span() / axis.window.span().max(f32::EPSILON);
    let minor = [5.0, 2.0]
        .into_iter()
        .map(|parts| step / parts)
        .find(|minor| minor * per_second >= SPACE_S);
    let tick = egui::Stroke::new(1.0, palette.secondary);
    if let Some(minor) = minor {
        for time in axis.ticks(minor) {
            let x = axis.x(time);
            painter.vline(x, ruler.bottom() - SPACE_XS..=ruler.bottom(), thin);
        }
    }
    let decimals = if step >= 1.0 {
        0
    } else if step >= 0.1 {
        1
    } else {
        2
    };
    let font = egui::FontId::proportional(TEXT_SMALL);
    for time in axis.ticks(step) {
        let x = axis.x(time);
        painter.vline(x, ruler.bottom() - SPACE_S..=ruler.bottom(), tick);
        let galley = painter.layout_no_wrap(
            format!("{time:.decimals$}"),
            font.clone(),
            palette.secondary,
        );
        let left = x + SPACE_XS / 2.0;
        if left + galley.size().x <= ruler.right() {
            painter.galley(egui::pos2(left, ruler.top()), galley, palette.secondary);
        }
    }
    painter.hline(rect.x_range(), ruler.bottom(), thin);

    // Rows, from the first one scrolled into view.
    let rows = row_count(timeline);
    let first = (scroll / ROW_HEIGHT).floor() as usize;
    let last = (((scroll + lanes.height()) / ROW_HEIGHT).ceil() as usize).min(rows);
    let lane_painter = painter.with_clip_rect(lanes.intersect(painter.clip_rect()));
    let mark_painter = lane_painter.with_clip_rect(track_area.intersect(lane_painter.clip_rect()));
    let mark_size = (ROW_HEIGHT * 0.22).min(SPACE_S);
    for number in first..last {
        let row = row(timeline, number);
        let top = lanes.top() + number as f32 * ROW_HEIGHT - scroll;
        let middle = top + ROW_HEIGHT / 2.0;
        lane_painter.hline(lanes.x_range(), top + ROW_HEIGHT, thin);
        let name = row_name(timeline, row, objects);
        // The value at the Playhead, at the right of the name.
        let mut name_width = label_width - SPACE_S;
        if let Some(value) = playhead.and_then(|time| row_value(timeline, row, objects, time)) {
            let value = egui::WidgetText::from(value).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                (label_width / 2.0).max(1.0),
                egui::TextStyle::Small,
            );
            let at = egui::pos2(
                rect.left() + label_width - SPACE_S - value.size().x,
                middle - value.size().y / 2.0,
            );
            name_width -= value.size().x + SPACE_S;
            lane_painter.galley(at, value, palette.secondary);
        }
        let galley = egui::WidgetText::from(name).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            name_width.max(1.0),
            egui::TextStyle::Body,
        );
        let at = egui::pos2(rect.left(), middle - galley.size().y / 2.0);
        lane_painter.galley(at, galley, palette.text);
        for index in 0..mark_count(timeline, row) {
            let mark = Mark { row, index };
            let (start, end) = match held {
                Some((dragged, value)) if dragged == mark => value,
                _ => mark.span(timeline),
            };
            if !axis.intersects(start, end) {
                continue;
            }
            let chosen = selected == Some(mark);
            let left = axis.x(start);
            if start == end {
                let fill = if chosen {
                    palette.accent
                } else {
                    palette.secondary
                };
                let points = vec![
                    egui::pos2(left, middle - mark_size),
                    egui::pos2(left + mark_size, middle),
                    egui::pos2(left, middle + mark_size),
                    egui::pos2(left - mark_size, middle),
                ];
                mark_painter.add(egui::Shape::convex_polygon(
                    points,
                    fill,
                    egui::Stroke::new(1.0, palette.field),
                ));
            } else {
                let right = axis.x(end);
                // A clip bar is tall enough to carry its name.
                let half = if matches!(
                    row,
                    Row::List(
                        List::Audio | List::Clips | List::Fades | List::Effects | List::Timelines
                    )
                ) {
                    ROW_HEIGHT * 0.35
                } else {
                    mark_size
                };
                let body = egui::Rect::from_min_max(
                    egui::pos2(left, middle - half),
                    egui::pos2(right.max(left + 1.0), middle + half),
                );
                let edge = if chosen {
                    egui::Stroke::new(FOCUS_RING, palette.accent)
                } else {
                    egui::Stroke::new(1.0, palette.secondary)
                };
                mark_painter.rect(
                    body,
                    RADIUS_CONTROL,
                    palette.selection,
                    edge,
                    egui::StrokeKind::Inside,
                );
                // A sound or a clip bar names what it plays where it fits.
                if let Row::List(
                    list @ (List::Audio
                    | List::Clips
                    | List::Fades
                    | List::Effects
                    | List::Timelines),
                ) = row
                {
                    let room = body.width() - 2.0 * SPACE_XS;
                    if room >= 2.0 * TEXT_SMALL {
                        let galley = egui::WidgetText::from(
                            egui::RichText::new(list.name(timeline, index, objects))
                                .size(TEXT_SMALL),
                        )
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            room,
                            egui::TextStyle::Small,
                        );
                        let at = egui::pos2(body.left() + SPACE_XS, middle - galley.size().y / 2.0);
                        mark_painter
                            .with_clip_rect(body.intersect(mark_painter.clip_rect()))
                            .galley(at, galley, palette.text);
                    }
                }
            }
        }
    }

    if let Some(time) = playhead.filter(|time| axis.window.contains(*time)) {
        let x = axis.x(time);
        let line = egui::Stroke::new(FOCUS_RING, palette.accent);
        painter.vline(x, ruler.top()..=lanes.bottom(), line);
        let head = SPACE_XS + 1.0;
        painter.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(x - head, ruler.top()),
                egui::pos2(x + head, ruler.top()),
                egui::pos2(x, ruler.top() + head * 1.5),
            ],
            palette.accent,
            egui::Stroke::NONE,
        ));
    }
    if let Some(bar) = bar {
        let height = (bar.height() * lanes.height() / (lanes.height() + max_scroll)).max(SPACE_S);
        let top = bar.top() + (bar.height() - height) * scroll / max_scroll.max(1.0);
        let thumb = egui::Rect::from_min_size(
            egui::pos2(bar.left() + 2.0, top),
            egui::vec2((bar.width() - 4.0).max(0.0), height),
        );
        painter.rect_filled(thumb, RADIUS_CONTROL, palette.control_border);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            RADIUS_CONTROL,
            ui.visuals().selection.stroke,
            egui::StrokeKind::Outside,
        );
    }
}

/// Hover text: a row's full name, a mark's name and time, or how to use the
/// sheet.
#[allow(clippy::too_many_arguments)]
fn tooltip(
    response: &egui::Response,
    ruler: egui::Rect,
    lanes: egui::Rect,
    label_width: f32,
    axis: TimeAxis,
    scroll: f32,
    docked: bool,
    timeline: &Timeline,
    objects: &[ObjectNode],
) {
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let mark = || {
        let number = ((pointer.y - lanes.top() + scroll) / ROW_HEIGHT).floor();
        if !lanes.contains(pointer) || number < 0.0 || number as usize >= row_count(timeline) {
            return None;
        }
        let row = row(timeline, number as usize);
        if pointer.x < lanes.left() + label_width {
            return Some(row_name(timeline, row, objects));
        }
        mark_at(timeline, row, pointer.x, axis, HIT)
            .map(|(index, _)| Mark { row, index }.describe(timeline, objects))
    };
    if let Some(text) = mark() {
        if pointer.x >= ruler.left() {
            response
                .ctx
                .set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        response.clone().on_hover_text(text);
    } else {
        let keys = if docked {
            Text::TimelineDockSheetKeys
        } else {
            Text::TimelineSheetKeys
        };
        let mut tips = vec![
            Text::TimelineSheetTip.plain(),
            keys.plain(),
            Text::TimelineSheetMarkKeys.plain(),
        ];
        if docked {
            tips.push(Text::TimelineSheetViewTip.plain());
        }
        response.clone().on_hover_text(tips.join("\n"));
    }
}

#[cfg(test)]
#[path = "component_timeline_sheet_tests.rs"]
mod tests;
