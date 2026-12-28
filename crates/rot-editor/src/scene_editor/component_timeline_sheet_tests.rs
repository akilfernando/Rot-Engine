use super::*;
use rot_scene::timeline::{TimelineActivation, TimelineEvent, TimelineKey, TimelineTrack};
use rot_scene::Transform;

fn sample() -> Timeline {
    let key = |time| TimelineKey::at(time, &Transform::default());
    Timeline {
        duration: 4.0,
        tracks: vec![
            TimelineTrack {
                target: "a".into(),
                keys: vec![key(0.0), key(1.0), key(2.0)],
            },
            TimelineTrack {
                target: "b".into(),
                keys: vec![key(3.0)],
            },
        ],
        events: vec![TimelineEvent {
            time: 3.0,
            name: "ring".into(),
            value: None,
        }],
        activations: vec![TimelineActivation {
            target: "c".into(),
            start: 1.0,
            end: 3.0,
        }],
        ..Timeline::default()
    }
}

#[test]
fn time_and_x_convert_both_ways_and_clamp_to_the_ruler() {
    let span = egui::Rangef::new(100.0, 300.0);
    let axis = TimeAxis::new(4.0, span, None);
    assert_eq!(axis.x(0.0), 100.0);
    assert_eq!(axis.x(1.0), 150.0);
    assert_eq!(axis.x(4.0), 300.0);
    assert_eq!(axis.x(9.0), 300.0);
    assert_eq!(axis.time(150.0), 1.0);
    assert_eq!(axis.time(50.0), 0.0);
    assert_eq!(axis.time(900.0), 4.0);
    for time in [0.0, 0.37, 2.5, 3.99] {
        let back = axis.time(axis.x(time));
        assert!((back - time).abs() < 1e-5, "{time} came back as {back}");
    }
}

#[test]
fn ticks_thin_out_as_the_ruler_narrows() {
    assert_eq!(tick_step(10.0, 1000.0, 48.0), 0.5);
    assert_eq!(tick_step(10.0, 200.0, 48.0), 5.0);
    assert_eq!(tick_step(0.1, 400.0, 48.0), 0.02);
    // A long timeline on a narrow ruler still gets a step.
    assert_eq!(tick_step(3600.0, 60.0, 48.0), 3600.0);
    let mut previous = 0.0;
    for width in (40..2000).rev().step_by(40) {
        let step = tick_step(6.0, width as f32, 48.0);
        assert!(step >= previous, "{width}: {step} < {previous}");
        assert!(step * width as f32 / 6.0 >= 48.0 || step == 3600.0);
        previous = step;
    }
}

#[test]
fn the_mark_under_a_point_is_the_nearest_within_reach() {
    let timeline = sample();
    let axis = TimeAxis::new(timeline.duration, egui::Rangef::new(0.0, 400.0), None);
    let track = Row::Track(0);
    assert_eq!(
        mark_at(&timeline, track, 100.0, axis, HIT),
        Some((1, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, track, 104.0, axis, HIT),
        Some((1, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, track, 196.0, axis, HIT),
        Some((2, Part::Whole))
    );
    assert_eq!(mark_at(&timeline, track, 150.0, axis, HIT), None);
    let range = Row::List(List::Activations);
    assert_eq!(
        mark_at(&timeline, range, 200.0, axis, HIT),
        Some((0, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, range, 102.0, axis, HIT),
        Some((0, Part::Start))
    );
    assert_eq!(
        mark_at(&timeline, range, 97.0, axis, HIT),
        Some((0, Part::Start))
    );
    assert_eq!(
        mark_at(&timeline, range, 299.0, axis, HIT),
        Some((0, Part::End))
    );
    assert_eq!(mark_at(&timeline, range, 50.0, axis, HIT), None);
    assert_eq!(
        mark_at(&timeline, Row::List(List::Audio), 100.0, axis, HIT),
        None
    );
    // The hit width stays at least 8 points.
    const { assert!(HIT * 2.0 >= 8.0) };
}

#[test]
fn a_key_stays_between_its_neighbours_and_inside_the_timeline() {
    assert_eq!(
        clamp_key(5.0, Some(1.0), Some(2.0), 4.0, 1.5),
        2.0 - KEY_GAP
    );
    assert_eq!(
        clamp_key(-1.0, Some(1.0), Some(2.0), 4.0, 1.5),
        1.0 + KEY_GAP
    );
    assert_eq!(clamp_key(1.25, Some(1.0), Some(2.0), 4.0, 1.5), 1.25);
    assert_eq!(clamp_key(9.0, None, None, 4.0, 1.0), 4.0);
    assert_eq!(clamp_key(-9.0, None, None, 4.0, 1.0), 0.0);
    // No room between the neighbours: the key stays.
    assert_eq!(clamp_key(1.0, Some(1.0), Some(1.0005), 4.0, 1.0002), 1.0002);

    let timeline = sample();
    let bar = Mark {
        row: Row::List(List::Activations),
        index: 0,
    };
    // A bar keeps its length and stays inside the timeline.
    assert_eq!(
        moved(&timeline, bar, Part::Whole, (1.0, 3.0), 5.0, 0.0),
        (2.0, 4.0)
    );
    assert_eq!(
        moved(&timeline, bar, Part::Whole, (1.0, 3.0), -5.0, 0.0),
        (0.0, 2.0)
    );
    // Its ends never cross.
    let (start, end) = moved(&timeline, bar, Part::Start, (1.0, 3.0), 5.0, 0.0);
    assert!(start < end && end == 3.0, "{start} {end}");
    let (start, end) = moved(&timeline, bar, Part::End, (1.0, 3.0), -5.0, 0.0);
    assert!(start == 1.0 && start < end, "{start} {end}");
    // A dragged moment lands on hundredths.
    let event = Mark {
        row: Row::List(List::Events),
        index: 0,
    };
    let (time, _) = moved(
        &timeline,
        event,
        Part::Whole,
        (3.0, 3.0),
        -0.1234,
        DRAG_STEP,
    );
    assert!((time - 2.88).abs() < 1e-5, "{time}");
}

#[test]
fn ctrl_arrows_find_the_previous_and_next_mark_of_any_row() {
    let timeline = sample();
    let next = |time, forward| adjacent_mark(&timeline, time, forward).map(|(time, _)| time);
    assert_eq!(next(0.0, true), Some(1.0));
    assert_eq!(next(1.0, true), Some(2.0));
    assert_eq!(next(2.0, true), Some(3.0));
    assert_eq!(next(3.0, true), None);
    assert_eq!(next(3.0, false), Some(2.0));
    assert_eq!(next(0.0, false), None);
}

/// The sheet alone, drawn by egui with no editor around it.
struct Harness {
    ctx: egui::Context,
    timeline: Timeline,
    playhead: Option<f32>,
    enabled: bool,
    time: f64,
    seeks: Vec<f32>,
    labels: Vec<Text>,
    shapes: Vec<egui::epaint::ClippedShape>,
    viewport: Option<TimelineSheetViewport>,
}

const COMPONENT: &str = "sheet-test";

impl Harness {
    fn new(timeline: Timeline) -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut harness = Self {
            ctx,
            timeline,
            playhead: None,
            enabled: true,
            time: 0.0,
            seeks: Vec::new(),
            labels: Vec::new(),
            shapes: Vec::new(),
            viewport: None,
        };
        harness.frame(vec![]);
        harness
    }

    fn docked(timeline: Timeline) -> Self {
        let mut harness = Self::new(timeline);
        harness.viewport = Some(TimelineSheetViewport::default());
        harness.frame(vec![]);
        harness
    }

    fn sheet_id(&self) -> egui::Id {
        if self.viewport.is_some() {
            egui::Id::unique(("docked-timeline-sheet", COMPONENT))
        } else {
            Self::id()
        }
    }

    fn id() -> egui::Id {
        egui::Id::unique(("timeline-sheet", COMPONENT))
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.02;
        let mut edit = None;
        let mut label = None;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 400.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                edit = if let Some(viewport) = &mut self.viewport {
                    docked_timeline_sheet(
                        ui,
                        COMPONENT,
                        &mut self.timeline,
                        &[],
                        self.playhead,
                        TimelineSheetAccess {
                            seek: self.enabled,
                            edit: self.enabled,
                        },
                        viewport,
                    )
                    .0
                } else {
                    sheet(
                        ui,
                        COMPONENT,
                        &mut self.timeline,
                        &[],
                        self.playhead,
                        self.enabled,
                    )
                    .0
                };
                label = component_field::take_label(ui);
            },
        );
        output.textures_delta.clear();
        self.shapes = output.shapes;
        if let Some(PreviewEdit::Seek(_, seconds)) = edit {
            self.seeks.push(seconds as f32);
            self.playhead = Some(seconds as f32);
        }
        self.labels.extend(label);
    }

    fn point(&self, row: usize, time: f32) -> egui::Pos2 {
        let (_, lanes, span): (egui::Rect, egui::Rect, egui::Rangef) = self
            .ctx
            .data(|data| data.get_temp(self.sheet_id().with("test-geometry")))
            .expect("the sheet was drawn");
        egui::pos2(
            TimeAxis::new(self.timeline.duration, span, self.viewport.as_ref()).x(time),
            lanes.top() + (row as f32 + 0.5) * ROW_HEIGHT,
        )
    }

    fn seconds_per_point(&self) -> f32 {
        let (_, _, span): (egui::Rect, egui::Rect, egui::Rangef) = self
            .ctx
            .data(|data| data.get_temp(self.sheet_id().with("test-geometry")))
            .unwrap();
        TimeAxis::new(self.timeline.duration, span, self.viewport.as_ref()).seconds_for_points(1.0)
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
    }

    fn focused(&self) -> bool {
        self.ctx.memory(|memory| memory.has_focus(self.sheet_id()))
    }
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    pointer_button(pos, egui::PointerButton::Primary, pressed)
}

fn pointer_button(pos: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn docked_zoom_anchors_the_pointer_and_fit_handles_short_timelines() {
    let mut sheet = Harness::docked(sample());
    let pointer = sheet.point(0, 1.0);
    sheet.frame(vec![
        egui::Event::PointerMoved(pointer),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    for _ in 0..20 {
        sheet.frame(vec![]);
    }
    assert!((sheet.point(0, 1.0).x - pointer.x).abs() < 0.05);
    assert!(sheet.viewport.unwrap().range(4.0).span() < 4.0);
    sheet.viewport.as_mut().unwrap().fit();
    assert_eq!(
        sheet.viewport.unwrap().range(4.0),
        egui::Rangef::new(0.0, 4.0)
    );

    let span = egui::Rangef::new(30.0, 31.0);
    for duration in [0.0, 0.01] {
        let mut view = TimelineSheetViewport::default();
        view.zoom(TimeAxis::new(duration, span, Some(&view)), 30.5, 20.0);
        assert_eq!(view.range(duration), egui::Rangef::new(0.0, duration));
        assert_eq!(
            TimeAxis::new(duration, span, Some(&view)).time(31.0),
            duration
        );
    }
}

#[test]
fn docked_middle_pan_moves_the_ruler_without_seeking_or_editing() {
    let mut sheet = Harness::docked(sample());
    sheet.viewport.as_mut().unwrap().set(4.0, 0.5, 2.0);
    sheet.frame(vec![]);
    let start = sheet.point(0, 1.0);
    let moved = start + egui::vec2(80.0, 0.0);
    let before = sheet.timeline.clone();
    let scale = sheet.seconds_per_point();
    sheet.frame(vec![
        egui::Event::PointerMoved(start),
        pointer_button(start, egui::PointerButton::Middle, true),
    ]);
    sheet.frame(vec![egui::Event::PointerMoved(moved)]);
    sheet.frame(vec![pointer_button(
        moved,
        egui::PointerButton::Middle,
        false,
    )]);
    let expected = (0.5 - 80.0 * scale).max(0.0);
    assert!((sheet.viewport.unwrap().range(4.0).min - expected).abs() < 1e-5);
    assert_eq!(sheet.timeline, before);
    assert!(sheet.seeks.is_empty() && sheet.labels.is_empty());
}

#[test]
fn docked_key_drag_commits_once_using_the_zoomed_scale() {
    let mut sheet = Harness::docked(sample());
    sheet.viewport.as_mut().unwrap().set(4.0, 0.5, 2.0);
    sheet.frame(vec![]);
    let start = sheet.point(0, 1.0);
    let moved = sheet.point(0, 1.25);
    sheet.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    sheet.frame(vec![egui::Event::PointerMoved(moved)]);
    assert_eq!(sheet.timeline.tracks[0].keys[1].time, 1.0);
    sheet.frame(vec![button(moved, false)]);
    assert_eq!(sheet.timeline.tracks[0].keys[1].time, 1.25);
    assert_eq!(sheet.labels.len(), 1);
    sheet.frame(vec![]);
    assert_eq!(sheet.labels.len(), 1);
}

#[test]
fn a_read_only_dock_discards_a_held_mark() {
    let mut sheet = Harness::docked(sample());
    let start = sheet.point(0, 1.0);
    let moved = sheet.point(0, 1.3);
    sheet.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    sheet.frame(vec![egui::Event::PointerMoved(moved)]);
    sheet.enabled = false;
    sheet.frame(vec![button(moved, false)]);
    sheet.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(sheet.timeline, sample());
    assert!(sheet.labels.is_empty());
}

#[test]
fn docked_arrows_reveal_the_next_mark_only_with_focus() {
    let mut sheet = Harness::docked(sample());
    sheet.viewport.as_mut().unwrap().set(4.0, 0.5, 0.75);
    sheet.playhead = Some(1.0);
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    assert!(sheet.seeks.is_empty());
    let at = sheet.point(0, 1.0);
    sheet.frame(vec![egui::Event::PointerMoved(at), button(at, true)]);
    sheet.frame(vec![button(at, false)]);
    assert!(sheet.focused());
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    assert_eq!(sheet.seeks, [2.0]);
    assert!(sheet.viewport.unwrap().range(4.0).contains(2.0));
}

#[test]
fn offscreen_marks_do_not_stick_to_the_view_edges() {
    let timeline = sample();
    let mut view = TimelineSheetViewport::default();
    view.set(4.0, 1.4, 0.4);
    let axis = TimeAxis::new(4.0, egui::Rangef::new(100.0, 300.0), Some(&view));
    assert!(axis.x(1.0) < 100.0 && axis.x(2.0) > 300.0);
    assert_eq!(mark_at(&timeline, Row::Track(0), 100.0, axis, HIT), None);
    assert_eq!(mark_at(&timeline, Row::Track(0), 300.0, axis, HIT), None);
    assert_eq!(
        mark_at(&timeline, Row::List(List::Activations), 100.0, axis, HIT),
        Some((0, Part::Whole))
    );
    assert_eq!(axis.ticks(0.1).count(), 5);
}

#[test]
fn a_key_drag_writes_once_on_release_and_escape_leaves_it() {
    let mut sheet = Harness::new(sample());
    let before = sheet.timeline.clone();
    let start = sheet.point(0, 1.0);
    sheet.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    for step in 1..=3 {
        let at = start + egui::vec2(10.0 * step as f32, 0.0);
        sheet.frame(vec![egui::Event::PointerMoved(at)]);
        assert_eq!(sheet.timeline, before, "nothing is written while dragging");
        assert!(sheet.labels.is_empty());
        assert!(drag_active(&sheet.ctx));
    }
    let end = start + egui::vec2(30.0, 0.0);
    sheet.frame(vec![button(end, false)]);
    let expected = (1.0 + 30.0 * sheet.seconds_per_point()) / DRAG_STEP;
    let moved = sheet.timeline.tracks[0].keys[1].time;
    assert!(
        (moved - expected.round() * DRAG_STEP).abs() < 1e-5,
        "{moved}"
    );
    assert_eq!(sheet.labels, [Text::TimelineMoveKey]);
    assert!(!drag_active(&sheet.ctx));
    assert!(sheet.focused(), "a press focuses the sheet");
    let mut rest = sheet.timeline.clone();
    rest.tracks[0].keys[1].time = 1.0;
    assert_eq!(rest, before, "only that key moved");

    // Escape during a drag cancels it, and the release writes nothing.
    let before = sheet.timeline.clone();
    let start = sheet.point(0, 2.0);
    sheet.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    sheet.frame(vec![egui::Event::PointerMoved(
        start - egui::vec2(40.0, 0.0),
    )]);
    sheet.key(egui::Key::Escape, egui::Modifiers::NONE);
    assert!(
        !drag_active(&sheet.ctx),
        "Escape is the sheet's while it drags"
    );
    sheet.frame(vec![egui::Event::PointerMoved(
        start - egui::vec2(60.0, 0.0),
    )]);
    sheet.frame(vec![button(start - egui::vec2(60.0, 0.0), false)]);
    assert_eq!(sheet.timeline, before);
    assert_eq!(sheet.labels.len(), 1);

    // An activation's end drags alone; the whole bar keeps its length.
    let end = sheet.point(3, 3.0);
    sheet.frame(vec![egui::Event::PointerMoved(end), button(end, true)]);
    sheet.frame(vec![egui::Event::PointerMoved(end + egui::vec2(20.0, 0.0))]);
    sheet.frame(vec![button(end + egui::vec2(20.0, 0.0), false)]);
    let range = &sheet.timeline.activations[0];
    assert_eq!(range.start, 1.0);
    assert!(range.end > 3.0, "{}", range.end);
    assert_eq!(sheet.labels.last(), Some(&Text::TimelineMoveEntry));
}

#[test]
fn the_ruler_and_arrows_move_the_playhead_only_when_focused() {
    let mut sheet = Harness::new(sample());
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    assert!(sheet.seeks.is_empty(), "arrows are not taken without focus");

    // Tab reaches the sheet and shows the focus ring.
    sheet.key(egui::Key::Tab, egui::Modifiers::NONE);
    assert!(sheet.focused());
    sheet.frame(vec![]);
    let ring = egui::Stroke::new(FOCUS_RING, crate::editor_theme::palette(&sheet.ctx).accent);
    assert!(sheet.shapes.iter().any(|clipped| matches!(&clipped.shape,
        egui::Shape::Rect(rect) if rect.stroke == ring)));

    sheet.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    assert_eq!(sheet.seeks, [FRAME, 2.0 * FRAME]);
    sheet.key(egui::Key::ArrowLeft, egui::Modifiers::NONE);
    assert_eq!(sheet.playhead, Some(FRAME));
    assert!(sheet.focused(), "arrows do not move focus");
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::COMMAND);
    assert_eq!(
        sheet.playhead,
        Some(1.0),
        "Ctrl+Right jumps to the next mark"
    );
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::COMMAND);
    assert_eq!(sheet.playhead, Some(2.0));
    sheet.key(egui::Key::ArrowLeft, egui::Modifiers::COMMAND);
    assert_eq!(sheet.playhead, Some(1.0));

    // A press in the ruler seeks at once, on a frame.
    let (ruler, _, _): (egui::Rect, egui::Rect, egui::Rangef) = sheet
        .ctx
        .data(|data| data.get_temp(Harness::id().with("test-geometry")))
        .unwrap();
    let at = egui::pos2(sheet.point(0, 3.0).x, ruler.center().y);
    sheet.frame(vec![egui::Event::PointerMoved(at), button(at, true)]);
    sheet.frame(vec![button(at, false)]);
    let time = sheet.playhead.unwrap();
    assert!((time - 3.0).abs() <= FRAME / 2.0 + 1e-4, "{time}");
    assert!(((time / FRAME).round() * FRAME - time).abs() < 1e-5);
    assert!(sheet.timeline == sample(), "seeking edits nothing");
    assert!(sheet.labels.is_empty());

    // Without a preview to open, the playhead stays put.
    sheet.enabled = false;
    let count = sheet.seeks.len();
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::NONE);
    assert_eq!(sheet.seeks.len(), count);
}

#[test]
fn delete_removes_the_selected_mark_and_alt_arrows_nudge_it() {
    let mut sheet = Harness::new(sample());
    let key = sheet.point(0, 1.0);
    sheet.frame(vec![egui::Event::PointerMoved(key), button(key, true)]);
    sheet.frame(vec![button(key, false)]);
    assert!(sheet.focused());
    sheet.key(egui::Key::ArrowRight, egui::Modifiers::ALT);
    assert!((sheet.timeline.tracks[0].keys[1].time - (1.0 + FRAME)).abs() < 1e-6);
    assert_eq!(sheet.labels, [Text::TimelineMoveKey]);
    assert!(
        sheet.seeks.is_empty(),
        "Alt+Right moves the mark, not the playhead"
    );
    sheet.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(
        sheet.timeline.tracks[0]
            .keys
            .iter()
            .map(|key| key.time)
            .collect::<Vec<_>>(),
        [0.0, 2.0]
    );
    assert_eq!(sheet.labels.last(), Some(&Text::TimelineDeleteKey));
    // Delete with nothing selected does nothing.
    sheet.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(sheet.timeline.tracks[0].keys.len(), 2);

    // A track keeps its last key.
    let only = sheet.point(1, 3.0);
    sheet.frame(vec![egui::Event::PointerMoved(only), button(only, true)]);
    sheet.frame(vec![button(only, false)]);
    sheet.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert_eq!(sheet.timeline.tracks[1].keys.len(), 1);

    // An event goes whole.
    let event = sheet.point(2, 3.0);
    sheet.frame(vec![egui::Event::PointerMoved(event), button(event, true)]);
    sheet.frame(vec![button(event, false)]);
    sheet.key(egui::Key::Delete, egui::Modifiers::NONE);
    assert!(sheet.timeline.events.is_empty());
    assert_eq!(sheet.labels.last(), Some(&Text::TimelineDeleteEntry));
}

#[test]
fn more_than_eight_rows_scroll_under_the_wheel() {
    let mut timeline = sample();
    for number in 0..10 {
        timeline.tracks.push(TimelineTrack {
            target: format!("extra-{number}"),
            keys: vec![TimelineKey::at(0.5, &Transform::default())],
        });
    }
    let mut sheet = Harness::new(timeline);
    let (ruler, lanes, _): (egui::Rect, egui::Rect, egui::Rangef) = sheet
        .ctx
        .data(|data| data.get_temp(Harness::id().with("test-geometry")))
        .unwrap();
    assert_eq!(lanes.height(), VISIBLE_ROWS as f32 * ROW_HEIGHT);
    assert_eq!(ruler.height(), ROW_HEIGHT);
    let inside = lanes.center();
    sheet.frame(vec![
        egui::Event::PointerMoved(inside),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -200.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        },
    ]);
    for _ in 0..30 {
        sheet.frame(vec![]);
    }
    let scroll: f32 = sheet
        .ctx
        .data(|data| data.get_temp(Harness::id().with("scroll")))
        .unwrap();
    assert!(scroll > 0.0, "the rows scrolled");
    assert!(scroll <= (row_count(&sheet.timeline) - VISIBLE_ROWS) as f32 * ROW_HEIGHT);
}

/// The timeline sample open in the whole editor, the director selected.
struct Editor {
    _dir: tempfile::TempDir,
    editor: crate::scene_editor::component_workspace::ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
    component: String,
    /// The window's height; a tall one shows the whole Inspector.
    height: f32,
}

impl Editor {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(edit: impl FnOnce(&mut rot_scene::component_scene::ComponentScene)) -> Self {
        use crate::scene_editor::component_workspace::ComponentWorkspace;
        use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/timeline/lift-and-door.scene.json");
        let mut scene = ComponentScene::read_project_scene(&sample).unwrap();
        edit(&mut scene);
        let component = scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find(|component| matches!(component.kind, Component::Timeline(_)))
            .unwrap()
            .id
            .clone();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut rig = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
            component,
            height: 1080.0,
        };
        rig.frame(vec![]);
        rig.editor.select(Some("director".into()));
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, self.height),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                self.editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    }

    fn point(&self, row: usize, time: f32) -> egui::Pos2 {
        let (_, lanes, span): (egui::Rect, egui::Rect, egui::Rangef) = self
            .ctx
            .data(|data| {
                data.get_temp(
                    egui::Id::unique(("timeline-sheet", self.component.as_str()))
                        .with("test-geometry"),
                )
            })
            .expect("the Inspector shows the sheet");
        egui::pos2(
            TimeAxis::new(6.0, span, None).x(time),
            lanes.top() + (row as f32 + 0.5) * ROW_HEIGHT,
        )
    }

    fn draft_is_committed(&self) -> bool {
        let index = self.editor.selected_index.expect("a selection");
        self.editor.draft.as_ref() == self.editor.session.scene().objects.get(index)
    }

    fn preview_seconds(&self) -> Option<f32> {
        self.editor
            .current_animation_preview()
            .map(|preview| preview.seconds)
    }

    fn timeline(&self) -> Timeline {
        self.editor
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                rot_scene::component_scene::Component::Timeline(timeline) => Some(timeline.clone()),
                _ => None,
            })
            .unwrap()
    }
}

#[test]
fn a_sheet_drag_is_one_undo_step_and_keeps_the_preview_open() {
    let mut rig = Editor::new();
    let component = rig.component.clone();
    rig.editor
        .seek_animation_preview("director", &component, 1.0)
        .unwrap();
    rig.frame(vec![]);
    let original = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();
    let undo = rig.editor.session.history_position().0;

    // The lift's key at 2.5 s moves right, towards its next key at 3.5 s.
    let start = rig.point(0, 2.5);
    rig.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    for step in 1..=3 {
        rig.frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(8.0 * step as f32, 0.0),
        )]);
        assert_eq!(rig.editor.session.revision(), revision, "no edit mid-drag");
        assert!(rig.draft_is_committed(), "the draft is untouched mid-drag");
        assert_eq!(rig.preview_seconds(), Some(1.0));
    }
    rig.frame(vec![button(start + egui::vec2(24.0, 0.0), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.history_position().0, undo + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::TimelineMoveKey.plain())
    );
    let moved = rig.timeline().tracks[0].keys[1].time;
    assert!(moved > 2.5 && moved < 3.5, "{moved}");
    assert_eq!(rig.preview_seconds(), Some(1.0), "the preview stays open");

    // Escape during a drag leaves the key, and the preview, as they were.
    let revision = rig.editor.session.revision();
    let start = rig.point(0, moved);
    rig.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    rig.frame(vec![egui::Event::PointerMoved(
        start - egui::vec2(30.0, 0.0),
    )]);
    rig.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    assert_eq!(
        rig.preview_seconds(),
        Some(1.0),
        "Escape ends the drag first"
    );
    rig.frame(vec![button(start - egui::vec2(30.0, 0.0), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), revision);
    assert_eq!(rig.timeline().tracks[0].keys[1].time, moved);

    rig.editor.command(crate::workspace::Action::Undo);
    assert_eq!(rig.editor.session.scene(), &original);
}

#[test]
fn a_property_row_sits_below_the_tracks_and_its_key_drags_as_one_undo_step() {
    use rot_scene::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack, TimelineValue};
    let mut rig = Editor::with(|scene| {
        for part in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let rot_scene::component_scene::Component::Timeline(timeline) = &mut part.kind {
                let key = |time: f32, value: f32| TimelinePropertyKey {
                    time,
                    value: TimelineValue::Number(value),
                    ease: rot_scene::timeline::TimelineEase::Linear,
                    curve: None,
                };
                timeline.property_tracks.push(TimelinePropertyTrack {
                    target: "lamp".into(),
                    component: "lamp-light".into(),
                    field: "intensity".into(),
                    keys: vec![key(0.0, 3.0), key(2.0, 1.0), key(6.0, 0.0)],
                });
            }
        }
    });
    // The sample's three property tracks come first, then the lamp's.
    let timeline = rig.timeline();
    assert_eq!(row(&timeline, 2), Row::Property(0));
    assert_eq!(row(&timeline, 5), Row::Property(3));
    assert_eq!(row(&timeline, 6), Row::List(List::Events));
    assert_eq!(
        row_name(
            &timeline,
            Row::Property(3),
            &rig.editor.session.scene().objects
        ),
        "Lamp · intensity"
    );
    let undo = rig.editor.session.history_position().0;
    let start = rig.point(5, 2.0);
    rig.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    for step in 1..=3 {
        rig.frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(8.0 * step as f32, 0.0),
        )]);
        assert!(rig.draft_is_committed(), "the draft is untouched mid-drag");
    }
    rig.frame(vec![button(start + egui::vec2(24.0, 0.0), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.history_position().0, undo + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::TimelineMoveKey.plain())
    );
    let keys = &rig.timeline().property_tracks[3].keys;
    assert!(keys[1].time > 2.0 && keys[1].time < 6.0, "{}", keys[1].time);
    assert_eq!(
        keys[1].value,
        TimelineValue::Number(1.0),
        "a drag moves only the time"
    );
    rig.editor.command(crate::workspace::Action::Undo);
    assert_eq!(rig.timeline(), timeline);
}

/// A sound with a length and a model clip, each a bar on its row.
fn clipped() -> Timeline {
    use rot_scene::timeline::{TimelineAudio, TimelineClip};
    Timeline {
        duration: 4.0,
        audio: vec![
            TimelineAudio {
                length: Some(1.0),
                offset: Some(0.25),
                fade_in: Some(0.25),
                fade_out: Some(0.5),
                ..TimelineAudio::one_shot(1.0, "bell", 1.0)
            },
            TimelineAudio::one_shot(3.0, "bell", 1.0),
        ],
        clips: vec![TimelineClip {
            time: 2.0,
            length: 1.0,
            animator: "walker".into(),
            clip: "jump".into(),
            offset: 0.5,
            speed: 2.0,
        }],
        ..Timeline::default()
    }
}

/// The bell and the walker of `clipped`.
struct Stage;

impl rot_scene::timeline::TimelineScene for Stage {
    fn object_exists(&self, _: &str) -> bool {
        false
    }
    fn holds_timeline(&self, _: &str) -> bool {
        false
    }
    fn is_audio_source(&self, id: &str) -> bool {
        id == "bell"
    }
    fn is_camera(&self, _: &str) -> bool {
        false
    }
    fn animator_has_states(&self, id: &str) -> Option<bool> {
        (id == "walker").then_some(false)
    }
}

#[test]
fn sound_and_clip_bars_trim_what_they_play_from_the_start_and_shorten_fades_at_the_end() {
    let timeline = clipped();
    let axis = TimeAxis::new(timeline.duration, egui::Rangef::new(0.0, 400.0), None);
    let audio = Row::List(List::Audio);
    let clips = Row::List(List::Clips);
    // A sound with a length is a bar; one without is a moment.
    assert_eq!(
        mark_at(&timeline, audio, 150.0, axis, HIT),
        Some((0, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, audio, 198.0, axis, HIT),
        Some((0, Part::End))
    );
    assert_eq!(
        mark_at(&timeline, audio, 300.0, axis, HIT),
        Some((1, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, clips, 202.0, axis, HIT),
        Some((0, Part::Start))
    );
    let sound = Mark {
        row: audio,
        index: 0,
    };
    let clip = Mark {
        row: clips,
        index: 0,
    };
    let trimmed = |mark: Mark, part, delta| {
        let mut timeline = timeline.clone();
        let span = moved(
            &timeline,
            mark,
            part,
            mark.span(&timeline),
            delta,
            DRAG_STEP,
        );
        mark.set(&mut timeline, span);
        timeline.validate("t", &Stage).unwrap();
        timeline
    };
    // Trimming the start in keeps the rest of the sound where it was.
    let later = trimmed(sound, Part::Start, 0.25);
    let cue = &later.audio[0];
    assert_eq!(
        (cue.time, cue.length, cue.offset),
        (1.25, Some(0.75), Some(0.5))
    );
    // It reaches back no further than the start of the sound.
    let earlier = trimmed(sound, Part::Start, -0.75);
    let cue = &earlier.audio[0];
    assert_eq!((cue.time, cue.length, cue.offset), (0.75, Some(1.25), None));
    // Moving the whole bar keeps what it plays.
    let moved_sound = trimmed(sound, Part::Whole, 0.5);
    assert_eq!(moved_sound.audio[0].offset, Some(0.25));
    assert_eq!(moved_sound.audio[0].length, Some(1.0));
    // Trimming the end shortens the fade out first, then the fade in.
    let short = trimmed(sound, Part::End, -0.8);
    let cue = &short.audio[0];
    let length = cue.length.unwrap();
    assert!((length - 0.2).abs() < 1e-5, "{length}");
    assert_eq!((cue.fade_in, cue.fade_out), (None, Some(length)));
    // A clip at speed 2 trims two clip seconds per Timeline second.
    let later = trimmed(clip, Part::Start, 0.25);
    let entry = &later.clips[0];
    let close = |value: f32, wanted: f32| (value - wanted).abs() < 1e-5;
    assert!(
        close(entry.time, 2.25) && close(entry.length, 0.75) && close(entry.offset, 1.0),
        "{entry:?}"
    );
    // Back to where the clip starts, half a second earlier at speed 2.
    let earlier = trimmed(clip, Part::Start, -1.0);
    let entry = &earlier.clips[0];
    assert!(close(entry.time, 1.75) && entry.offset == 0.0, "{entry:?}");
    // Neither shortens below a hundredth of a second.
    let least = trimmed(clip, Part::End, -2.0);
    assert!((least.clips[0].length - 0.01).abs() < 1e-6);
}

#[test]
fn dragging_a_clip_bar_end_is_one_undo_step() {
    // The sample's walker plays its jump from 1 s to 3 s.
    let mut rig = Editor::with(|scene| {
        for part in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let rot_scene::component_scene::Component::Timeline(timeline) = &mut part.kind {
                timeline.clips = vec![rot_scene::timeline::TimelineClip {
                    time: 1.0,
                    length: 2.0,
                    animator: "model-18ed79ecd0733854-0-animator".into(),
                    clip:
                        "glb-clip-9b4bf56677e5163742fe512500adcb9ebe499510ef27457451dca071a63a85d6"
                            .into(),
                    offset: 0.25,
                    speed: 1.0,
                }];
            }
        }
    });
    let timeline = rig.timeline();
    let (start, end) = (
        timeline.clips[0].time,
        timeline.clips[0].time + timeline.clips[0].length,
    );
    // The Clips row is last: scroll the sheet to the bottom first.
    let sheet = egui::Id::unique(("timeline-sheet", rig.component.as_str()));
    rig.ctx
        .data_mut(|data| data.insert_temp(sheet.with("scroll"), f32::MAX));
    rig.frame(vec![]);
    let rows = row_count(&timeline);
    let scrolled = (rows - VISIBLE_ROWS) as f32 * ROW_HEIGHT;
    let row = row_number(&timeline, Row::List(List::Clips));
    let at = |time| rig.point(row, time) - egui::vec2(0.0, scrolled);
    let grab = at(end);
    let undo = rig.editor.session.history_position().0;
    rig.frame(vec![egui::Event::PointerMoved(grab), button(grab, true)]);
    for step in 1..=3 {
        rig.frame(vec![egui::Event::PointerMoved(
            grab - egui::vec2(8.0 * step as f32, 0.0),
        )]);
        assert!(rig.draft_is_committed(), "the draft is untouched mid-drag");
    }
    rig.frame(vec![button(grab - egui::vec2(24.0, 0.0), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.history_position().0, undo + 1);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::TimelineMoveEntry.plain())
    );
    let trimmed = &rig.timeline().clips[0];
    assert_eq!(trimmed.time, start, "the start stays");
    assert!(trimmed.time + trimmed.length < end, "{}", trimmed.length);
    assert_eq!(trimmed.offset, timeline.clips[0].offset);
    rig.editor.command(crate::workspace::Action::Undo);
    assert_eq!(rig.timeline(), timeline);
}

#[test]
fn a_curve_handle_drag_in_the_inspector_is_one_undo_step() {
    use super::super::curve;
    use rot_scene::timeline::{CurvePreset, TimelineEase};
    let mut rig = Editor::with(|scene| {
        for part in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let rot_scene::component_scene::Component::Timeline(timeline) = &mut part.kind {
                let door = timeline
                    .tracks
                    .iter_mut()
                    .find(|track| track.target == "door")
                    .unwrap();
                door.keys[1].ease = TimelineEase::Curve;
                door.keys[1].curve = Some(CurvePreset::EaseInOut.handles());
            }
        }
    });
    rig.height = 8000.0;
    rig.frame(vec![]);
    let original = rig.timeline();
    let track = original
        .tracks
        .iter()
        .position(|track| track.target == "door")
        .unwrap();
    let component = rig.component.clone();
    let header = curve::test_header(&rig.ctx, &format!("timeline_key_{component}_{track}_1"))
        .expect("the key's header is drawn");
    let at = rig.ctx.read_response(header).unwrap().rect.center();
    rig.frame(vec![egui::Event::PointerMoved(at), button(at, true)]);
    rig.frame(vec![button(at, false)]);
    rig.frame(vec![]);
    rig.frame(vec![]);
    let salt = format!("timeline_ease_{component}_{track}_1");
    let (_, inner, range) = curve::test_plot(&rig.ctx, &salt).expect("the curve plot opens");
    let revision = rig.editor.session.revision();
    let undo = rig.editor.session.history_position().0;
    assert!(rig.draft_is_committed(), "opening the key changes nothing");

    // The second handle, (2/3, 1), is dragged up and left.
    let start = curve::test_point(inner, range, 2.0 / 3.0, 1.0);
    rig.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    for step in 1..=3 {
        rig.frame(vec![egui::Event::PointerMoved(
            start + egui::vec2(-6.0, -10.0) * step as f32,
        )]);
        assert_eq!(rig.editor.session.revision(), revision, "no edit mid-drag");
        assert!(rig.draft_is_committed(), "the draft is untouched mid-drag");
    }
    rig.frame(vec![button(start + egui::vec2(-18.0, -30.0), false)]);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.history_position().0, undo + 1);
    let edited = rig.timeline();
    let handles = edited.tracks[track].keys[1].curve.unwrap();
    let before = CurvePreset::EaseInOut.handles();
    assert_eq!(handles[..2], before[..2], "the first handle stays");
    assert!(handles[2] < before[2] && handles[3] > 1.0, "{handles:?}");
    let mut expected = original.clone();
    expected.tracks[track].keys[1].curve = Some(handles);
    assert_eq!(edited, expected, "only that handle changed");
    rig.editor.command(crate::workspace::Action::Undo);
    assert_eq!(rig.timeline(), original);
}

/// A Timeline with a fade, an effect without an End and a played
/// Timeline with one.
fn cued() -> Timeline {
    use rot_scene::timeline_cues::{FadeDirection, TimelineEffect, TimelineFade, TimelineNested};
    Timeline {
        duration: 4.0,
        fades: vec![TimelineFade::black(1.0, 2.0, FadeDirection::Out)],
        effects: vec![TimelineEffect {
            system: "sparks".into(),
            start: 1.0,
            end: None,
        }],
        timelines: vec![TimelineNested {
            timeline: "inner".into(),
            start: 1.0,
            end: Some(3.0),
        }],
        ..Timeline::default()
    }
}

/// The sparks and the inner Timeline of `cued`.
struct Cues;

impl rot_scene::timeline::TimelineScene for Cues {
    fn object_exists(&self, _: &str) -> bool {
        false
    }
    fn holds_timeline(&self, _: &str) -> bool {
        false
    }
    fn is_audio_source(&self, _: &str) -> bool {
        false
    }
    fn is_camera(&self, _: &str) -> bool {
        false
    }
    fn animator_has_states(&self, _: &str) -> Option<bool> {
        None
    }
    fn is_particle_system(&self, id: &str) -> bool {
        id == "sparks"
    }
    fn is_timeline(&self, id: &str) -> bool {
        id == "inner"
    }
}

#[test]
fn fade_effect_and_timeline_rows_move_and_resize_their_entries() {
    let timeline = cued();
    let axis = TimeAxis::new(timeline.duration, egui::Rangef::new(0.0, 400.0), None);
    let fades = Row::List(List::Fades);
    let effects = Row::List(List::Effects);
    let nested = Row::List(List::Timelines);
    // A fade is a bar; an effect with no End a moment at its Start.
    assert_eq!(
        mark_at(&timeline, fades, 150.0, axis, HIT),
        Some((0, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, effects, 101.0, axis, HIT),
        Some((0, Part::Whole))
    );
    assert_eq!(
        mark_at(&timeline, nested, 298.0, axis, HIT),
        Some((0, Part::End))
    );
    let edited = |row, part, delta| {
        let mut timeline = timeline.clone();
        let mark = Mark { row, index: 0 };
        let span = moved(
            &timeline,
            mark,
            part,
            mark.span(&timeline),
            delta,
            DRAG_STEP,
        );
        mark.set(&mut timeline, span);
        timeline.validate("t", &Cues).unwrap();
        timeline
    };
    let fade = &edited(fades, Part::Whole, 0.5).fades[0];
    assert_eq!((fade.start, fade.end), (1.5, 2.5));
    let fade = &edited(fades, Part::End, -0.5).fades[0];
    assert_eq!((fade.start, fade.end), (1.0, 1.5));
    let fade = &edited(fades, Part::Start, -1.0).fades[0];
    assert_eq!((fade.start, fade.end), (0.0, 2.0));
    // An effect with no End moves, and stops short of the Timeline's end.
    let effect = &edited(effects, Part::Whole, 1.0).effects[0];
    assert_eq!((effect.start, effect.end), (2.0, None));
    let effect = &edited(effects, Part::Whole, 9.0).effects[0];
    assert!(effect.start < 4.0 && effect.end.is_none(), "{effect:?}");
    let entry = &edited(nested, Part::End, 0.5).timelines[0];
    assert_eq!((entry.start, entry.end), (1.0, Some(3.5)));
    let entry = &edited(nested, Part::Whole, -1.0).timelines[0];
    assert_eq!((entry.start, entry.end), (0.0, Some(2.0)));
    // Delete removes the entry from its own list only.
    let mut removed = timeline.clone();
    List::Effects.remove(&mut removed, 0);
    assert!(removed.effects.is_empty());
    assert_eq!((removed.fades.len(), removed.timelines.len()), (1, 1));
}

/// Accessible nodes of the last frame: their ID, label, and the nodes
/// that label them.
type Node = (
    egui::accesskit::NodeId,
    String,
    Vec<egui::accesskit::NodeId>,
);

fn nodes(rig: &mut Editor) -> Vec<Node> {
    rig.time += 0.02;
    let mut output = rig.ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1920.0, rig.height),
            )),
            time: Some(rig.time),
            ..Default::default()
        },
        |ui| {
            rig.editor.show_workspace(ui, false);
        },
    );
    output.textures_delta.clear();
    output
        .platform_output
        .accesskit_update
        .map(|update| {
            update
                .nodes
                .into_iter()
                .map(|(id, node)| {
                    // A plain label carries its text as its value.
                    let label = node.label().or(node.value()).unwrap_or_default();
                    let label = label.to_owned();
                    (id, label, node.labelled_by().to_vec())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Click the one accessible node with `label`, or the one a row label
/// with that text labels, wherever it is drawn.
fn click(rig: &mut Editor, label: Text) {
    use egui::accesskit::{Action, ActionRequest, TreeId};
    let all = nodes(rig);
    let named: Vec<_> = all
        .iter()
        .filter(|(_, text, _)| text == label.plain())
        .map(|(id, _, _)| *id)
        .collect();
    let labelled: Vec<_> = all
        .iter()
        .filter(|(_, _, by)| by.iter().any(|id| named.contains(id)))
        .map(|(id, _, _)| *id)
        .collect();
    let found = if labelled.is_empty() { named } else { labelled };
    assert_eq!(found.len(), 1, "one {}: {found:?}", label.plain());
    rig.frame(vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: found[0],
        data: None,
    })]);
    rig.frame(vec![]);
}

#[test]
fn fades_effects_and_timelines_add_move_resize_and_remove_as_one_undo_step_each() {
    use rot_scene::component_scene::{Component, ComponentInstance, ObjectNode};
    // The sample, its own fades and effects cleared, with a Particle
    // System and a second Timeline to name.
    let mut rig = Editor::with(|scene| {
        for part in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let Component::Timeline(timeline) = &mut part.kind {
                timeline.fades.clear();
                timeline.effects.clear();
            }
        }
        let mut extra: ObjectNode = serde_json::from_value(serde_json::json!({
            "id": "extras", "name": "Extras", "enabled": true, "parent": null,
            "transform": {"translation":[0,0,0], "rotation":[0,0,0], "scale":[1,1,1]},
            "components": [],
        }))
        .unwrap();
        extra.components.extend([
            ComponentInstance {
                id: "extras-sparks".into(),
                enabled: true,
                kind: Component::ParticleSystem(Default::default()),
            },
            ComponentInstance {
                id: "extras-timeline".into(),
                enabled: true,
                kind: Component::Timeline(Timeline {
                    duration: 2.0,
                    ..Timeline::default()
                }),
            },
        ]);
        scene.objects.push(extra);
    });
    rig.ctx.enable_accesskit();
    rig.height = 8000.0;
    rig.frame(vec![]);
    let original = rig.editor.session.scene().clone();
    let sheet = egui::Id::unique(("timeline-sheet", rig.component.as_str()));
    for (list, title, add, set_end, remove) in [
        (
            List::Fades,
            Text::TimelineFades,
            Text::TimelineAddFade,
            false,
            Text::TimelineRemoveFade,
        ),
        (
            List::Effects,
            Text::TimelineEffects,
            Text::TimelineAddEffect,
            true,
            Text::TimelineRemoveEffect,
        ),
        (
            List::Timelines,
            Text::TimelineNested,
            Text::TimelineAddNested,
            true,
            Text::TimelineRemoveNested,
        ),
    ] {
        let before = rig.editor.session.scene().clone();
        let steps = |rig: &Editor| rig.editor.session.history_position().0;
        let start = steps(&rig);
        click(&mut rig, title);
        click(&mut rig, add);
        assert_eq!(steps(&rig), start + 1, "{title:?}: Add is one step");
        assert_eq!(list.len(&rig.timeline()), 1);
        if set_end {
            click(&mut rig, Text::TimelineSetEnd);
            assert_eq!(steps(&rig), start + 2, "{title:?}: Set End is one step");
        }
        let added = Mark {
            row: Row::List(list),
            index: 0,
        }
        .span(&rig.timeline());
        assert!(added.1 > added.0, "{title:?} is a bar: {added:?}");

        // The new rows are last: scroll the sheet to the bottom first.
        rig.ctx
            .data_mut(|data| data.insert_temp(sheet.with("scroll"), f32::MAX));
        rig.frame(vec![]);
        let timeline = rig.timeline();
        let scrolled = (row_count(&timeline) - VISIBLE_ROWS) as f32 * ROW_HEIGHT;
        let row = row_number(&timeline, Row::List(list));
        let at = |rig: &Editor, time| rig.point(row, time) - egui::vec2(0.0, scrolled);
        let drag = |rig: &mut Editor, from: egui::Pos2, by: f32| {
            let undo = rig.editor.session.history_position().0;
            rig.frame(vec![egui::Event::PointerMoved(from), button(from, true)]);
            for step in 1..=3 {
                rig.frame(vec![egui::Event::PointerMoved(
                    from + egui::vec2(by * step as f32 / 3.0, 0.0),
                )]);
                assert!(rig.draft_is_committed(), "the draft is untouched mid-drag");
            }
            rig.frame(vec![button(from + egui::vec2(by, 0.0), false)]);
            rig.frame(vec![]);
            assert_eq!(rig.editor.session.history_position().0, undo + 1);
            assert_eq!(
                rig.editor.session.history_label(true),
                Some(Text::TimelineMoveEntry.plain())
            );
        };
        // Pull its end back, then move the whole bar right.
        let span = |rig: &Editor| {
            Mark {
                row: Row::List(list),
                index: 0,
            }
            .span(&rig.timeline())
        };
        let from = at(&rig, added.1);
        drag(&mut rig, from, -48.0);
        let resized = span(&rig);
        assert_eq!(resized.0, added.0, "{title:?}: the start stays");
        assert!(resized.1 < added.1, "{title:?} shortened: {resized:?}");
        let from = at(&rig, (resized.0 + resized.1) / 2.0);
        drag(&mut rig, from, 24.0);
        let moved = span(&rig);
        assert!(moved.0 > resized.0, "{title:?} moved: {moved:?}");
        assert!(
            ((moved.1 - moved.0) - (resized.1 - resized.0)).abs() < 1e-4,
            "{title:?} keeps its length"
        );

        let undo = steps(&rig);
        click(&mut rig, remove);
        assert_eq!(steps(&rig), undo + 1, "{title:?}: Remove is one step");
        assert_eq!(list.len(&rig.timeline()), 0);
        // Each step undoes alone, back to before the Add.
        let made = if set_end { 5 } else { 4 };
        for _ in 0..made {
            rig.editor.command(crate::workspace::Action::Undo);
        }
        assert_eq!(rig.editor.session.scene(), &before, "{title:?}");
        click(&mut rig, title);
    }
    assert_eq!(rig.editor.session.scene(), &original);
}
