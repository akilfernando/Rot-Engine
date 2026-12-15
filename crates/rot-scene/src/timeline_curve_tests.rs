//! Curves between Timeline keys: the shapes, their saved form, validation,
//! and files from before curves existed.
use super::*;
use crate::animation_clip::AnimationClip;
use crate::component_scene::{Component, ComponentScene};
use crate::timeline_property::{
    keyable, TimelinePropertyKey, TimelinePropertyTrack, TimelineValue,
};
use crate::timeline_sequence::TimelineSequence;
use crate::CurveEase;

fn curve_key(time: f32, x: f32, handles: CurveHandles) -> TimelineKey {
    TimelineKey {
        ease: TimelineEase::Curve,
        curve: Some(handles),
        ..TimelineKey::at(
            time,
            &Transform {
                translation: [x, 0.0, 0.0],
                ..Transform::default()
            },
        )
    }
}

fn track(keys: Vec<TimelineKey>) -> TimelineTrack {
    TimelineTrack {
        target: "door".into(),
        keys,
    }
}

#[test]
fn handles_0_0_1_1_match_linear_and_the_presets_match_the_script_formulas() {
    let fractions = (0..=200).map(|step| step as f32 / 200.0);
    for fraction in fractions.clone() {
        let linear = curve_shape([0.0, 0.0, 1.0, 1.0], fraction);
        assert!((linear - fraction).abs() < 1e-5, "{fraction}: {linear}");
        for (ease, preset, script) in [
            (TimelineEase::EaseIn, CurvePreset::EaseIn, CurveEase::EaseIn),
            (
                TimelineEase::EaseOut,
                CurvePreset::EaseOut,
                CurveEase::EaseOut,
            ),
            (
                TimelineEase::Smooth,
                CurvePreset::EaseInOut,
                CurveEase::Smooth,
            ),
        ] {
            let wanted = script.shape(f64::from(fraction)) as f32;
            assert!((ease.shape(fraction) - wanted).abs() < 1e-6, "{ease:?}");
            let drawn = curve_shape(preset.handles(), fraction);
            assert!((drawn - wanted).abs() < 1e-5, "{preset:?} {fraction}");
            let switched = TimelineEase::Curve.shape_with(Some(ease.as_curve()), fraction);
            assert!((switched - wanted).abs() < 1e-5, "{ease:?} as a curve");
        }
        let switched =
            TimelineEase::Curve.shape_with(Some(TimelineEase::Linear.as_curve()), fraction);
        assert!((switched - fraction).abs() < 1e-5);
    }
    assert_eq!(
        (
            curve_shape([0.9, 2.0, 0.1, -1.0], 0.0),
            curve_shape([0.9, 2.0, 0.1, -1.0], 1.0)
        ),
        (0.0, 1.0)
    );
}

#[test]
fn an_overshoot_stretch_passes_its_end_and_returns_and_two_runs_agree() {
    let door = track(vec![
        curve_key(0.0, 0.0, CurvePreset::Overshoot.handles()),
        curve_key(1.0, 2.0, CurvePreset::Anticipate.handles()),
        TimelineKey::at(2.0, &Transform::default()),
    ]);
    let x = |time: f32| door.sample(time).unwrap().translation[0];
    let first: Vec<f32> = (0..=120).map(|tick| x(tick as f32 / 60.0)).collect();
    let peak = first[..=60].iter().copied().fold(f32::MIN, f32::max);
    assert!(peak > 2.1, "it passes 2: {peak}");
    assert_eq!(first[60], 2.0, "and settles on the key");
    assert!(first[55] > 2.0 && first[59] > 2.0 && first[59] < first[50]);
    // Anticipate pulls back above 2 before falling to 0.
    assert!(first[63] > 2.0, "{}", first[63]);
    assert_eq!(first[120], 0.0);
    let second: Vec<f32> = (0..=120).map(|tick| x(tick as f32 / 60.0)).collect();
    assert_eq!(
        first.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
        second.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
    );
}

#[test]
fn property_tracks_use_the_same_curve_and_toggles_and_whole_numbers_still_step() {
    let intensity = keyable("light", "intensity").unwrap();
    let key = |time, value, ease, curve| TimelinePropertyKey {
        time,
        value: TimelineValue::Number(value),
        ease,
        curve,
    };
    let overshoot = Some(CurvePreset::Overshoot.handles());
    let dims = TimelinePropertyTrack {
        target: "lamp".into(),
        component: "lamp-light".into(),
        field: "intensity".into(),
        keys: vec![
            key(0.0, 0.0, TimelineEase::Curve, overshoot),
            key(1.0, 4.0, TimelineEase::Linear, None),
        ],
    };
    let transform = track(vec![
        curve_key(0.0, 0.0, CurvePreset::Overshoot.handles()),
        TimelineKey::at(
            1.0,
            &Transform {
                translation: [4.0, 0.0, 0.0],
                ..Transform::default()
            },
        ),
    ]);
    for tick in 0..=60 {
        let time = tick as f32 / 60.0;
        let Some(TimelineValue::Number(value)) = dims.sample(time, intensity) else {
            panic!()
        };
        assert_eq!(
            value,
            transform.sample(time).unwrap().translation[0],
            "{time}"
        );
    }
    let frame = keyable("sprite_renderer", "frame").unwrap();
    let frames = TimelinePropertyTrack {
        field: "frame".into(),
        keys: vec![
            key(0.0, 1.0, TimelineEase::Curve, overshoot),
            key(1.0, 5.0, TimelineEase::Linear, None),
        ],
        ..dims.clone()
    };
    assert_eq!(frames.sample(0.9, frame), Some(TimelineValue::Number(1.0)));
}

#[test]
fn handles_are_written_only_for_a_curve_and_bad_handles_are_refused_naming_the_key() {
    let key = curve_key(0.0, 0.0, CurvePreset::Overshoot.handles());
    let text = serde_json::to_string(&key).unwrap();
    assert!(
        text.contains(r#""ease":"curve","curve":[0.34,1.56,0.64,1.0]"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<TimelineKey>(&text).unwrap(), key);
    for ease in ["ease_in", "ease_out"] {
        let key: TimelineKey =
            serde_json::from_str(&format!(r#"{{"time":0,"ease":"{ease}"}}"#)).unwrap();
        assert!(!serde_json::to_string(&key).unwrap().contains("curve"));
    }
    let good = Timeline {
        duration: 2.0,
        tracks: vec![track(vec![
            key.clone(),
            TimelineKey::at(1.5, &Transform::default()),
        ])],
        ..Timeline::default()
    };
    good.validate("t", &|_: &str| true).unwrap();
    let broken = |edit: &dyn Fn(&mut TimelineKey)| {
        let mut timeline = good.clone();
        edit(&mut timeline.tracks[0].keys[1]);
        timeline
            .validate("t", &|_: &str| true)
            .unwrap_err()
            .to_string()
    };
    for handles in [
        [-0.1, 0.0, 1.0, 1.0],
        [0.0, 0.0, 1.1, 1.0],
        [0.5, 2.1, 0.5, 1.0],
        [0.5, 0.0, 0.5, -1.5],
        [f32::NAN, 0.0, 0.5, 0.5],
    ] {
        let error = broken(&|key| {
            key.ease = TimelineEase::Curve;
            key.curve = Some(handles);
        });
        assert!(
            error.contains("track 1 key at 1.5 curve handles need"),
            "{error}"
        );
    }
    let error = broken(&|key| key.curve = Some([0.5, 0.0, 0.5, 1.0]));
    assert!(
        error.contains("track 1 key at 1.5 has curve handles but its ease is not curve"),
        "{error}"
    );
    let error = broken(&|key| key.ease = TimelineEase::Curve);
    assert!(
        error.contains("track 1 key at 1.5 has ease curve without curve"),
        "{error}"
    );
    // The edges of the ranges are allowed.
    let mut edge = good.clone();
    edge.tracks[0].keys[1].ease = TimelineEase::Curve;
    edge.tracks[0].keys[1].curve = Some([0.0, -1.0, 1.0, 2.0]);
    edge.validate("t", &|_: &str| true).unwrap();

    // Property keys, a clip file and a Timeline file name the key too.
    let mut lamp = Timeline {
        duration: 2.0,
        property_tracks: vec![TimelinePropertyTrack {
            target: "lamp".into(),
            component: "lamp-light".into(),
            field: "intensity".into(),
            keys: vec![TimelinePropertyKey {
                time: 0.5,
                value: TimelineValue::Number(1.0),
                ease: TimelineEase::Smooth,
                curve: Some([0.5, 0.0, 0.5, 1.0]),
            }],
        }],
        ..Timeline::default()
    };
    let error = crate::timeline_property::validate_tracks(&lamp.property_tracks, 2.0).unwrap_err();
    assert!(
        error.contains("property track 1 key at 0.5 has curve handles"),
        "{error}"
    );
    lamp.property_tracks[0].keys[0].ease = TimelineEase::Curve;
    lamp.property_tracks[0].keys[0].curve = Some([0.5, 3.0, 0.5, 1.0]);
    let error = crate::timeline_property::validate_tracks(&lamp.property_tracks, 2.0).unwrap_err();
    assert!(
        error.contains("property track 1 key at 0.5 curve handles need"),
        "{error}"
    );
    let clip =
        br#"{"duration":1,"keys":[{"time":0,"ease":"curve","curve":[1.5,0,1,1]},{"time":1}]}"#;
    let error = AnimationClip::read_json(clip).unwrap_err().to_string();
    assert!(error.contains("key at 0 curve handles need"), "{error}");
    let clip = br#"{"duration":1,"keys":[{"time":0,"ease":"curve","curve":[0.34,1.56,0.64,1]},{"time":1}]}"#;
    let clip = AnimationClip::read_json(clip).unwrap();
    assert_eq!(clip.keys[0].curve, Some(CurvePreset::Overshoot.handles()));
    let file = br#"{"duration":1,"tracks":[{"target":"door","keys":[{"time":0,"ease":"linear","curve":[0.5,0,0.5,1]}]}]}"#;
    let error = TimelineSequence::read_json(file).unwrap_err().to_string();
    assert!(
        error.contains("track 1 key at 0 has curve handles"),
        "{error}"
    );
}

fn examples() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .canonicalize()
        .unwrap()
}

fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Every bundled scene with a Timeline, Timeline file and Animation Clip
/// file reads and saves as before: no curve is added where none was
/// written, and a second save gives the same text.
#[test]
fn old_scenes_timeline_files_and_clip_files_save_unchanged() {
    let mut all = Vec::new();
    files(&examples(), &mut all);
    let (mut scenes, mut sequences, mut clips) = (0, 0, 0);
    for path in all {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        if name.ends_with(".timeline.json") {
            let text = TimelineSequence::read_json(&bytes).unwrap().to_json();
            assert!(!text.contains(r#""curve":"#), "{}", path.display());
            let again = TimelineSequence::read_json(text.as_bytes())
                .unwrap()
                .to_json();
            assert_eq!(again, text, "{}", path.display());
            sequences += 1;
        } else if name.ends_with(".anim.json") {
            let text = AnimationClip::read_json(&bytes).unwrap().to_json();
            assert!(!text.contains(r#""curve":"#), "{}", path.display());
            let again = AnimationClip::read_json(text.as_bytes()).unwrap().to_json();
            assert_eq!(again, text, "{}", path.display());
            clips += 1;
        } else if name.ends_with(".scene.json") {
            let Ok(scene) = ComponentScene::read_json(bytes.as_slice()) else {
                continue;
            };
            let timelines: Vec<&Timeline> = scene
                .objects
                .iter()
                .flat_map(|object| &object.components)
                .filter_map(|part| match &part.kind {
                    Component::Timeline(timeline) => Some(timeline),
                    _ => None,
                })
                .collect();
            if timelines.is_empty() {
                continue;
            }
            // The sample's door is the one bundled curve.
            let curved = timelines
                .iter()
                .flat_map(|timeline| &timeline.tracks)
                .flat_map(|track| &track.keys)
                .filter(|key| key.curve.is_some())
                .count();
            let raw = String::from_utf8_lossy(&bytes);
            assert_eq!(
                raw.matches(r#""curve":"#).count(),
                curved,
                "{}",
                path.display()
            );
            let mut saved = Vec::new();
            scene.write_json(&mut saved).unwrap();
            let written = String::from_utf8_lossy(&saved)
                .matches(r#""curve":"#)
                .count();
            assert_eq!(written, curved, "{}", path.display());
            let mut again = Vec::new();
            ComponentScene::read_json(saved.as_slice())
                .unwrap()
                .write_json(&mut again)
                .unwrap();
            assert_eq!(again, saved, "{}", path.display());
            scenes += 1;
        }
    }
    assert!(
        scenes >= 3 && sequences >= 1 && clips >= 3,
        "{scenes} {sequences} {clips}"
    );
}
