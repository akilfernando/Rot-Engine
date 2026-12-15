//! The Timeline pane's Curves view, as Unity's Timeline Curves view and
//! Unreal's Curve Editor: one track's values over time, a line per channel
//! drawn with the same sample function Play uses. Keys are points: drag one
//! up or down to change that channel's value at the key, or sideways to
//! retime the key. A Curve stretch shows its two handles on the selected
//! line; dragging one reshapes the stretch. A drag keeps its draft in egui
//! memory and writes it on release, so one drag is one Undo step; Escape
//! cancels it.
use super::curve::clamp_handle;
use super::name_of;
use super::sheet::{clamp_key, TimelineSheetAccess};
use crate::scene_editor::component_field;
use crate::scene_editor::component_workspace::component_animation_preview::PreviewEdit;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::timeline::{Timeline, TimelineEase};
use rot_scene::timeline_property::{FieldKind, KeyableField, TimelineValue};
use ui_kit::tokens::{SPACE_S, SPACE_XS, TEXT_SMALL};

/// How near the pointer must be to a point or handle to grab it.
const HIT: f32 = 6.0;
const POINT_RADIUS: f32 = 3.5;
/// Least height of the plot.
const PLOT_HEIGHT: f32 = 160.0;
/// The pointer moves this far before a point drag picks time or value.
const LOCK: f32 = 3.0;
/// Dragged times land on hundredths of a second.
const TIME_STEP: f32 = 0.01;
/// Most channels a track has: position, rotation and scale X, Y, Z.
const MAX_CHANNELS: usize = 9;

/// The track the view plots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CurveTrack {
    Transform(usize),
    Property(usize),
}

/// What the view remembers for a Timeline between frames.
#[derive(Clone, Copy, Debug)]
struct State {
    track: CurveTrack,
    /// Channels hidden by clicking their names.
    hidden: [bool; MAX_CHANNELS],
    /// The line whose handles show: the channel last grabbed.
    selected: usize,
}

/// What a press grabbed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// A key's point on a channel's line.
    Point { key: usize, channel: usize },
    /// Handle 0 or 1 of the curve from `key` to the next.
    Handle { key: usize, handle: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lock {
    Time,
    Value,
}

#[derive(Clone)]
struct Drag {
    grab: Grab,
    baseline: Box<Timeline>,
    draft: Box<Timeline>,
    bounds: Bounds,
    origin: egui::Pos2,
    lock: Option<Lock>,
    cancelled: bool,
}

/// The time and value ranges the plot shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene_editor) struct Bounds {
    pub time: (f32, f32),
    pub value: (f32, f32),
}

impl Bounds {
    pub(in crate::scene_editor) fn point(
        &self,
        rect: egui::Rect,
        time: f32,
        value: f32,
    ) -> egui::Pos2 {
        let x = (time - self.time.0) / (self.time.1 - self.time.0).max(1e-6);
        let y = (value - self.value.0) / (self.value.1 - self.value.0).max(1e-6);
        egui::pos2(
            rect.left() + x * rect.width(),
            rect.bottom() - y * rect.height(),
        )
    }

    fn at(&self, rect: egui::Rect, pos: egui::Pos2) -> (f32, f32) {
        let x = (pos.x - rect.left()) / rect.width().max(1.0);
        let y = (rect.bottom() - pos.y) / rect.height().max(1.0);
        (
            self.time.0 + x * (self.time.1 - self.time.0),
            self.value.0 + y * (self.value.1 - self.value.0),
        )
    }
}

fn round(value: f32, step: f32) -> f32 {
    (value / step).round() * step
}

/// The channels of a track, by name.
fn channel_names(timeline: &Timeline, track: CurveTrack) -> Vec<Text> {
    match track {
        CurveTrack::Transform(_) => vec![
            Text::TimelineCurvesPositionX,
            Text::TimelineCurvesPositionY,
            Text::TimelineCurvesPositionZ,
            Text::TimelineCurvesRotationX,
            Text::TimelineCurvesRotationY,
            Text::TimelineCurvesRotationZ,
            Text::TimelineCurvesScaleX,
            Text::TimelineCurvesScaleY,
            Text::TimelineCurvesScaleZ,
        ],
        CurveTrack::Property(index) => {
            match timeline.property_tracks[index]
                .keys
                .first()
                .map(|k| &k.value)
            {
                Some(TimelineValue::Rgb(_)) => vec![
                    Text::TimelineCurvesRed,
                    Text::TimelineCurvesGreen,
                    Text::TimelineCurvesBlue,
                ],
                Some(TimelineValue::Rgba(_)) => vec![
                    Text::TimelineCurvesRed,
                    Text::TimelineCurvesGreen,
                    Text::TimelineCurvesBlue,
                    Text::TimelineCurvesAlpha,
                ],
                _ => vec![Text::TimelinePropertyValue],
            }
        }
    }
}

/// A transform channel's number as the Inspector shows it: rotation in
/// degrees.
fn transform_value(
    translation: [f32; 3],
    rotation: [f32; 3],
    scale: [f32; 3],
    channel: usize,
) -> f32 {
    match channel {
        0..=2 => translation[channel],
        3..=5 => rotation[channel - 3].to_degrees(),
        _ => scale[channel - 6],
    }
}

fn property_value(value: &TimelineValue, channel: usize) -> f32 {
    match value {
        TimelineValue::Number(number) => *number,
        TimelineValue::Toggle(on) => f32::from(u8::from(*on)),
        TimelineValue::Rgb(color) => color[channel.min(2)],
        TimelineValue::Rgba(color) => color[channel.min(3)],
    }
}

/// The field a property track keys: its catalog kind and range when the
/// scene resolves it, else read from the first key.
fn property_field(timeline: &Timeline, index: usize, objects: &[ObjectNode]) -> KeyableField {
    let track = &timeline.property_tracks[index];
    track.resolve_in(objects).map_or_else(
        |_| KeyableField {
            kind: match track.keys.first().map(|key| &key.value) {
                Some(TimelineValue::Toggle(_)) => FieldKind::Toggle,
                Some(TimelineValue::Rgb(_)) => FieldKind::Rgb,
                Some(TimelineValue::Rgba(_)) => FieldKind::Rgba,
                _ => FieldKind::Number,
            },
            range: None,
        },
        |resolved| resolved.field,
    )
}

/// Each key's time and channel value.
fn key_points(timeline: &Timeline, track: CurveTrack, channel: usize) -> Vec<(f32, f32)> {
    match track {
        CurveTrack::Transform(index) => timeline.tracks[index]
            .keys
            .iter()
            .map(|key| {
                let value = transform_value(key.translation, key.rotation, key.scale, channel);
                (key.time, value)
            })
            .collect(),
        CurveTrack::Property(index) => timeline.property_tracks[index]
            .keys
            .iter()
            .map(|key| (key.time, property_value(&key.value, channel)))
            .collect(),
    }
}

/// A channel's value at a time, from the track's own sample function.
fn sample(
    timeline: &Timeline,
    track: CurveTrack,
    field: Option<KeyableField>,
    channel: usize,
    time: f32,
) -> Option<f32> {
    match track {
        CurveTrack::Transform(index) => timeline.tracks[index]
            .sample(time)
            .map(|pose| transform_value(pose.translation, pose.rotation, pose.scale, channel)),
        CurveTrack::Property(index) => timeline.property_tracks[index]
            .sample(time, field?)
            .map(|value| property_value(&value, channel)),
    }
}

/// A key's ease and handles.
fn key_curve(
    timeline: &Timeline,
    track: CurveTrack,
    key: usize,
) -> (TimelineEase, Option<[f32; 4]>) {
    match track {
        CurveTrack::Transform(index) => {
            let key = &timeline.tracks[index].keys[key];
            (key.ease, key.curve)
        }
        CurveTrack::Property(index) => {
            let key = &timeline.property_tracks[index].keys[key];
            (key.ease, key.curve)
        }
    }
}

fn set_handles(timeline: &mut Timeline, track: CurveTrack, key: usize, handles: [f32; 4]) {
    match track {
        CurveTrack::Transform(index) => timeline.tracks[index].keys[key].curve = Some(handles),
        CurveTrack::Property(index) => {
            timeline.property_tracks[index].keys[key].curve = Some(handles);
        }
    }
}

fn set_value(timeline: &mut Timeline, track: CurveTrack, key: usize, channel: usize, value: f32) {
    match track {
        CurveTrack::Transform(index) => {
            let key = &mut timeline.tracks[index].keys[key];
            match channel {
                0..=2 => key.translation[channel] = value,
                3..=5 => key.rotation[channel - 3] = value.to_radians(),
                _ => key.scale[channel - 6] = value,
            }
        }
        CurveTrack::Property(index) => {
            let key = &mut timeline.property_tracks[index].keys[key];
            match &mut key.value {
                TimelineValue::Number(number) => *number = value,
                TimelineValue::Toggle(on) => *on = value >= 0.5,
                TimelineValue::Rgb(color) => color[channel.min(2)] = value,
                TimelineValue::Rgba(color) => color[channel.min(3)] = value,
            }
        }
    }
}

fn key_times(timeline: &Timeline, track: CurveTrack) -> Vec<f32> {
    match track {
        CurveTrack::Transform(index) => {
            timeline.tracks[index].keys.iter().map(|k| k.time).collect()
        }
        CurveTrack::Property(index) => timeline.property_tracks[index]
            .keys
            .iter()
            .map(|k| k.time)
            .collect(),
    }
}

fn set_time(timeline: &mut Timeline, track: CurveTrack, key: usize, time: f32) {
    match track {
        CurveTrack::Transform(index) => timeline.tracks[index].keys[key].time = time,
        CurveTrack::Property(index) => timeline.property_tracks[index].keys[key].time = time,
    }
}

/// The key a Curve stretch starts at, its two handles and its two ends, each
/// as (time, value).
type StretchHandles = (usize, [(f32, f32); 2], [(f32, f32); 2]);

/// A Curve stretch's two handles for one channel: from `key` to the next,
/// each handle at its share of the stretch's time and of the channel's
/// change, with the stretch's two ends. A channel that does not change uses
/// a change of one, so its handles can still be grabbed.
fn handle_points(
    timeline: &Timeline,
    track: CurveTrack,
    field: Option<KeyableField>,
    channel: usize,
) -> Vec<StretchHandles> {
    // Toggles and whole numbers always step, so their handles do nothing.
    if field.is_some_and(|field| matches!(field.kind, FieldKind::Toggle | FieldKind::Whole)) {
        return Vec::new();
    }
    let points = key_points(timeline, track, channel);
    (0..points.len().saturating_sub(1))
        .filter_map(|key| {
            let (TimelineEase::Curve, Some([x1, y1, x2, y2])) = key_curve(timeline, track, key)
            else {
                return None;
            };
            let ((t0, v0), (t1, v1)) = (points[key], points[key + 1]);
            let change = if (v1 - v0).abs() < 1e-6 { 1.0 } else { v1 - v0 };
            let handle = |x: f32, y: f32| (t0 + x * (t1 - t0), v0 + y * change);
            Some((
                key,
                [handle(x1, y1), handle(x2, y2)],
                [(t0, v0), (t1, v0 + change)],
            ))
        })
        .collect()
}

/// The ranges that fit the track's time and the visible lines and handles.
fn fit(
    timeline: &Timeline,
    track: CurveTrack,
    field: Option<KeyableField>,
    channels: usize,
    state: &State,
    samples: usize,
) -> Bounds {
    let duration = timeline.duration.max(0.01);
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    let mut include = |value: f32| {
        if value.is_finite() {
            low = low.min(value);
            high = high.max(value);
        }
    };
    for channel in (0..channels).filter(|channel| !state.hidden[*channel]) {
        for step in 0..=samples {
            let time = duration * step as f32 / samples as f32;
            if let Some(value) = sample(timeline, track, field, channel, time) {
                include(value);
            }
        }
        for (_, value) in key_points(timeline, track, channel) {
            include(value);
        }
    }
    if !state.hidden[state.selected.min(channels - 1)] {
        for (_, handles, _) in
            handle_points(timeline, track, field, state.selected.min(channels - 1))
        {
            for (_, value) in handles {
                include(value);
            }
        }
    }
    if low > high {
        (low, high) = (0.0, 1.0);
    }
    let pad = if high - low < 1e-6 {
        1.0
    } else {
        (high - low) * 0.1
    };
    Bounds {
        time: (0.0, duration),
        value: (low - pad, high + pad),
    }
}

fn channel_color(ui: &egui::Ui, track: CurveTrack, channel: usize, count: usize) -> egui::Color32 {
    let palette = ui_kit::colors(ui);
    match (track, count) {
        (CurveTrack::Property(_), 1) => palette.accent,
        (CurveTrack::Property(_), _) if channel == 3 => palette.secondary,
        _ => palette.axis[channel % 3],
    }
}

/// The track picker's name for a track.
fn track_name(timeline: &Timeline, track: CurveTrack, objects: &[ObjectNode]) -> String {
    match track {
        CurveTrack::Transform(index) => name_of(objects, &timeline.tracks[index].target).to_owned(),
        CurveTrack::Property(index) => {
            let track = &timeline.property_tracks[index];
            format!("{} · {}", name_of(objects, &track.target), track.field)
        }
    }
}

fn exists(timeline: &Timeline, track: CurveTrack) -> bool {
    match track {
        CurveTrack::Transform(index) => timeline
            .tracks
            .get(index)
            .is_some_and(|t| !t.keys.is_empty()),
        CurveTrack::Property(index) => timeline
            .property_tracks
            .get(index)
            .is_some_and(|t| !t.keys.is_empty()),
    }
}

pub(super) fn view_id(component_id: &str) -> egui::Id {
    egui::Id::unique(("timeline-curves", component_id))
}

/// Draw the view and handle it. Returns a preview seek.
pub(in crate::scene_editor) fn curves_view(
    ui: &mut egui::Ui,
    component_id: &str,
    timeline: &mut Timeline,
    objects: &[ObjectNode],
    playhead: Option<f32>,
    access: TimelineSheetAccess,
) -> Option<PreviewEdit> {
    let id = view_id(component_id);
    let tracks = (0..timeline.tracks.len())
        .map(CurveTrack::Transform)
        .chain((0..timeline.property_tracks.len()).map(CurveTrack::Property))
        .filter(|track| exists(timeline, *track))
        .collect::<Vec<_>>();
    let Some(first) = tracks.first().copied() else {
        ui.weak(Text::TimelineCurvesEmpty.plain());
        return None;
    };
    let mut state = ui
        .data(|data| data.get_temp::<State>(id))
        .filter(|state| tracks.contains(&state.track))
        .unwrap_or(State {
            track: first,
            hidden: [false; MAX_CHANNELS],
            selected: 0,
        });
    let mut drag = ui
        .data(|data| data.get_temp::<Drag>(id.with("drag")))
        .filter(|drag| *drag.baseline == *timeline);

    // The track and its channels; a name hides or shows its line.
    ui.horizontal_wrapped(|ui| {
        let salt = id.with("track");
        egui::ComboBox::from_id_salt(salt)
            .selected_text(track_name(timeline, state.track, objects))
            .show_ui(ui, |ui| {
                for track in &tracks {
                    if ui
                        .selectable_label(
                            state.track == *track,
                            track_name(timeline, *track, objects),
                        )
                        .clicked()
                    {
                        if state.track != *track {
                            state = State {
                                track: *track,
                                hidden: [false; MAX_CHANNELS],
                                selected: 0,
                            };
                            drag = None;
                        }
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(Text::TimelineCurvesTrackHelp.plain());
        let names = channel_names(timeline, state.track);
        let count = names.len();
        for (channel, name) in names.into_iter().enumerate() {
            let shown = !state.hidden[channel];
            let color = channel_color(ui, state.track, channel, count);
            // A shown line's name is in its colour; a hidden one's is dim
            // and struck through.
            let text = egui::RichText::new(name.plain());
            let text = if shown {
                text.color(color)
            } else {
                text.color(ui_kit::colors(ui).secondary).strikethrough()
            };
            let response = ui
                .add(egui::Button::new(text).frame(false))
                .on_hover_text(Text::TimelineCurvesChannelHelp.plain());
            #[cfg(test)]
            ui.data_mut(|data| data.insert_temp(id.with(("test-channel", channel)), response.id));
            if response.clicked() {
                state.hidden[channel] = shown;
            }
        }
    });

    let track = state.track;
    let names = channel_names(timeline, track);
    let channels = names.len();
    state.selected = state.selected.min(channels - 1);
    // A hidden line hands the selection to the first shown one.
    if state.hidden[state.selected] {
        if let Some(shown) = (0..channels).find(|channel| !state.hidden[*channel]) {
            state.selected = shown;
        }
    }
    let field = match track {
        CurveTrack::Property(index) => Some(property_field(timeline, index, objects)),
        CurveTrack::Transform(_) => None,
    };
    let height = ui.available_height().max(PLOT_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(1.0), height),
        egui::Sense::hover(),
    );
    let response = ui.interact(rect, id.with("plot"), egui::Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Canvas,
            ui.is_enabled(),
            Text::TimelineCurves.plain(),
        )
    });
    let response = response.on_hover_text(Text::TimelineCurvesHelp.plain());
    let inner = rect.shrink2(egui::vec2(SPACE_S + POINT_RADIUS, SPACE_S + POINT_RADIUS));
    let samples = ((inner.width() / 2.0).ceil() as usize).clamp(2, 2048);
    let bounds = drag.as_ref().map_or_else(
        || fit(timeline, track, field, channels, &state, samples),
        |held| held.bounds,
    );
    #[cfg(test)]
    ui.data_mut(|data| data.insert_temp(id.with("test-geometry"), (inner, bounds)));

    // Escape cancels a drag before anything else sees it.
    if let Some(held) = drag.as_mut().filter(|held| !held.cancelled) {
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            held.cancelled = true;
        }
    }
    let (pressed, down, pos) = ui.input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_down(),
            input.pointer.latest_pos(),
        )
    });
    let mut seek = None;
    if pressed && drag.is_none() {
        if let Some(pos) = pos.filter(|pos| rect.contains(*pos) && response.contains_pointer()) {
            let grab = access
                .edit
                .then(|| grab_at(timeline, track, field, channels, &state, bounds, inner, pos))
                .flatten();
            match grab {
                Some(grab) => {
                    if let Grab::Point { channel, .. } = grab {
                        state.selected = channel;
                    }
                    response.request_focus();
                    drag = Some(Drag {
                        grab,
                        baseline: Box::new(timeline.clone()),
                        draft: Box::new(timeline.clone()),
                        bounds,
                        origin: pos,
                        lock: None,
                        cancelled: false,
                    });
                }
                None if access.seek => {
                    let (time, _) = bounds.at(inner, pos);
                    seek = Some(time.clamp(0.0, timeline.duration));
                }
                None => {}
            }
        }
    }
    let mut label = None;
    if let Some(held) = drag.as_mut() {
        if let Some(pos) = pos.filter(|_| !held.cancelled && access.edit) {
            let moved = pos - held.origin;
            if held.lock.is_none() && moved.length() > LOCK {
                held.lock = Some(if moved.x.abs() > moved.y.abs() {
                    Lock::Time
                } else {
                    Lock::Value
                });
            }
            *held.draft = (*held.baseline).clone();
            let (time, value) = held.bounds.at(inner, pos);
            match held.grab {
                Grab::Point { key, channel } => match held.lock {
                    Some(Lock::Value) => {
                        set_value(&mut held.draft, track, key, channel, round(value, 0.001))
                    }
                    Some(Lock::Time) => {
                        let times = key_times(&held.baseline, track);
                        let previous = key.checked_sub(1).map(|before| times[before]);
                        let next = times.get(key + 1).copied();
                        let time = clamp_key(
                            round(time, TIME_STEP),
                            previous,
                            next,
                            timeline.duration,
                            times[key],
                        );
                        set_time(&mut held.draft, track, key, time);
                    }
                    None => {}
                },
                Grab::Handle { key, handle } => {
                    if let Some((_, _, [(t0, v0), (t1, v1)])) =
                        handle_points(&held.baseline, track, field, state.selected)
                            .into_iter()
                            .find(|(at, _, _)| *at == key)
                    {
                        let x = (time - t0) / (t1 - t0).max(1e-6);
                        let y = (value - v0) / (v1 - v0);
                        let (x, y) = clamp_handle(x, y);
                        let (_, Some(mut handles)) = key_curve(&held.baseline, track, key) else {
                            unreachable!("a grabbed handle belongs to a curve")
                        };
                        handles[handle * 2] = x;
                        handles[handle * 2 + 1] = y;
                        set_handles(&mut held.draft, track, key, handles);
                    }
                }
            }
        }
        // The release writes the draft once.
        if !down {
            if !held.cancelled && access.edit && *held.draft != *timeline {
                *timeline = (*held.draft).clone();
                label = Some(match (held.grab, held.lock) {
                    (Grab::Handle { .. }, _) => Text::TimelineCurveHandles,
                    (_, Some(Lock::Time)) => Text::TimelineMoveKey,
                    _ => Text::TimelineCurvesKeyValue,
                });
            }
            drag = None;
        }
    }
    if let Some(label) = label {
        component_field::note(ui, label);
    }
    if response.clicked() {
        response.request_focus();
    }

    if ui.is_rect_visible(rect) {
        let shown = drag.as_ref().map_or(&*timeline, |held| &*held.draft);
        paint(
            ui, rect, inner, bounds, shown, track, field, &state, channels, playhead, samples,
        );
        editor_theme::paint_focus_ring(ui, &response);
    }
    ui.data_mut(|data| {
        data.insert_temp(id, state);
        match drag {
            Some(held) => {
                data.insert_temp(id.with("drag"), held);
            }
            None => data.remove::<Drag>(id.with("drag")),
        }
    });
    seek.filter(|time| playhead != Some(*time))
        .map(|time| PreviewEdit::Seek(component_id.into(), f64::from(time)))
}

/// The handle or key point under the pointer: the selected line's handles
/// first, then its points, then any visible line's points.
#[allow(clippy::too_many_arguments)]
fn grab_at(
    timeline: &Timeline,
    track: CurveTrack,
    field: Option<KeyableField>,
    channels: usize,
    state: &State,
    bounds: Bounds,
    inner: egui::Rect,
    pos: egui::Pos2,
) -> Option<Grab> {
    let near = |time: f32, value: f32| bounds.point(inner, time, value).distance(pos);
    let selected = state.selected.min(channels - 1);
    if !state.hidden[selected] {
        let handle = handle_points(timeline, track, field, selected)
            .into_iter()
            .flat_map(|(key, handles, _)| {
                handles
                    .into_iter()
                    .enumerate()
                    .map(move |(handle, (time, value))| (key, handle, time, value))
            })
            .map(|(key, handle, time, value)| (Grab::Handle { key, handle }, near(time, value)))
            .filter(|(_, distance)| *distance <= HIT)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((grab, _)) = handle {
            return Some(grab);
        }
    }
    std::iter::once(selected)
        .chain((0..channels).filter(|channel| *channel != selected))
        .filter(|channel| !state.hidden[*channel])
        .flat_map(|channel| {
            key_points(timeline, track, channel)
                .into_iter()
                .enumerate()
                .map(move |(key, (time, value))| (Grab::Point { key, channel }, time, value))
        })
        .map(|(grab, time, value)| (grab, near(time, value)))
        .filter(|(_, distance)| *distance <= HIT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(grab, _)| grab)
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &egui::Ui,
    rect: egui::Rect,
    inner: egui::Rect,
    bounds: Bounds,
    timeline: &Timeline,
    track: CurveTrack,
    field: Option<KeyableField>,
    state: &State,
    channels: usize,
    playhead: Option<f32>,
    samples: usize,
) {
    let palette = ui_kit::colors(ui);
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        ui_kit::tokens::RADIUS_CONTROL,
        palette.field,
        egui::Stroke::new(1.0, palette.control_border),
        egui::StrokeKind::Inside,
    );
    let thin = egui::Stroke::new(1.0, palette.divider);
    if bounds.value.0 < 0.0 && bounds.value.1 > 0.0 {
        painter.hline(inner.x_range(), bounds.point(inner, 0.0, 0.0).y, thin);
    }
    let font = egui::FontId::proportional(TEXT_SMALL);
    let label = |text: String, pos: egui::Pos2, align: egui::Align2| {
        painter.text(pos, align, text, font.clone(), palette.secondary);
    };
    let corner = rect.shrink(SPACE_XS);
    let number = |value: f32| format!("{}", (value * 100.0).round() / 100.0);
    label(
        number(bounds.value.1),
        corner.left_top(),
        egui::Align2::LEFT_TOP,
    );
    label(
        number(bounds.value.0),
        corner.left_bottom(),
        egui::Align2::LEFT_BOTTOM,
    );
    label(
        format!("{} s", number(bounds.time.1)),
        corner.right_bottom(),
        egui::Align2::RIGHT_BOTTOM,
    );
    if let Some(time) = playhead {
        let x = bounds.point(inner, time, 0.0).x;
        painter.vline(x, rect.y_range(), egui::Stroke::new(1.0, palette.accent));
    }
    let selected = state.selected.min(channels - 1);
    // The selected line is drawn last, on top.
    for channel in (0..channels)
        .filter(|channel| *channel != selected)
        .chain(std::iter::once(selected))
        .filter(|channel| !state.hidden[*channel])
    {
        let color = channel_color(ui, track, channel, channels);
        let width = if channel == selected { 2.0 } else { 1.25 };
        let line: Vec<egui::Pos2> = (0..=samples)
            .filter_map(|step| {
                let time =
                    bounds.time.0 + (bounds.time.1 - bounds.time.0) * step as f32 / samples as f32;
                sample(timeline, track, field, channel, time)
                    .map(|value| bounds.point(inner, time, value))
            })
            .collect();
        let stroke = egui::Stroke::new(width, color);
        // Position solid, rotation dashed, scale dotted, so lines of the
        // same axis stay apart.
        match (track, channel / 3) {
            (CurveTrack::Transform(_), 1) => {
                painter.extend(egui::Shape::dashed_line(&line, stroke, 6.0, 3.0));
            }
            (CurveTrack::Transform(_), 2) => {
                painter.extend(egui::Shape::dashed_line(&line, stroke, 2.0, 2.0));
            }
            _ => {
                painter.add(egui::Shape::line(line, stroke));
            }
        }
        for (time, value) in key_points(timeline, track, channel) {
            let center = bounds.point(inner, time, value);
            painter.circle(
                center,
                POINT_RADIUS,
                if channel == selected {
                    color
                } else {
                    palette.field
                },
                egui::Stroke::new(1.5, color),
            );
        }
    }
    if !state.hidden[selected] {
        for (_, handles, [(t0, v0), (t1, v1)]) in handle_points(timeline, track, field, selected) {
            let anchors = [bounds.point(inner, t0, v0), bounds.point(inner, t1, v1)];
            for (anchor, (time, value)) in anchors.into_iter().zip(handles) {
                let handle = bounds.point(inner, time, value);
                painter.line_segment([anchor, handle], egui::Stroke::new(1.0, palette.secondary));
                painter.rect(
                    egui::Rect::from_center_size(handle, egui::vec2(7.0, 7.0)),
                    1.0,
                    palette.field,
                    egui::Stroke::new(1.5, palette.text),
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
}

/// Where a test finds the plot: the area points are drawn in and its ranges.
#[cfg(test)]
pub(in crate::scene_editor) fn test_geometry(
    ctx: &egui::Context,
    component_id: &str,
) -> Option<(egui::Rect, Bounds)> {
    ctx.data(|data| data.get_temp(view_id(component_id).with("test-geometry")))
}

/// A channel name's widget ID, for a test to click.
#[cfg(test)]
pub(in crate::scene_editor) fn test_channel(
    ctx: &egui::Context,
    component_id: &str,
    channel: usize,
) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(view_id(component_id).with(("test-channel", channel))))
}
