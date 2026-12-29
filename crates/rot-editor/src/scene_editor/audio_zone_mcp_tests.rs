//! Audio Reverb Zones and Audio Source variations through
//! `scene_components_edit`, with refusals that write nothing and Undo.
use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

fn editor() -> (tempfile::TempDir, ComponentWorkspace) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scene.json");
    let scene = ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::empty("zones")).unwrap(),
    )
    .unwrap();
    scene.save_new(&path).unwrap();
    let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    (directory, editor)
}

fn call(editor: &mut ComponentWorkspace, op: &str, mut args: Value) -> Value {
    args["expected_session_token"] = json!("session");
    args["expected_revision"] = json!(editor.session.revision().to_string());
    editor.ai_command("session", op, &args)
}

fn zone(fields: Value) -> Value {
    let mut component = json!({"id":"hall-zone", "enabled":true, "type":"audio_reverb_zone"});
    for (key, value) in fields.as_object().unwrap() {
        component[key] = value.clone();
    }
    json!({"edits":[{"operation":"add", "object_id":"hall", "component":component}]})
}

fn found(editor: &ComponentWorkspace) -> Option<rot_scene::audio_zone::AudioReverbZone> {
    editor.session.scene().objects[0]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::AudioReverbZone(zone) if component.id == "hall-zone" => Some(zone.clone()),
            _ => None,
        })
}

#[test]
fn mcp_adds_an_audio_reverb_zone_refuses_bad_fields_and_undo_takes_it_away() {
    use rot_scene::audio_zone::ZoneShape;
    let (_directory, mut editor) = editor();
    let created = call(
        &mut editor,
        "scene_create",
        json!({"object_id":"hall", "name":"Hall"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    let revision = editor.session.revision();
    for bad in [
        json!({"reverb": 1.5}),
        json!({"reverb": -0.1}),
        json!({"blend_distance": -1}),
        json!({"blend_distance": 1001}),
        json!({"priority": 1001}),
        json!({"radius": 0}),
        json!({"size": [4, 0, 4]}),
        json!({"shape": "cone"}),
        json!({"bus": "master"}),
        json!({"bus": "cellar"}),
        json!({"decay": 2}),
    ] {
        let refused = call(&mut editor, "scene_components_edit", zone(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
        eprintln!("refused {bad}: {}", refused["error"]);
    }
    assert_eq!(
        editor.session.revision(),
        revision,
        "refusals write nothing"
    );
    assert!(found(&editor).is_none());

    let added = call(
        &mut editor,
        "scene_components_edit",
        zone(json!({"shape":"sphere", "radius":6, "bus":"music",
            "reverb":0.7, "blend_distance":3, "priority":2})),
    );
    assert_eq!(added["ok"], true, "{added}");
    let added = found(&editor).expect("the zone is on the object");
    assert_eq!(
        (
            added.shape,
            added.radius,
            added.bus.as_str(),
            added.reverb,
            added.blend_distance,
            added.priority
        ),
        (ZoneShape::Sphere, 6.0, "music", 0.7, 3.0, 2)
    );
    assert_eq!(
        added.size,
        [10.0, 5.0, 10.0],
        "omitted fields take defaults"
    );

    let listed = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"hall"}),
    );
    assert!(
        listed.to_string().contains("\"audio_reverb_zone\""),
        "{listed}"
    );
    assert!(editor.history_step(editor.session.revision(), true).is_ok());
    assert!(found(&editor).is_none(), "Undo removes the zone");
}

#[test]
fn mcp_sets_audio_source_clips_and_variations_and_refuses_bad_ranges() {
    let (_directory, mut editor) = editor();
    let created = call(
        &mut editor,
        "scene_create",
        json!({"object_id":"hall", "name":"Hall"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    let source = |fields: Value| {
        let mut component = json!({"id":"steps", "enabled":true, "type":"audio_source"});
        for (key, value) in fields.as_object().unwrap() {
            component[key] = value.clone();
        }
        json!({"edits":[{"operation":"add", "object_id":"hall", "component":component}]})
    };
    let revision = editor.session.revision();
    for bad in [
        json!({"pitch_variation": 1.5}),
        json!({"volume_variation": 1.5}),
        json!({"pitch_variation": -0.1}),
        // Clips need an Audio Clip first.
        json!({"clips": ["step-b"]}),
    ] {
        let refused = call(&mut editor, "scene_components_edit", source(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    assert_eq!(editor.session.revision(), revision);
    let added = call(
        &mut editor,
        "scene_components_edit",
        source(json!({"pitch_variation":0.1, "volume_variation":0.3})),
    );
    assert_eq!(added["ok"], true, "{added}");
    let saved = editor.session.scene().objects[0]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::AudioSource(source) => Some(source.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!((saved.pitch_variation, saved.volume_variation), (0.1, 0.3));
}

#[test]
fn mcp_sets_doppler_occlusion_and_blocking_layers_and_refuses_bad_ranges() {
    let (_directory, mut editor) = editor();
    let created = call(
        &mut editor,
        "scene_create",
        json!({"object_id":"hall", "name":"Hall"}),
    );
    assert_eq!(created["ok"], true, "{created}");
    let source = |fields: Value| {
        let mut component = json!({"id":"radio", "enabled":true, "type":"audio_source"});
        for (key, value) in fields.as_object().unwrap() {
            component[key] = value.clone();
        }
        json!({"edits":[{"operation":"add", "object_id":"hall", "component":component}]})
    };
    let revision = editor.session.revision();
    for bad in [
        json!({"doppler": 5.5}),
        json!({"doppler": -1}),
        json!({"occlusion": 1.5}),
        json!({"occlusion_layers": -1}),
        json!({"sets_beat": 1}),
    ] {
        let refused = call(&mut editor, "scene_components_edit", source(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    assert_eq!(editor.session.revision(), revision);
    let added = call(
        &mut editor,
        "scene_components_edit",
        source(json!({"doppler":1.5, "occlusion":0.7, "occlusion_layers":16, "sets_beat":true})),
    );
    assert_eq!(added["ok"], true, "{added}");
    let saved = editor.session.scene().objects[0]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::AudioSource(source) => Some(source.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (saved.doppler, saved.occlusion, saved.occlusion_layers),
        (1.5, 0.7, 16)
    );
    let listed = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":"hall", "component_id":"radio"}),
    );
    let component = &listed["result"]["component"];
    assert_eq!(component["doppler"].as_f64(), Some(1.5), "{listed}");
    assert_eq!(component["occlusion"].as_f64().unwrap() as f32, 0.7);
    assert_eq!(component["occlusion_layers"], 16);
    assert_eq!(component["sets_beat"], true);
}
