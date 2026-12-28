use super::*;
use crate::component_scene::{Component, ComponentScene};
use crate::timeline::{TimelineEase, TimelineEvent, TimelineKey};
use crate::timeline_property::{TimelinePropertyKey, TimelineValue};

fn object(id: &str, name: &str, components: serde_json::Value) -> ObjectNode {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": name,
        "enabled": true,
        "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components,
    }))
    .unwrap()
}

fn key(time: f32, y: f32) -> TimelineKey {
    TimelineKey {
        time,
        translation: [0.0, y, 0.0],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: TimelineEase::Linear,
        curve: None,
    }
}

fn sample_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/timeline-files")
}

/// The sample's Gate file, its bytes, and a scene's objects with the
/// Director's Timeline.
fn sample(scene: &str) -> (TimelineSequence, Vec<u8>, Vec<ObjectNode>, Timeline) {
    let dir = sample_dir();
    let bytes = std::fs::read(dir.join("Assets/Gate.timeline.json")).unwrap();
    let file = TimelineSequence::read_json(&bytes).unwrap();
    let scene =
        ComponentScene::read_json(std::fs::read(dir.join(scene)).unwrap().as_slice()).unwrap();
    let timeline = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|part| match &part.kind {
            Component::Timeline(timeline) => Some(timeline.clone()),
            _ => None,
        })
        .unwrap();
    (file, bytes, scene.objects, timeline)
}

const GATE: &str = "timeline-timeline-files-gate";

#[test]
fn an_untouched_sample_timeline_maps_back_to_the_same_file_bytes() {
    for scene in ["yard.scene.json", "dock.scene.json"] {
        let (file, bytes, objects, component) = sample(scene);
        let shown = file
            .resolve(GATE, &component, &objects, "director")
            .timeline;
        let back = file
            .apply_edit(GATE, &component, &objects, "director", &shown)
            .unwrap();
        assert_eq!(back, file, "{scene}");
        assert_eq!(back.to_json().as_bytes(), bytes.as_slice(), "{scene}");
    }
}

/// A file with every kind of entry, and a scene that binds every slot but
/// "Spare", whose entries it does not play.
fn every_kind() -> (TimelineSequence, Vec<ObjectNode>, Timeline) {
    let light = |id: &str| {
        serde_json::json!({"id": id, "enabled": true, "type": "light",
            "color": [1.0, 1.0, 1.0], "intensity": 2.0, "kind": {"type": "point", "range": 5.0}})
    };
    let camera = |id: &str| {
        serde_json::json!({"id": id, "enabled": true, "type": "camera",
            "view": {"type": "transform_perspective", "vertical_fov_degrees": 40.0}})
    };
    let animator = |id: &str| {
        serde_json::json!({"id": id, "enabled": true, "type": "animator",
            "binding": {"clip": "idle", "looping": true, "targets": {"Arm": "walker"}}})
    };
    let objects = vec![
        object("director", "Director", serde_json::json!([])),
        object("gate", "Gate", serde_json::json!([])),
        object(
            "lamp",
            "Lamp",
            serde_json::json!([light("lamp-light"), light("lamp-light-2")]),
        ),
        object(
            "rig",
            "Rig",
            serde_json::json!([camera("rig-camera"), camera("rig-camera-2")]),
        ),
        object(
            "walker",
            "Walker",
            serde_json::json!([
                animator("walker-animator"),
                {"id": "walker-sound", "enabled": true, "type": "audio_source"}
            ]),
        ),
        object("crate", "Crate", serde_json::json!([])),
    ];
    let spare_key = |time| TimelinePropertyKey {
        time,
        value: TimelineValue::Number(1.0),
        ease: TimelineEase::Linear,
        curve: None,
    };
    let file = TimelineSequence {
        duration: 4.0,
        tracks: vec![
            TimelineTrack {
                target: "Spare".into(),
                keys: vec![key(0.0, 9.0)],
            },
            TimelineTrack {
                target: "Door".into(),
                keys: vec![key(0.0, 0.0), key(2.0, 3.0)],
            },
        ],
        events: vec![TimelineEvent {
            time: 1.0,
            name: "open".into(),
            value: None,
        }],
        activations: vec![TimelineActivation {
            target: "Lamp".into(),
            start: 1.0,
            end: 3.0,
        }],
        audio: vec![TimelineAudio {
            time: 0.5,
            source: "Walker".into(),
            volume: 0.5,
            length: None,
            offset: None,
            fade_in: None,
            fade_out: None,
        }],
        camera_cuts: vec![
            TimelineCameraCut {
                time: 0.0,
                camera: "Shot".into(),
                blend: 0.0,
            },
            TimelineCameraCut {
                time: 2.0,
                camera: "Spare".into(),
                blend: 0.5,
            },
        ],
        animations: vec![TimelineAnimation {
            time: 1.0,
            animator: "Walker".into(),
            state: "wave".into(),
            crossfade: 0.25,
        }],
        clips: vec![TimelineClip {
            time: 0.5,
            length: 2.0,
            animator: "Walker".into(),
            clip: "walk".into(),
            offset: 0.25,
            speed: 1.5,
        }],
        property_tracks: vec![
            TimelinePropertyTrack {
                target: "Spare".into(),
                component: "light".into(),
                field: "intensity".into(),
                keys: vec![spare_key(0.0), spare_key(3.0)],
            },
            TimelinePropertyTrack {
                target: "Lamp".into(),
                component: "light".into(),
                field: "intensity".into(),
                keys: vec![spare_key(0.0)],
            },
        ],
        ..TimelineSequence::default()
    };
    file.validate().unwrap();
    let component = Timeline {
        sequence: "timeline-every".into(),
        bindings: [
            ("Door", "gate"),
            ("Lamp", "lamp"),
            ("Shot", "rig"),
            ("Walker", "walker"),
        ]
        .into_iter()
        .map(|(slot, object)| (slot.to_owned(), object.to_owned()))
        .collect(),
        ..Timeline::default()
    };
    (file, objects, component)
}

#[test]
fn a_file_with_every_kind_of_entry_maps_back_to_the_same_bytes() {
    let (file, objects, component) = every_kind();
    let bytes = file.to_json();
    let resolved = file.resolve("timeline-every", &component, &objects, "director");
    let shown = resolved.timeline;
    // Everything but the unbound slot's entries plays.
    assert_eq!(shown.tracks.len(), 1);
    assert_eq!(shown.camera_cuts.len(), 1);
    assert_eq!(shown.property_tracks.len(), 1);
    assert_eq!(
        (shown.audio.len(), shown.animations.len(), shown.clips.len()),
        (1, 1, 1)
    );
    let back = file
        .apply_edit("timeline-every", &component, &objects, "director", &shown)
        .unwrap();
    assert_eq!(back.to_json(), bytes);
    // Bound to every slot, too.
    let mut all = component.clone();
    all.bindings.insert("Spare".into(), "crate".into());
    let shown = file
        .resolve("timeline-every", &all, &objects, "director")
        .timeline;
    let back = file
        .apply_edit("timeline-every", &all, &objects, "director", &shown)
        .unwrap();
    assert_eq!(back.to_json(), bytes);
}

#[test]
fn an_edit_keeps_an_unbound_slots_entries_unchanged() {
    let (file, objects, component) = every_kind();
    let mut shown = file
        .resolve("timeline-every", &component, &objects, "director")
        .timeline;
    // Move a key, a cut and a clip, remove the sound and change the length.
    shown.tracks[0].keys[1].time = 2.5;
    shown.camera_cuts[0].time = 0.5;
    shown.clips[0].length = 1.0;
    shown.audio.clear();
    shown.duration = 5.0;
    let back = file
        .apply_edit("timeline-every", &component, &objects, "director", &shown)
        .unwrap();
    assert_eq!(back.duration, 5.0);
    assert_eq!(back.tracks[0], file.tracks[0], "Spare's track is kept");
    assert_eq!(back.tracks[1].target, "Door");
    assert_eq!(back.tracks[1].keys[1].time, 2.5);
    assert_eq!(back.camera_cuts[0].time, 0.5);
    assert_eq!(back.camera_cuts[1], file.camera_cuts[1], "Spare's cut");
    assert_eq!(back.property_tracks, file.property_tracks);
    assert!(back.audio.is_empty());
    assert_eq!(back.clips[0].length, 1.0);
    assert_eq!(back.clips[0].animator, "Walker");
    // The same edit from the sample's dock, which leaves Lamp unbound.
    let (file, _, objects, component) = sample("dock.scene.json");
    let mut shown = file
        .resolve(GATE, &component, &objects, "director")
        .timeline;
    assert!(shown.property_tracks.is_empty());
    shown.tracks[0].keys[1].translation[1] = 5.0;
    let back = file
        .apply_edit(GATE, &component, &objects, "director", &shown)
        .unwrap();
    assert_eq!(back.tracks[0].keys[1].translation[1], 5.0);
    assert_eq!(back.property_tracks, file.property_tracks, "Lamp's keys");
    assert_eq!(back.camera_cuts, file.camera_cuts);
}

#[test]
fn an_object_without_a_slot_is_refused_and_a_new_slot_takes_it() {
    let (file, objects, component) = every_kind();
    let mut shown = file
        .resolve("timeline-every", &component, &objects, "director")
        .timeline;
    shown.tracks.push(TimelineTrack {
        target: "crate".into(),
        keys: vec![key(0.0, 1.0)],
    });
    let refused = file
        .apply_edit("timeline-every", &component, &objects, "director", &shown)
        .unwrap_err();
    assert_eq!(
        refused,
        FileEditError::NoSlot {
            object: "crate".into(),
            name: "Crate".into(),
            slot: "Crate".into(),
        }
    );
    assert_eq!(
        refused.to_string(),
        "Crate has no slot in this Timeline file."
    );
    let mut bound = component.clone();
    bound.bindings.insert("Crate".into(), "crate".into());
    let back = file
        .apply_edit("timeline-every", &bound, &objects, "director", &shown)
        .unwrap();
    assert_eq!(back.tracks.len(), 3);
    assert_eq!(back.tracks[2].target, "Crate");
    // A slot name the file already uses is not offered.
    let crate_named_spare = vec![objects[0].clone(), {
        let mut spare = objects[5].clone();
        spare.name = "Spare".into();
        spare
    }];
    let refused = file
        .apply_edit(
            "timeline-every",
            &component,
            &crate_named_spare,
            "director",
            &Timeline {
                tracks: vec![TimelineTrack {
                    target: "crate".into(),
                    keys: vec![key(0.0, 1.0)],
                }],
                ..file
                    .resolve("timeline-every", &component, &crate_named_spare, "director")
                    .timeline
            },
        )
        .unwrap_err();
    assert!(
        matches!(&refused, FileEditError::NoSlot { slot, .. } if slot == "Spare 2"),
        "{refused:?}"
    );
}

#[test]
fn a_second_camera_or_light_on_an_object_is_refused_with_the_reason() {
    let (file, objects, component) = every_kind();
    let shown = file
        .resolve("timeline-every", &component, &objects, "director")
        .timeline;
    let mut second = shown.clone();
    second.camera_cuts[0].camera = "rig-camera-2".into();
    assert_eq!(
        file.apply_edit("timeline-every", &component, &objects, "director", &second)
            .unwrap_err()
            .to_string(),
        "Only the first Camera on Rig can play in a Timeline file."
    );
    let mut second = shown.clone();
    second.property_tracks.push(TimelinePropertyTrack {
        target: "lamp".into(),
        component: "lamp-light-2".into(),
        field: "range".into(),
        keys: vec![TimelinePropertyKey {
            time: 0.0,
            value: TimelineValue::Number(2.0),
            ease: TimelineEase::Linear,
            curve: None,
        }],
    });
    assert_eq!(
        file.apply_edit("timeline-every", &component, &objects, "director", &second)
            .unwrap_err()
            .to_string(),
        "Only the first Light on Lamp can play in a Timeline file."
    );
    // A key past the end is refused as the file's own check words it.
    let mut late = shown;
    late.tracks[0].keys[1].time = 9.0;
    let refused = file
        .apply_edit("timeline-every", &component, &objects, "director", &late)
        .unwrap_err();
    assert!(
        refused.to_string().starts_with("Timeline file"),
        "{refused}"
    );
}
