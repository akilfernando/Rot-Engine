use super::*;
use crate::component_scene::{Component, ComponentInstance, ComponentScene};
use crate::timeline::{TimelineEase, TimelineKey};
use crate::timeline_property::{TimelinePropertyKey, TimelineValue};
use crate::Transform;

fn object(id: &str, name: &str, parent: Option<&str>, components: serde_json::Value) -> ObjectNode {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": name,
        "enabled": true,
        "parent": parent,
        "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components,
    }))
    .unwrap()
}

fn camera(id: &str) -> serde_json::Value {
    serde_json::json!({"id": id, "enabled": true, "type": "camera",
        "view": {"type": "transform_perspective", "vertical_fov_degrees": 40.0}})
}

fn sample_scene() -> ComponentScene {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/timeline/lift-and-door.scene.json");
    ComponentScene::read_json(std::fs::read(path).unwrap().as_slice()).unwrap()
}

fn light(id: &str) -> serde_json::Value {
    serde_json::json!({"id": id, "enabled": true, "type": "light",
        "color": [1.0, 1.0, 1.0], "intensity": 2.0, "kind": {"type": "point", "range": 5.0}})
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

/// A file that raises "Door", switches "Lamp" on, cuts to "Shot" and dims
/// "Lamp"'s light.
fn sequence() -> TimelineSequence {
    TimelineSequence {
        duration: 4.0,
        tracks: vec![TimelineTrack {
            target: "Door".into(),
            keys: vec![key(0.0, 0.0), key(2.0, 3.0)],
        }],
        activations: vec![TimelineActivation {
            target: "Lamp".into(),
            start: 1.0,
            end: 3.0,
        }],
        camera_cuts: vec![TimelineCameraCut {
            time: 1.0,
            camera: "Shot".into(),
            blend: 0.5,
        }],
        property_tracks: vec![TimelinePropertyTrack {
            target: "Lamp".into(),
            component: "light".into(),
            field: "intensity".into(),
            keys: vec![
                TimelinePropertyKey {
                    time: 0.0,
                    value: TimelineValue::Number(2.0),
                    ease: TimelineEase::Linear,
                    curve: None,
                },
                TimelinePropertyKey {
                    time: 4.0,
                    value: TimelineValue::Number(0.0),
                    ease: TimelineEase::Linear,
                    curve: None,
                },
            ],
        }],
        ..TimelineSequence::default()
    }
}

fn objects() -> Vec<ObjectNode> {
    vec![
        object("director", "Director", None, serde_json::json!([])),
        object("gate", "Gate", None, serde_json::json!([])),
        object(
            "lamp-a",
            "Lamp A",
            None,
            serde_json::json!([light("first-light"), light("second-light")]),
        ),
        object(
            "rig",
            "Rig",
            None,
            serde_json::json!([camera("rig-camera"), camera("rig-camera-2")]),
        ),
    ]
}

fn component(bindings: &[(&str, &str)]) -> Timeline {
    Timeline {
        sequence: "timeline-gate".into(),
        bindings: bindings
            .iter()
            .map(|(slot, object)| (slot.to_string(), object.to_string()))
            .collect(),
        looping: true,
        speed: 2.0,
        ..Timeline::default()
    }
}

#[test]
fn a_timeline_file_round_trips_and_omits_empty_lists() {
    let file = sequence();
    let text = file.to_json();
    assert!(text.ends_with('\n'));
    assert!(!text.contains("audio"), "{text}");
    assert!(!text.contains("animations"));
    assert!(
        !text.contains("play_on_start"),
        "playback stays on the component"
    );
    assert_eq!(TimelineSequence::read_json(text.as_bytes()).unwrap(), file);
    assert_eq!(
        file.slots().into_iter().collect::<Vec<_>>(),
        ["Door", "Lamp", "Shot"]
    );
    let empty = TimelineSequence::read_json(b"{}").unwrap();
    assert!(empty.slots().is_empty());
}

#[test]
fn resolve_binds_slots_picks_the_first_component_and_drops_an_unbound_slot_once() {
    let objects = objects();
    let resolved = sequence().resolve(
        "timeline-gate",
        &component(&[("Door", "gate"), ("Lamp", "lamp-a")]),
        &objects,
        "director",
    );
    let timeline = &resolved.timeline;
    assert_eq!(timeline.duration, 4.0);
    assert!(timeline.looping);
    assert_eq!(
        timeline.speed, 2.0,
        "playback settings come from the component"
    );
    assert_eq!(timeline.tracks[0].target, "gate");
    assert_eq!(timeline.activations[0].target, "lamp-a");
    assert_eq!(timeline.property_tracks[0].target, "lamp-a");
    assert_eq!(
        timeline.property_tracks[0].component, "first-light",
        "a property track keys the first component of its kind"
    );
    assert!(timeline.camera_cuts.is_empty(), "Shot is unbound");
    assert_eq!(resolved.warnings.len(), 1, "{:?}", resolved.warnings);
    assert!(resolved.warnings[0].contains("\"Shot\" is not bound"));

    let resolved = sequence().resolve(
        "timeline-gate",
        &component(&[("Door", "gate"), ("Lamp", "lamp-a"), ("Shot", "rig")]),
        &objects,
        "director",
    );
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert_eq!(resolved.timeline.camera_cuts[0].camera, "rig-camera");

    // A slot bound to an object without the kind is skipped with one line.
    let resolved = sequence().resolve(
        "timeline-gate",
        &component(&[("Door", "gate"), ("Lamp", "lamp-a"), ("Shot", "gate")]),
        &objects,
        "director",
    );
    assert_eq!(resolved.warnings.len(), 1);
    assert!(resolved.warnings[0].contains("Gate, which has no Camera"));
    // A slot whose activation would switch the Timeline's own object.
    let resolved = sequence().resolve(
        "timeline-gate",
        &component(&[("Door", "gate"), ("Lamp", "director"), ("Shot", "rig")]),
        &objects,
        "director",
    );
    assert!(resolved.timeline.activations.is_empty());
    assert!(resolved
        .warnings
        .iter()
        .any(|line| line.contains("own object")));
}

#[test]
fn resolve_timeline_keeps_an_inline_timeline_and_warns_for_a_missing_file() {
    let objects = objects();
    let inline = Timeline::default();
    let resolved = resolve_timeline(&inline, &BTreeMap::new(), &objects, "director");
    assert_eq!(resolved.timeline, inline);
    assert!(resolved.warnings.is_empty());
    let resolved = resolve_timeline(
        &component(&[("Door", "gate")]),
        &BTreeMap::new(),
        &objects,
        "director",
    );
    assert!(resolved.timeline.tracks.is_empty());
    assert!(resolved.warnings[0].contains("missing"));
    let files = BTreeMap::from([("timeline-gate".to_owned(), sequence())]);
    let resolved = resolve_timeline(
        &component(&[("Door", "gate")]),
        &files,
        &objects,
        "director",
    );
    assert_eq!(resolved.timeline.tracks[0].target, "gate");
}

#[test]
fn a_bad_file_or_binding_is_refused_by_field() {
    let refuse = |json: serde_json::Value| {
        TimelineSequence::read_json(json.to_string().as_bytes())
            .unwrap_err()
            .to_string()
    };
    assert!(refuse(serde_json::json!({"duration": 0.0})).contains("duration"));
    assert!(refuse(serde_json::json!({"speed": 1.0})).contains("unknown field"));
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "tracks": [{"target": "", "keys": [{"time": 0.0}]}]
    }));
    assert!(error.contains("slot \"\""), "{error}");
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "tracks": [{"target": "Door", "keys": [{"time": 0.5}, {"time": 0.2}]}]
    }));
    assert!(error.contains("key times must rise"), "{error}");
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "property_tracks": [{"target": "Lamp", "component": "light", "field": "range", "keys": [{"time": 0.0, "value": 1.0}]}]
    }));
    assert!(error.contains("cannot be keyed"), "{error}");
    // Two slots may key the same field of their own lights.
    let two = serde_json::json!({
        "duration": 1.0,
        "property_tracks": [
            {"target": "A", "component": "light", "field": "intensity", "keys": [{"time": 0.0, "value": 1.0}]},
            {"target": "B", "component": "light", "field": "intensity", "keys": [{"time": 0.0, "value": 1.0}]}
        ]
    });
    TimelineSequence::read_json(two.to_string().as_bytes()).unwrap();

    // The component: a bound object must exist, and a Timeline playing a
    // file holds no lists of its own.
    let mut scene = sample_scene();
    scene.objects = objects();
    scene.gameplay_camera = None;
    scene.objects[0].components.push(ComponentInstance {
        id: "director-timeline".into(),
        enabled: true,
        kind: Component::Timeline(component(&[("Door", "gate")])),
    });
    scene.validate().unwrap();
    let mut missing = scene.clone();
    let Component::Timeline(timeline) = &mut missing.objects[0].components[0].kind else {
        unreachable!()
    };
    timeline.bindings.insert("Door".into(), "nowhere".into());
    let error = missing.validate().unwrap_err().to_string();
    assert!(error.contains("missing object \"nowhere\""), "{error}");
    let mut both = scene.clone();
    let Component::Timeline(timeline) = &mut both.objects[0].components[0].kind else {
        unreachable!()
    };
    timeline.tracks.push(TimelineTrack {
        target: "gate".into(),
        keys: vec![TimelineKey::at(0.0, &Transform::default())],
    });
    let error = both.validate().unwrap_err().to_string();
    assert!(error.contains("holds no tracks"), "{error}");
    let mut bad_slot = scene.clone();
    let Component::Timeline(timeline) = &mut bad_slot.objects[0].components[0].kind else {
        unreachable!()
    };
    timeline.bindings.insert("\n".into(), "gate".into());
    assert!(bad_slot.validate().is_err());

    // An activation slot cannot bind the Timeline's own object or a parent.
    let mut objects = objects();
    objects[0].parent = Some("rig".into());
    let file = sequence();
    assert!(check_binding(&file, "Lamp", "director", &objects, "director").is_err());
    assert!(check_binding(&file, "Lamp", "rig", &objects, "director").is_err());
    check_binding(&file, "Lamp", "lamp-a", &objects, "director").unwrap();
    check_binding(&file, "Door", "director", &objects, "director").unwrap();
}

#[test]
fn saving_a_timeline_as_a_file_names_slots_after_objects_and_plays_the_same() {
    let mut objects = objects();
    // Two objects share a name: each gets its own slot.
    objects.push(object("gate-2", "Gate", None, serde_json::json!([])));
    let inline = Timeline {
        duration: 4.0,
        tracks: vec![
            TimelineTrack {
                target: "gate".into(),
                keys: vec![key(0.0, 0.0), key(2.0, 3.0)],
            },
            TimelineTrack {
                target: "gate-2".into(),
                keys: vec![key(0.0, 1.0)],
            },
        ],
        activations: vec![TimelineActivation {
            target: "lamp-a".into(),
            start: 1.0,
            end: 3.0,
        }],
        camera_cuts: vec![TimelineCameraCut {
            time: 1.0,
            camera: "rig-camera".into(),
            blend: 0.0,
        }],
        property_tracks: sequence()
            .property_tracks
            .into_iter()
            .map(|track| TimelinePropertyTrack {
                target: "lamp-a".into(),
                component: "first-light".into(),
                ..track
            })
            .collect(),
        ..Timeline::default()
    };
    let (file, bindings) = TimelineSequence::from_timeline(&inline, &objects);
    file.validate().unwrap();
    assert_eq!(
        bindings,
        BTreeMap::from([
            ("Gate".to_owned(), "gate".to_owned()),
            ("Gate 2".to_owned(), "gate-2".to_owned()),
            ("Lamp A".to_owned(), "lamp-a".to_owned()),
            ("Rig".to_owned(), "rig".to_owned()),
        ])
    );
    assert_eq!(file.property_tracks[0].component, "light");
    let component = Timeline {
        sequence: "timeline-x".into(),
        bindings,
        ..Timeline::default()
    };
    let resolved = file.resolve("timeline-x", &component, &objects, "director");
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    let mut expected = inline.clone();
    expected.play_on_start = component.play_on_start;
    assert_eq!(resolved.timeline, expected);
}

#[test]
fn a_scene_without_timeline_files_saves_to_the_same_bytes() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/timeline/lift-and-door.scene.json");
    let source = std::fs::read(path).unwrap();
    let scene: ComponentScene = ComponentScene::read_json(source.as_slice()).unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    assert_eq!(saved.trim_ascii_end(), source.trim_ascii_end());
    let text = String::from_utf8(saved).unwrap();
    assert!(!text.contains("\"sequence\""));
    assert!(!text.contains("\"bindings\""));
    assert!(!text.contains("timeline_sequences"));
}

#[test]
fn a_files_clips_name_slots_and_play_on_the_bound_objects_first_animator() {
    let mut objects = objects();
    let animator = |id: &str| {
        serde_json::json!({"id": id, "enabled": true, "type": "animator",
            "binding": {"clip": "idle", "looping": true, "targets": {"Arm": "walker"}}})
    };
    objects.push(object(
        "walker",
        "Walker",
        None,
        serde_json::json!([animator("walker-animator"), animator("walker-animator-2")]),
    ));
    let inline = Timeline {
        duration: 4.0,
        clips: vec![TimelineClip {
            time: 0.5,
            length: 2.0,
            animator: "walker-animator".into(),
            clip: "walk".into(),
            offset: 0.25,
            speed: 1.5,
        }],
        ..Timeline::default()
    };
    let (file, bindings) = TimelineSequence::from_timeline(&inline, &objects);
    file.validate().unwrap();
    assert_eq!(file.clips[0].animator, "Walker");
    assert_eq!(file.slots().into_iter().collect::<Vec<_>>(), ["Walker"]);
    let text = file.to_json();
    assert!(text.contains("\"clips\""), "{text}");
    assert_eq!(TimelineSequence::read_json(text.as_bytes()).unwrap(), file);
    let component = Timeline {
        sequence: "timeline-walk".into(),
        bindings,
        ..Timeline::default()
    };
    let resolved = file.resolve("timeline-walk", &component, &objects, "director");
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    let mut expected = inline.clone();
    expected.play_on_start = component.play_on_start;
    assert_eq!(resolved.timeline, expected);
    // A slot bound to an object with no Animator drops its clips with a line.
    let unbound = Timeline {
        bindings: [("Walker".to_owned(), "gate".to_owned())].into(),
        ..component
    };
    let resolved = file.resolve("timeline-walk", &unbound, &objects, "director");
    assert!(resolved.timeline.clips.is_empty());
    assert!(resolved.warnings[0].contains("Gate, which has no Animator"));
}

/// Timeline files and scenes saved before clips save byte for byte, and
/// gain no clip field.
#[test]
fn timeline_files_and_scenes_from_before_clips_save_unchanged() {
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content")
        .canonicalize()
        .unwrap();
    let new_fields = ["\"clips\"", "\"length\"", "\"fade_in\"", "\"fade_out\""];
    let file = std::fs::read(samples.join("timeline-files/Assets/Gate.timeline.json")).unwrap();
    let saved = TimelineSequence::read_json(&file).unwrap().to_json();
    assert_eq!(
        saved.trim_end(),
        String::from_utf8(file).unwrap().trim_end()
    );
    let save = |scene: &ComponentScene| {
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        String::from_utf8(saved).unwrap()
    };
    // The Timeline sample as it was before P5B-210: its file without the
    // chime's trim and the walker's clip, which it saves exactly as.
    let current =
        std::fs::read_to_string(samples.join("timeline/lift-and-door.scene.json")).unwrap();
    let trim = r#""volume": 0.8,
                "length": 0.3,
                "offset": 0.05,
                "fade_in": 0.05,
                "fade_out": 0.15"#;
    let clip_start = current.find(r#"            "clips": ["#).unwrap();
    let clip_end = clip_start + current[clip_start..].find("            ],\n").unwrap() + 15;
    let before = format!("{}{}", &current[..clip_start], &current[clip_end..]).replacen(
        trim,
        r#""volume": 0.8"#,
        1,
    );
    let mut scene = ComponentScene::read_json(before.as_bytes()).unwrap();
    assert_eq!(save(&scene).trim_end(), before.trim_end());
    for component in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::Timeline(timeline) = &component.kind {
            assert!(timeline.clips.is_empty() && timeline.audio[0].length.is_none());
        }
    }
    // Hand-written scenes from before: their saved form keeps no new field
    // and saves again byte for byte.
    for name in [
        "timeline-files/dock.scene.json",
        "timeline-files/yard.scene.json",
        "signal-run/signal-run.scene.json",
    ] {
        let source = std::fs::read(samples.join(name)).unwrap();
        scene = ComponentScene::read_json(source.as_slice()).unwrap();
        let saved = save(&scene);
        assert!(
            new_fields.iter().all(|field| !saved.contains(field)),
            "{name}"
        );
        let again = save(&ComponentScene::read_json(saved.as_bytes()).unwrap());
        assert_eq!(again, saved, "{name}");
    }
}
