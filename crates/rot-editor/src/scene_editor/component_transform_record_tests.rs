//! Record in the Timeline pane: transform commits made by hand key the
//! objects that have a track, in the same Undo step as the move.
use super::super::component_dock::Pane;
use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::{Component, ComponentScene, ComponentSession, ObjectNode};
use rot_scene::timeline::{Timeline, TimelineEase, TimelineKey};

/// The Timeline sample, saved to a temporary project, with the Timeline
/// pinned in the pane at `seconds`.
fn recording_editor(seconds: f64) -> (tempfile::TempDir, ComponentWorkspace, String) {
    let scene = ComponentScene::read_json(
        include_bytes!("../../../../examples/content/timeline/lift-and-door.scene.json").as_slice(),
    )
    .unwrap();
    let part = timeline_of(&scene).0;
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.open_sequencer("director", &part);
    editor.update_sequencer(&egui::Context::default());
    editor.sequencer.seek(seconds);
    assert_eq!(editor.sequencer.seconds, seconds);
    (project, editor, part)
}

fn timeline_of(scene: &ComponentScene) -> (String, Timeline) {
    scene
        .objects
        .iter()
        .find(|o| o.id == "director")
        .unwrap()
        .components
        .iter()
        .find_map(|part| match &part.kind {
            Component::Timeline(timeline) => Some((part.id.clone(), timeline.clone())),
            _ => None,
        })
        .unwrap()
}

fn keys(editor: &ComponentWorkspace, target: &str) -> Vec<TimelineKey> {
    let (_, timeline) = timeline_of(editor.session.scene());
    timeline
        .tracks
        .into_iter()
        .find(|track| track.target == target)
        .unwrap()
        .keys
}

fn object<'a>(editor: &'a ComponentWorkspace, id: &str) -> &'a ObjectNode {
    editor
        .session
        .scene()
        .objects
        .iter()
        .find(|o| o.id == id)
        .unwrap()
}

/// Select `ids` and drag the Move gizmo by `by` world units.
fn gizmo_move(editor: &mut ComponentWorkspace, ids: &[&str], by: DVec3) {
    editor.selection = ids.iter().map(|id| (*id).to_owned()).collect();
    editor.selected_index = editor
        .session
        .scene()
        .objects
        .iter()
        .position(|o| o.id == ids[0]);
    editor.selection_anchor = Some(ids[0].to_owned());
    editor.transform_tool.target = editor.transform_target().ok().flatten();
    let mut gesture = editor.begin_transform(egui::Pos2::ZERO).unwrap();
    assert!(gesture.stage(Delta::Move(by)));
    editor.commit_transform(gesture);
    assert_eq!(editor.error, None);
}

#[test]
fn a_gizmo_move_while_recording_keys_the_playhead_in_one_undo_step() {
    let (_project, mut editor, _) = recording_editor(2.0);
    editor.sequencer.recording = true;
    let before_scene = editor.session.scene().clone();
    let before_keys = keys(&editor, "door");
    let revision = editor.session.revision();
    gizmo_move(&mut editor, &["door"], DVec3::new(0.0, 0.0, 2.0));
    assert_eq!(editor.session.revision(), revision + 1, "one revision");
    assert_eq!(
        object(&editor, "door").transform.translation,
        [4.0, 1.5, 2.0]
    );
    let after = keys(&editor, "door");
    assert_eq!(after.len(), before_keys.len() + 1);
    let key = after.iter().find(|key| key.time == 2.0).unwrap();
    // Between 1.0 (an Overshoot curve, y 1.5) and 2.5 (y 4.3): only Z came
    // from the move.
    let sampled = rot_scene::timeline::TimelineTrack {
        target: "door".into(),
        keys: before_keys.clone(),
    }
    .sample(2.0)
    .unwrap();
    assert_eq!(
        key.translation,
        [sampled.translation[0], sampled.translation[1], 2.0]
    );
    assert_eq!((key.rotation, key.scale), (sampled.rotation, sampled.scale));
    assert_eq!(
        (key.ease, key.curve),
        (
            TimelineEase::Curve,
            Some(rot_scene::timeline::CurvePreset::Overshoot.handles())
        ),
        "the previous key's ease and handles"
    );

    // One Undo restores both the transform and the keys.
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before_scene);
    editor.command(Action::Redo);
    assert_eq!(keys(&editor, "door"), after);
}

#[test]
fn an_inspector_position_edit_leaves_the_keys_rotation_and_scale_alone() {
    // At 2.5 s the door's key has the authored rotation and scale of the
    // sample; give it its own so an edit that wrote the authored pose shows.
    let (_project, mut editor, part) = recording_editor(2.5);
    let mut director = object(&editor, "director").clone();
    let Component::Timeline(timeline) = &mut director
        .components
        .iter_mut()
        .find(|c| c.id == part)
        .unwrap()
        .kind
    else {
        unreachable!()
    };
    let door = timeline
        .tracks
        .iter_mut()
        .find(|t| t.target == "door")
        .unwrap();
    let at = door.keys.iter().position(|k| k.time == 2.5).unwrap();
    door.keys[at].rotation = [0.0, 0.7, 0.0];
    door.keys[at].scale = [0.5, 2.0, 1.0];
    let revision = editor.session.revision();
    editor.session.put_object(revision, director).unwrap();
    let before = keys(&editor, "door");

    editor.sequencer.recording = true;
    editor.select(Some("door".into()));
    editor.rebuild_draft();
    editor.draft.as_mut().unwrap().transform.translation[0] = 6.0;
    assert!(editor.apply());
    let after = keys(&editor, "door");
    assert_eq!(
        after.len(),
        before.len(),
        "the key at the playhead is updated"
    );
    assert_eq!(after[at].translation, [6.0, 4.3, 0.0]);
    assert_eq!(after[at].rotation, [0.0, 0.7, 0.0]);
    assert_eq!(after[at].scale, [0.5, 2.0, 1.0]);
    assert_eq!(after[at].ease, before[at].ease);
    assert_eq!(object(&editor, "door").transform.translation[0], 6.0);
}

#[test]
fn untracked_objects_are_not_keyed_and_a_moved_timeline_object_is_merged() {
    let (_project, mut editor, _) = recording_editor(3.0);
    editor.sequencer.recording = true;
    let lift = keys(&editor, "lift");
    let (_, before) = timeline_of(editor.session.scene());
    // The director holds the Timeline and has no track; post-a has none either.
    gizmo_move(
        &mut editor,
        &["director", "door", "post-a"],
        DVec3::new(1.0, 0.0, 0.0),
    );
    assert_eq!(
        object(&editor, "director").transform.translation,
        [1.0, 0.0, 0.0]
    );
    assert_eq!(
        object(&editor, "post-a").transform.translation,
        [5.0, 1.5, -1.5]
    );
    let (_, after) = timeline_of(editor.session.scene());
    assert_eq!(
        after.tracks.len(),
        before.tracks.len(),
        "no track is created"
    );
    assert_eq!(keys(&editor, "lift"), lift);
    let door = keys(&editor, "door");
    assert!(door
        .iter()
        .any(|k| k.time == 3.0 && k.translation[0] == 5.0));

    // Undo takes the moves and the key back together.
    editor.command(Action::Undo);
    let (_, undone) = timeline_of(editor.session.scene());
    assert_eq!(undone, before);
    assert_eq!(object(&editor, "director").transform.translation, [0.0; 3]);
}

#[test]
fn with_record_off_the_same_edits_change_no_key() {
    let (_project, mut editor, _) = recording_editor(2.0);
    let (_, before) = timeline_of(editor.session.scene());
    gizmo_move(&mut editor, &["door"], DVec3::new(0.0, 0.0, 2.0));
    editor.select(Some("lift".into()));
    editor.rebuild_draft();
    editor.draft.as_mut().unwrap().transform.translation[0] = 1.0;
    assert!(editor.apply());
    assert_eq!(object(&editor, "door").transform.translation[2], 2.0);
    assert_eq!(object(&editor, "lift").transform.translation[0], 1.0);
    assert_eq!(timeline_of(editor.session.scene()).1, before);
}

#[test]
fn record_turns_off_when_the_pane_closes_and_on_play() {
    let (project, mut editor, part) = recording_editor(1.0);
    // Play needs the sample's script and models.
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/timeline/Assets");
    copy_dir(&assets, &project.path().join("Assets"));
    let (store, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    editor.assets = Some(store);
    editor.sequencer.recording = true;
    editor.hide_pane(Pane::Timeline);
    editor.update_sequencer(&egui::Context::default());
    assert!(!editor.sequencer.recording, "closing the pane");

    editor.open_sequencer("director", &part);
    editor.update_sequencer(&egui::Context::default());
    editor.sequencer.recording = true;
    let ctx = egui::Context::default();
    let mut time = 0.0;
    let mut frame = |editor: &mut ComponentWorkspace| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1000.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
    };
    frame(&mut editor);
    assert!(
        editor.sequencer.recording,
        "drawing the editor keeps Record on"
    );
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !editor.runtime.in_play_mode() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        frame(&mut editor);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    frame(&mut editor);
    assert!(!editor.sequencer.recording, "Play");
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The lamp is in the Timeline through its Activation and has no Property
/// Track: changing its light's Range in the Inspector with Record on adds
/// the track with one key at the Playhead, and one Undo takes back both.
#[test]
fn a_light_range_change_while_recording_adds_its_track_and_key_in_one_undo_step() {
    use rot_scene::timeline_property::TimelineValue;
    let (_project, mut editor, _) = recording_editor(2.0);
    editor.sequencer.recording = true;
    let before_scene = editor.session.scene().clone();
    let (_, before) = timeline_of(&before_scene);
    let revision = editor.session.revision();
    editor.select(Some("lamp".into()));
    editor.rebuild_draft();
    let light = editor
        .draft
        .as_mut()
        .unwrap()
        .components
        .iter_mut()
        .find(|part| part.id == "lamp-light")
        .unwrap();
    let Component::Light {
        kind: rot_scene::LightKind::Point { range, .. },
        ..
    } = &mut light.kind
    else {
        panic!("the lamp is a point light");
    };
    *range = 3.0;
    assert!(editor.apply());
    assert_eq!(editor.session.revision(), revision + 1, "one revision");
    let (_, after) = timeline_of(editor.session.scene());
    assert_eq!(
        after.property_tracks.len(),
        before.property_tracks.len() + 1
    );
    let track = after.property_tracks.last().unwrap();
    assert_eq!(
        (
            track.target.as_str(),
            track.component.as_str(),
            track.field.as_str()
        ),
        ("lamp", "lamp-light", "kind.range")
    );
    assert_eq!(track.keys.len(), 1);
    assert_eq!(
        (track.keys[0].time, &track.keys[0].value),
        (2.0, &TimelineValue::Number(3.0))
    );
    assert_eq!(after.tracks, before.tracks, "no transform key");

    // A second change at the same time updates that key.
    editor.rebuild_draft();
    if let Component::Light {
        kind: rot_scene::LightKind::Point { range, .. },
        ..
    } = &mut editor
        .draft
        .as_mut()
        .unwrap()
        .components
        .iter_mut()
        .find(|part| part.id == "lamp-light")
        .unwrap()
        .kind
    {
        *range = 4.0;
    }
    assert!(editor.apply());
    let (_, updated) = timeline_of(editor.session.scene());
    let track = updated.property_tracks.last().unwrap();
    assert_eq!(track.keys.len(), 1);
    assert_eq!(track.keys[0].value, TimelineValue::Number(4.0));

    editor.command(Action::Undo);
    assert_eq!(timeline_of(editor.session.scene()).1, after);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before_scene, "one Undo per change");

    // An object not in the Timeline is not keyed.
    editor.select(Some("post-a".into()));
    editor.rebuild_draft();
    if let Component::MeshRenderer { tint, .. } =
        &mut editor.draft.as_mut().unwrap().components[0].kind
    {
        *tint = [0.5, 0.5, 0.5, 1.0];
    }
    assert!(editor.apply());
    assert_eq!(timeline_of(editor.session.scene()).1, before);
}

/// Record on a Timeline that plays a Timeline file keys the file: a gizmo
/// move of the yard's Gate keys the Door slot's track, and a light change
/// keys the Lamp slot's property track. Each change and its key are one
/// Undo step, and Undo restores the file's bytes.
#[test]
fn record_keys_a_timeline_files_tracks_in_the_same_undo_step_as_the_move() {
    use super::super::component_sequencer::file::tests::{open, sample_project};
    use rot_scene::timeline_property::TimelineValue;
    use rot_scene::timeline_sequence::TimelineSequence;
    let dir = sample_project();
    let gate = dir.path().join("Assets/Gate.timeline.json");
    let read = || TimelineSequence::read_json(&std::fs::read(&gate).unwrap()).unwrap();
    let mut editor = open(dir.path(), "yard.scene.json");
    editor.open_sequencer("director", "director-timeline");
    editor.update_sequencer(&egui::Context::default());
    editor.sequencer.seek(1.0);
    editor.sequencer.recording = true;
    let before_scene = editor.session.scene().clone();
    let before = std::fs::read(&gate).unwrap();
    let history = editor.session.history_position();

    gizmo_move(&mut editor, &["gate"], DVec3::new(0.0, 0.0, 2.0));
    assert_eq!(editor.session.history_position().0, history.0 + 1);
    let moved = object(&editor, "gate").transform.translation;
    let file = read();
    let door = &file.tracks[0];
    assert_eq!(door.target, "Door");
    let key = door
        .keys
        .iter()
        .find(|key| key.time == 1.0)
        .expect("a key at 1 s");
    assert_eq!(key.translation[2], moved[2]);
    assert_eq!(door.keys.len(), 5);
    let (_, timeline) = timeline_of(editor.session.scene());
    assert!(
        timeline.tracks.is_empty(),
        "the scene's Timeline gains none"
    );
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before_scene);
    assert_eq!(std::fs::read(&gate).unwrap(), before, "Undo restores it");
    editor.command(Action::Redo);
    assert_eq!(object(&editor, "gate").transform.translation, moved);
    assert_eq!(read(), file);

    // A field: the Lamp's light, keyed on the file's Lamp track.
    let keyed = std::fs::read(&gate).unwrap();
    editor.select(Some("lamp".into()));
    editor.rebuild_draft();
    let light = editor
        .draft
        .as_mut()
        .unwrap()
        .components
        .iter_mut()
        .find(|part| part.id == "lamp-light")
        .unwrap();
    let Component::Light { intensity, .. } = &mut light.kind else {
        panic!("the lamp has a light");
    };
    *intensity = 2.5;
    assert!(editor.apply());
    let file = read();
    let lamp = &file.property_tracks[0];
    assert_eq!(
        (lamp.target.as_str(), lamp.field.as_str()),
        ("Lamp", "intensity")
    );
    let key = lamp
        .keys
        .iter()
        .find(|key| key.time == 1.0)
        .expect("a key at 1 s");
    assert_eq!(key.value, TimelineValue::Number(2.5));
    editor.command(Action::Undo);
    assert_eq!(std::fs::read(&gate).unwrap(), keyed);
}
