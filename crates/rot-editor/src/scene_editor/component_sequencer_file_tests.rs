//! The Timeline pane editing the timeline-files sample's Gate file.
use super::super::super::component_timeline::sheet_drag_active;
use super::*;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::ComponentSession;
use rot_scene::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack, TimelineValue};
use std::time::{Duration, Instant};

const GATE: &str = "timeline-timeline-files-gate";
const PART: &str = "director-timeline";

/// A copy of the timeline-files sample in a temporary folder.
pub(in crate::scene_editor) fn sample_project() -> tempfile::TempDir {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/timeline-files");
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("Assets")).unwrap();
    for file in [
        "yard.scene.json",
        "dock.scene.json",
        "Assets/Gate.timeline.json",
        "Assets/Gate.timeline.json.rotmeta",
    ] {
        std::fs::copy(from.join(file), dir.path().join(file)).unwrap();
    }
    dir
}

/// `scene` of the sample in `dir`, with the Gate file read as the Assets
/// scan reads it.
pub(in crate::scene_editor) fn open(dir: &Path, scene: &str) -> ComponentWorkspace {
    let path = dir.join(scene);
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let bytes = std::fs::read(dir.join("Assets/Gate.timeline.json")).unwrap();
    editor.accept_timeline_file_bytes(
        GATE.into(),
        "Assets/Gate.timeline.json".into(),
        Some(bytes.into()),
    );
    editor
}

fn on_disk(dir: &Path) -> Vec<u8> {
    std::fs::read(dir.join("Assets/Gate.timeline.json")).unwrap()
}

fn file_of(bytes: &[u8]) -> TimelineSequence {
    TimelineSequence::read_json(bytes).unwrap()
}

/// Draw the pane once with `events`.
fn frame(ctx: &egui::Context, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
    let time = ctx.input(|input| input.time) + 0.02;
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 600.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        },
        |ui| {
            if let Some(action) = editor.focused_panel_history(ui.ctx(), false) {
                editor.command_from_ui(ui.ctx(), action);
            }
            editor.sequencer_pane(ui, false);
        },
    );
    output.textures_delta.clear();
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The sheet's first key of its first row, and a point 70 points right.
fn first_key(ctx: &egui::Context) -> (egui::Pos2, egui::Pos2) {
    let id = egui::Id::unique(("docked-timeline-sheet", PART));
    let (_, lanes, span) = ctx
        .data(|data| {
            data.get_temp::<(egui::Rect, egui::Rect, egui::Rangef)>(id.with("test-geometry"))
        })
        .unwrap();
    let key = egui::pos2(
        span.min,
        lanes.top() + crate::ui_kit::tokens::ROW_HEIGHT * 0.5,
    );
    (key, key + egui::vec2(70.0, 0.0))
}

/// Pin the Director's Timeline in the pane and drag its first key.
/// Returns the file's bytes while the drag was held.
fn drag_first_key(ctx: &egui::Context, editor: &mut ComponentWorkspace, dir: &Path) -> Vec<u8> {
    editor.open_sequencer("director", PART);
    editor.update_sequencer(ctx);
    frame(ctx, editor, vec![]);
    let (key, moved) = first_key(ctx);
    frame(
        ctx,
        editor,
        vec![egui::Event::PointerMoved(key), button(key, true)],
    );
    frame(ctx, editor, vec![egui::Event::PointerMoved(moved)]);
    assert!(sheet_drag_active(ctx));
    frame(ctx, editor, vec![egui::Event::PointerMoved(moved)]);
    let held = on_disk(dir);
    frame(ctx, editor, vec![button(moved, false)]);
    held
}

#[test]
fn a_key_dragged_in_the_pane_rewrites_the_timeline_file_once_with_undo_and_redo() {
    let dir = sample_project();
    let mut editor = open(dir.path(), "yard.scene.json");
    let ctx = egui::Context::default();
    let before = on_disk(dir.path());
    let history = editor.session.history_position();
    let held = drag_first_key(&ctx, &mut editor, dir.path());
    assert_eq!(held, before, "nothing is written while the drag is held");
    let after = on_disk(dir.path());
    assert_ne!(after, before, "the release writes the file");
    assert_eq!(
        editor.session.history_position(),
        (history.0 + 1, history.0 + 1),
        "one Undo step"
    );
    assert!(!editor.session.is_dirty(), "the scene itself is unchanged");
    let edited = file_of(&after);
    let original = file_of(&before);
    assert!(edited.tracks[0].keys[0].time > 0.0);
    assert_eq!(edited.tracks[0].keys[1..], original.tracks[0].keys[1..]);
    assert_eq!(edited.property_tracks, original.property_tracks);
    assert_eq!(edited.camera_cuts, original.camera_cuts);
    // The pane shows the file's new keys.
    editor.update_sequencer(&ctx);
    let prepared = editor.sequencer.prepared.as_ref().unwrap();
    assert_eq!(prepared.timeline.tracks[0].keys, edited.tracks[0].keys);

    editor.command(Action::Undo);
    assert_eq!(on_disk(dir.path()), before, "Undo restores the bytes");
    assert_eq!(*editor.timeline_files[GATE].bytes, *before);
    editor.command(Action::Redo);
    assert_eq!(on_disk(dir.path()), after, "Redo writes them again");
    assert_eq!(editor.session.history_position().0, history.0 + 1);
}

#[test]
fn a_drag_in_a_scene_that_leaves_a_slot_unbound_keeps_that_slots_tracks() {
    let dir = sample_project();
    // The dock binds Door to its Hatch and leaves Lamp unbound.
    let mut editor = open(dir.path(), "dock.scene.json");
    let ctx = egui::Context::default();
    let before = file_of(&on_disk(dir.path()));
    drag_first_key(&ctx, &mut editor, dir.path());
    let after = file_of(&on_disk(dir.path()));
    assert_ne!(after.tracks, before.tracks);
    assert_eq!(after.property_tracks, before.property_tracks, "Lamp's keys");
    assert_eq!(
        serde_json::to_string(&after.property_tracks).unwrap(),
        serde_json::to_string(&before.property_tracks).unwrap()
    );
    assert_eq!(after.camera_cuts, before.camera_cuts);
}

/// The Timeline as the pane shows it, with a track keying the Sun's light,
/// which no slot is bound to.
fn with_sun_track(editor: &mut ComponentWorkspace) -> Timeline {
    let ctx = egui::Context::default();
    editor.open_sequencer("director", PART);
    editor.update_sequencer(&ctx);
    let mut edited = editor.sequencer.prepared.as_ref().unwrap().timeline.clone();
    edited.property_tracks.push(TimelinePropertyTrack {
        target: "sun".into(),
        component: "sun-light".into(),
        field: "intensity".into(),
        keys: vec![TimelinePropertyKey {
            time: 1.0,
            value: TimelineValue::Number(0.5),
            ease: Default::default(),
            curve: None,
        }],
    });
    edited
}

#[test]
fn a_track_for_an_object_without_a_slot_offers_one_and_adds_it_in_one_step() {
    let dir = sample_project();
    let mut editor = open(dir.path(), "yard.scene.json");
    let before = on_disk(dir.path());
    let scene = editor.session.scene().clone();
    let history = editor.session.history_position();
    let edited = with_sun_track(&mut editor);
    editor.write_pane_file_edit("director", PART, edited, None);
    let pending = editor
        .sequencer
        .pending_slot
        .as_ref()
        .expect("a slot offer");
    assert_eq!(
        (
            pending.object.as_str(),
            pending.name.as_str(),
            pending.slot.as_str()
        ),
        ("sun", "Sun", "Sun")
    );
    assert_eq!(on_disk(dir.path()), before, "nothing is written yet");
    assert_eq!(editor.session.history_position(), history);

    // Add Slot binds Sun and writes the track, as one step.
    let pending = editor.sequencer.pending_slot.take().unwrap();
    editor.write_pane_file_edit(
        &pending.owner,
        &pending.part,
        pending.edited,
        Some((pending.slot, pending.object)),
    );
    assert_eq!(editor.sequencer.notice, None);
    assert_eq!(editor.session.history_position().0, history.0 + 1);
    let file = file_of(&on_disk(dir.path()));
    let added = file.property_tracks.last().unwrap();
    assert_eq!(
        (added.target.as_str(), added.component.as_str()),
        ("Sun", "light")
    );
    let director = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == "director")
        .unwrap();
    let Component::Timeline(timeline) = &director.components[0].kind else {
        panic!("the Director's Timeline");
    };
    assert_eq!(timeline.bindings["Sun"], "sun");
    assert!(editor.session.is_dirty(), "the new slot is a scene change");

    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &scene, "Undo unbinds the slot");
    assert_eq!(on_disk(dir.path()), before, "and restores the file");
}

#[test]
fn a_second_scene_shows_the_edited_keys_and_stale_bytes_are_refused() {
    let dir = sample_project();
    let ctx = egui::Context::default();
    let mut yard = open(dir.path(), "yard.scene.json");
    // The dock reads the file through its Assets scan, as an open editor does.
    let path = dir.path().join("dock.scene.json");
    let mut dock = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    dock.adopt_workspace(Workspace::at_for_test(dir.path().join("editor.json")));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dock.timeline_sequences.contains_key(GATE) {
        assert!(Instant::now() < deadline, "the dock never read the file");
        dock.poll_assets(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    let original = dock.timeline_sequences[GATE].clone();
    dock.open_sequencer("director", PART);
    dock.update_sequencer(&ctx);

    drag_first_key(&ctx, &mut yard, dir.path());
    let edited = file_of(&on_disk(dir.path()));
    assert_ne!(edited, original);
    let deadline = Instant::now() + Duration::from_secs(30);
    while dock.timeline_sequences[GATE] == original {
        assert!(Instant::now() < deadline, "the dock never saw the edit");
        dock.poll_assets(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    dock.update_sequencer(&ctx);
    let prepared = dock.sequencer.prepared.as_ref().unwrap();
    assert_eq!(
        prepared.timeline.tracks[0].keys, edited.tracks[0].keys,
        "the dock's preview plays the edited keys"
    );
    assert_eq!(prepared.timeline.tracks[0].target, "hatch");
    assert!(!dock.session.is_dirty());

    // Another program changes the file; the yard still holds the old bytes.
    let mut outside = edited.clone();
    outside.duration = 6.0;
    std::fs::write(
        dir.path().join("Assets/Gate.timeline.json"),
        outside.to_json(),
    )
    .unwrap();
    let history = yard.session.history_position();
    let mut later = yard.sequencer.prepared.as_ref().unwrap().timeline.clone();
    later.tracks[0].keys[1].translation[1] = 5.0;
    yard.write_pane_file_edit("director", PART, later, None);
    assert_eq!(
        yard.sequencer.notice.as_deref(),
        Some(
            "Couldn't change the Timeline file. \
             The Timeline file or its sidecar changed. Reload it first."
        )
    );
    assert_eq!(yard.session.history_position(), history);
    assert_eq!(file_of(&on_disk(dir.path())), outside, "the file is kept");
}

#[test]
fn stopped_preview_equals_play_for_an_edited_timeline_file() {
    use rot_scene::timeline_preview::TimelinePreview;
    let dir = sample_project();
    let mut editor = open(dir.path(), "yard.scene.json");
    let ctx = egui::Context::default();
    editor.open_sequencer("director", PART);
    editor.update_sequencer(&ctx);
    let mut edited = editor.sequencer.prepared.as_ref().unwrap().timeline.clone();
    edited.tracks[0].keys[1].translation[1] = 7.0;
    editor.write_pane_file_edit("director", PART, edited, None);
    assert_eq!(editor.sequencer.notice, None);
    editor.update_sequencer(&ctx);
    let shown = editor.sequencer.prepared.as_ref().unwrap().timeline.clone();
    assert_eq!(shown.tracks[0].keys[1].translation[1], 7.0);

    let scene = editor.session.scene().clone();
    let tick = rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64();
    let mut preview = TimelinePreview::new(&scene, &shown, tick).unwrap();
    let mut baked = scene.clone();
    baked.timeline_sequences = editor.timeline_sequences.clone();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: tick,
        ..Default::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&baked, 0).unwrap();
    let height = |frame: &rot_scene::SceneDrawFrame| {
        let row = frame
            .scene()
            .objects
            .iter()
            .position(|object| object.id == "gate")?;
        Some(frame.hierarchy()?.matrices()[row].w_axis.y)
    };
    let mut highest = f32::MIN;
    for index in 0..=150 {
        engine.step(&mut runtime).unwrap();
        if index % 15 != 0 {
            continue;
        }
        let time = f64::from(index) * tick;
        let (shown, played) = (
            height(&preview.sample(time).unwrap().frame),
            height(runtime.draw_frame()),
        );
        assert!(shown.is_some());
        assert_eq!(shown, played, "at {time} s");
        highest = highest.max(shown.unwrap());
    }
    assert!(highest > 6.0, "the edited key is played: {highest}");
}
