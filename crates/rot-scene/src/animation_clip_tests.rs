use super::*;
use crate::component_scene::{Component, ComponentInstance, ObjectNode};
use crate::timeline::{TimelineEase, TimelineEvent};
use crate::timeline_property::{TimelinePropertyKey, TimelineValue};

fn key(time: f32, translation: [f32; 3], rotation_y: f32, scale: f32) -> TimelineKey {
    TimelineKey {
        time,
        translation,
        rotation: [0.0, rotation_y, 0.0],
        scale: [scale; 3],
        ease: TimelineEase::Linear,
        curve: None,
    }
}

fn object(id: &str, at: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": id,
        "enabled": true,
        "transform": {"translation": at, "rotation": [0.0, 0.0, 0.0], "scale": [2.0, 2.0, 2.0]},
        "components": components,
    }))
    .unwrap()
}

fn bob() -> AnimationClip {
    AnimationClip {
        duration: 2.0,
        keys: vec![
            key(0.0, [5.0, 0.0, 5.0], 0.0, 1.0),
            key(1.0, [5.0, 1.0, 5.0], 0.0, 1.0),
            key(2.0, [5.0, 0.0, 5.0], 0.0, 1.0),
        ],
        ..AnimationClip::default()
    }
}

#[test]
fn a_clip_file_round_trips_and_omits_empty_lists() {
    let clip = bob();
    let text = clip.to_json();
    assert!(!text.contains("property_tracks"));
    assert!(!text.contains("events"));
    assert!(text.ends_with('\n'));
    assert_eq!(AnimationClip::read_json(text.as_bytes()).unwrap(), clip);
    // An empty clip is a valid file that does nothing.
    let empty = AnimationClip::read_json(b"{}").unwrap();
    assert!(empty.keys.is_empty());
    assert_eq!(empty.mask(), [false; 9]);
}

#[test]
fn a_clip_is_refused_by_field() {
    let refuse = |json: serde_json::Value| {
        AnimationClip::read_json(json.to_string().as_bytes())
            .unwrap_err()
            .to_string()
    };
    assert!(refuse(serde_json::json!({"duration": 0.0})).contains("duration"));
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "keys": [{"time": 0.5}, {"time": 0.2}]
    }));
    assert!(error.contains("keys: key times must rise"), "{error}");
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "events": [{"time": 2.0, "name": "late"}]
    }));
    assert!(error.contains("event 1 time"), "{error}");
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "property_tracks": [{"component": "light", "field": "range", "keys": [{"time": 0.0, "value": 1.0}]}]
    }));
    assert!(
        error.contains("property track 1 (light range) cannot be keyed"),
        "{error}"
    );
    let error = refuse(serde_json::json!({
        "duration": 1.0,
        "property_tracks": [{"component": "light", "field": "intensity", "keys": [{"time": 0.0, "value": true}]}]
    }));
    assert!(error.contains("property track 1 keys must hold"), "{error}");
    assert!(refuse(serde_json::json!({"duration": 1.0, "speed": 2.0})).contains("unknown field"));
}

#[test]
fn the_mask_names_only_the_numbers_a_clip_changes() {
    let mask = bob().mask();
    assert_eq!(
        mask,
        [false, true, false, false, false, false, false, false, false]
    );
    let mut spin = bob();
    spin.keys[1].rotation[1] = 3.0;
    spin.keys[2].scale = [1.5; 3];
    assert_eq!(
        spin.mask(),
        [false, true, false, false, true, false, true, true, true]
    );
}

#[test]
fn one_clip_resolves_to_offset_motion_for_each_object() {
    let clip = bob();
    let player = AnimationPlayer {
        clip: "clip-bob".into(),
        ..AnimationPlayer::default()
    };
    for at in [[0.0, 0.0, 0.0], [10.0, 3.0, -4.0]] {
        let resolved = clip.resolve(&player, &object("coin", at, Vec::new()));
        assert!(resolved.warnings.is_empty());
        assert!(resolved.timeline.looping);
        let track = &resolved.timeline.tracks[0];
        assert_eq!(track.target, "coin");
        let peak = track.sample(1.0).unwrap();
        assert_eq!(peak.translation, [at[0], at[1] + 1.0, at[2]]);
        // Scale is multiplied: the object's 2 times the clip's 1.
        assert_eq!(peak.scale, [2.0; 3]);
        let half = track.sample(0.5).unwrap();
        assert_eq!(half.translation[1], at[1] + 0.5);
    }
}

#[test]
fn a_mask_writes_only_the_changed_numbers() {
    let current = Transform {
        translation: [7.0, 0.0, 1.0],
        rotation: [0.1, 0.2, 0.3],
        scale: [1.0; 3],
    };
    let pose = Transform {
        translation: [0.0, 9.0, 0.0],
        rotation: [0.0; 3],
        scale: [3.0; 3],
    };
    let out = apply_mask(&current, &pose, &bob().mask());
    assert_eq!(out.translation, [7.0, 9.0, 1.0]);
    assert_eq!(out.rotation, current.rotation);
    assert_eq!(out.scale, current.scale);
}

#[test]
fn property_tracks_bind_the_first_component_of_their_kind() {
    let light = |id: &str| -> ComponentInstance {
        serde_json::from_value(serde_json::json!({
            "id": id, "enabled": true, "type": "light", "color": [1.0, 1.0, 1.0], "intensity": 1.0, "kind": {"type": "directional"}
        }))
        .unwrap()
    };
    let mut clip = bob();
    clip.property_tracks.push(ClipPropertyTrack {
        component: "light".into(),
        field: "intensity".into(),
        keys: vec![TimelinePropertyKey {
            time: 0.0,
            value: TimelineValue::Number(2.0),
            ease: TimelineEase::Linear,
            curve: None,
        }],
    });
    clip.events.push(TimelineEvent {
        time: 1.0,
        name: "top".into(),
        value: None,
    });
    let player = AnimationPlayer {
        clip: "clip-bob".into(),
        ..AnimationPlayer::default()
    };
    let lit = object("lamp", [0.0; 3], vec![light("first"), light("second")]);
    let resolved = clip.resolve(&player, &lit);
    assert_eq!(resolved.timeline.property_tracks[0].component, "first");
    assert_eq!(resolved.timeline.events.len(), 1);
    let bare = object("rock", [0.0; 3], Vec::new());
    let resolved = clip.resolve(&player, &bare);
    assert!(resolved.timeline.property_tracks.is_empty());
    assert_eq!(resolved.warnings.len(), 1);
    assert!(resolved.warnings[0].contains("light intensity"));
}

#[test]
fn a_timeline_track_saves_as_a_clip_and_edits_write_back_by_kind() {
    let light: ComponentInstance = serde_json::from_value(serde_json::json!({
        "id": "lamp-light", "enabled": true, "type": "light", "color": [1.0, 1.0, 1.0], "intensity": 1.0, "kind": {"type": "directional"}
    }))
    .unwrap();
    let lamp = object("lamp", [0.0; 3], vec![light]);
    let mut timeline = bob().bound_timeline(&lamp);
    timeline
        .property_tracks
        .push(crate::timeline_property::TimelinePropertyTrack {
            target: "lamp".into(),
            component: "lamp-light".into(),
            field: "intensity".into(),
            keys: vec![TimelinePropertyKey {
                time: 0.5,
                value: TimelineValue::Number(4.0),
                ease: TimelineEase::Smooth,
                curve: None,
            }],
        });
    let clip = AnimationClip::from_timeline_track(&timeline, 0, &lamp);
    assert_eq!(clip.keys, bob().keys);
    assert_eq!(clip.property_tracks[0].component, "light");
    clip.validate().unwrap();
    let mut edited = clip.clone();
    let mut shown = clip.bound_timeline(&lamp);
    shown.tracks[0].keys[1].translation[1] = 2.0;
    edited.take_from(&shown, &lamp);
    assert_eq!(edited.keys[1].translation[1], 2.0);
    assert_eq!(edited.property_tracks, clip.property_tracks);
}

#[test]
fn a_player_validates_its_fields_and_defaults_to_looping_on_start() {
    let player = AnimationPlayer::default();
    assert!(player.play_on_start && player.looping && player.speed == 1.0);
    assert_eq!(
        serde_json::to_value(&player).unwrap(),
        serde_json::json!({"play_on_start": true, "looping": true, "speed": 1.0})
    );
    let bad = AnimationPlayer {
        speed: 200.0,
        ..player.clone()
    };
    assert!(bad.validate("p").unwrap_err().to_string().contains("speed"));
    let bad = AnimationPlayer {
        clip: "a b".into(),
        ..player
    };
    assert!(bad.validate("p").unwrap_err().to_string().contains("clip"));
    let _ = Component::AnimationPlayer(AnimationPlayer::default());
}
