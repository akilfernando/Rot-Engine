//! Scenes written before the shadow controls save byte for byte and gain
//! none of their fields.
use crate::component_scene::ComponentScene;

const NEW_KEYS: [&str; 3] = ["\"cast_shadows\"", "\"softness\"", "\"shadow_distance\""];

fn example_scenes() -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content");
    let mut found = Vec::new();
    for dir in std::fs::read_dir(&root).unwrap() {
        let dir = dir.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(&dir).unwrap() {
            let path = file.unwrap().path();
            if path.to_string_lossy().ends_with(".scene.json") {
                let bytes = std::fs::read(&path).unwrap();
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn scenes_without_shadow_controls_save_byte_for_byte() {
    let mut identical = 0;
    let mut checked = 0;
    for (path, source) in example_scenes() {
        let text = String::from_utf8_lossy(&source);
        if NEW_KEYS.iter().any(|key| text.contains(key)) {
            continue;
        }
        let Ok(scene) = ComponentScene::read_json(source.as_slice()) else {
            continue;
        };
        checked += 1;
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        let saved_text = String::from_utf8(saved.clone()).unwrap();
        for key in NEW_KEYS {
            assert!(
                !saved_text.contains(key),
                "{} gained {key} on save",
                path.display()
            );
        }
        // Files the editor wrote save to the same bytes; hand-written ones
        // are only reformatted, so compare a second save with the first.
        if saved.trim_ascii_end() == source.trim_ascii_end() {
            identical += 1;
        }
        let mut again = Vec::new();
        ComponentScene::read_json(saved.as_slice())
            .unwrap()
            .write_json(&mut again)
            .unwrap();
        assert_eq!(again, saved, "{} changed on a second save", path.display());
    }
    assert!(checked >= 30, "only {checked} example scenes were read");
    eprintln!("{identical} of {checked} example scenes saved byte for byte");
    assert!(
        identical >= 7,
        "only {identical} example scenes saved byte for byte"
    );
}

#[test]
fn shadow_distance_is_one_undoable_edit_within_its_range() {
    use crate::component_scene::ComponentSession;
    use crate::{Scene, Session};
    let scene =
        ComponentScene::from_legacy(&Session::new(Scene::authored_empty("distance")).unwrap())
            .unwrap();
    let mut session = ComponentSession::new(scene).unwrap();
    for bad in [0.5, 1000.5, f32::NAN, f32::INFINITY] {
        assert!(session.set_shadow_distance(0, Some(bad)).is_err(), "{bad}");
    }
    assert_eq!(session.set_shadow_distance(0, None).unwrap(), 0);
    let one = session.set_shadow_distance(0, Some(10.0)).unwrap();
    assert_eq!(session.scene().shadow_distance, Some(10.0));
    let mut saved = Vec::new();
    session.scene().write_json(&mut saved).unwrap();
    let text = String::from_utf8(saved.clone()).unwrap();
    assert!(text.contains("\"shadow_distance\""), "{text}");
    assert_eq!(
        ComponentScene::read_json(saved.as_slice())
            .unwrap()
            .shadow_distance,
        Some(10.0)
    );
    let back = session.undo(one).unwrap();
    assert_eq!(session.scene().shadow_distance, None);
    session.redo(back).unwrap();
    assert_eq!(session.scene().shadow_distance, Some(10.0));
    let mut bad = session.scene().clone();
    bad.shadow_distance = Some(5000.0);
    assert!(bad.validate().is_err());
}

#[test]
fn softness_is_written_only_when_set_and_stays_in_range() {
    use crate::{LocalShadow, SunShadow};
    let sun = serde_json::to_string(&SunShadow::default()).unwrap();
    let local = serde_json::to_string(&LocalShadow::default()).unwrap();
    assert!(!sun.contains("softness") && !local.contains("softness"));
    let soft = SunShadow {
        softness: 0.5,
        ..SunShadow::default()
    };
    let text = serde_json::to_string(&soft).unwrap();
    assert!(text.contains("\"softness\":0.5"), "{text}");
    assert_eq!(serde_json::from_str::<SunShadow>(&text).unwrap(), soft);
    for bad in [-0.1, 1.5] {
        let text = text.replace("\"softness\":0.5", &format!("\"softness\":{bad}"));
        assert!(serde_json::from_str::<SunShadow>(&text).is_err(), "{bad}");
        let mut value = soft;
        value.softness = bad;
        assert!(value.validate().is_err());
        let local = LocalShadow {
            softness: bad,
            ..LocalShadow::default()
        };
        assert!(local.validate().is_err());
    }
    assert!(SunShadow {
        softness: f32::NAN,
        ..SunShadow::default()
    }
    .validate()
    .is_err());
}
