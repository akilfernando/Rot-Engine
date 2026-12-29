//! Every runtime field, set by a Visual Script in Play: the value reads back
//! on the next tick through the same getter, and the write lands where the
//! field's entry says.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rot_assets::runtime_fields::{RuntimeField, ValueKind, WriteLands, RUNTIME_FIELDS};
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};

use crate::lua_component::CallbackWrites;
use crate::visual_script_flow_tests::attach_visual;
use crate::{Engine, Limits};

thread_local! {
    /// The places each committed callback's writes landed, in order.
    static LANDED: RefCell<Vec<BTreeSet<WriteLands>>> = const { RefCell::new(Vec::new()) };
}

/// Note where a callback's writes land. Called as the tick takes them.
pub(crate) fn record(writes: &CallbackWrites) {
    let mut lands = BTreeSet::new();
    let mut note = |filled: bool, place: WriteLands| {
        if filled {
            lands.insert(place);
        }
    };
    note(!writes.lights.is_empty(), WriteLands::LightOverride);
    note(!writes.flares.is_empty(), WriteLands::FlareOverride);
    note(!writes.lights_2d.is_empty(), WriteLands::Light2dOverride);
    note(!writes.meshes.is_empty(), WriteLands::MeshOverride);
    note(!writes.cameras.fovs.is_empty(), WriteLands::CameraFov);
    note(!writes.cameras.lenses.is_empty(), WriteLands::CameraLens);
    note(
        !writes.cameras.priorities.is_empty() || !writes.cameras.enabled.is_empty(),
        WriteLands::CameraState,
    );
    note(!writes.ui.is_empty(), WriteLands::UiOverride);
    note(!writes.audio.is_empty(), WriteLands::SoundCommand);
    note(!writes.sprites.is_empty(), WriteLands::SpriteCommand);
    note(!writes.particles.is_empty(), WriteLands::TrailCommand);
    note(!writes.nav_commands.is_empty(), WriteLands::NavAgentCommand);
    note(
        !writes.nav_area_commands.is_empty(),
        WriteLands::NavAreaCommand,
    );
    note(
        !writes.timeline_commands.is_empty(),
        WriteLands::TimelineCommand,
    );
    note(
        !writes.animators_enabled.is_empty(),
        WriteLands::AnimatorSwitch,
    );
    note(!writes.two_bone_ik_weights.is_empty(), WriteLands::IkWeight);
    LANDED.with(|landed| landed.borrow_mut().push(lands));
}

pub(crate) const CLIP: &str = "clip-wave";

fn object(id: &str, parent: Option<&str>, components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

/// A scene with the entry's component on `subject`, and what it needs.
pub(crate) fn scene(entry: &RuntimeField) -> ComponentScene {
    let mut component = match (entry.component, entry.field) {
        ("light", "kind.outer_degrees") => json!({"color": [1, 1, 1], "intensity": 1,
            "kind": {"type": "spot", "range": 5, "inner_degrees": 10, "outer_degrees": 30}}),
        ("light", "kind.shape.radius") => json!({"color": [1, 1, 1], "intensity": 1,
            "kind": {"type": "area", "range": 5, "shape": {"type": "disc", "radius": 1}}}),
        ("light", "kind.shape.width" | "kind.shape.height") => {
            json!({"color": [1, 1, 1], "intensity": 1, "kind": {"type": "area", "range": 5,
                "shape": {"type": "rectangle", "width": 2, "height": 1}}})
        }
        ("light", _) => {
            json!({"color": [1, 1, 1], "intensity": 1, "kind": {"type": "point", "range": 5}})
        }
        ("mesh_renderer", _) => json!({"geometry": {"type": "cube"}, "tint": [1, 1, 1, 1]}),
        ("audio_source", _) => json!({"play_on_start": false}),
        ("camera", "view.vertical_size") => json!({"view": {"type": "transform_orthographic",
            "vertical_size": 5, "clip": {"near": 0.1, "far": 100}}}),
        ("camera", "view.path.position") => json!({"view": {"type": "transform_perspective",
            "vertical_fov_degrees": 60, "path": {"object": "rail"}}}),
        ("camera", _) => {
            json!({"view": {"type": "transform_perspective", "vertical_fov_degrees": 60}})
        }
        ("sprite_renderer", _) => json!({"columns": 2}),
        ("animator", _) => {
            json!({"binding": {"clip": CLIP, "looping": true, "targets": {"Rig": "rig"}}})
        }
        ("two_bone_ik", _) => json!({"target": "lever"}),
        ("animation_player", _) => json!({"clip": "clip-bob"}),
        _ => json!({}),
    };
    component["id"] = json!(format!("{}-component", entry.component));
    component["enabled"] = json!(true);
    component["type"] = json!(entry.component);
    let ui = entry.component.starts_with("ui_");
    let mut subject = vec![component];
    if ui && entry.component != "ui_rect" {
        subject.insert(0, json!({"id": "rect", "enabled": true, "type": "ui_rect"}));
    }
    let objects = match entry.component {
        "two_bone_ik" => vec![
            object("upper", None, json!([])),
            object("fore", Some("upper"), json!([])),
            object("subject", Some("fore"), json!(subject)),
            object("lever", None, json!([])),
        ],
        "animator" => vec![
            object("subject", None, json!(subject)),
            object("rig", Some("subject"), json!([])),
        ],
        // A camera on a path needs the path: a rail through two points.
        "camera" if entry.field == "view.path.position" => vec![
            object("subject", None, json!(subject)),
            object(
                "rail",
                None,
                json!([{"id": "rail-path", "enabled": true, "type": "path"}]),
            ),
            object("rail-a", Some("rail"), json!([])),
            json!({"id": "rail-b", "name": "rail-b", "enabled": true, "parent": "rail",
                "transform": {"translation": [10.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                    "scale": [1.0, 1.0, 1.0]},
                "components": []}),
        ],
        _ if ui => vec![
            object(
                "canvas",
                None,
                json!([{"id": "canvas", "enabled": true, "type": "ui_canvas"}]),
            ),
            object("subject", Some("canvas"), json!(subject)),
        ],
        _ => vec![object("subject", None, json!(subject))],
    };
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "runtime-fields", "objects": objects}});
    let mut scene = ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice())
        .unwrap_or_else(|error| panic!("{}: {error}", entry.component));
    // An Animation Player without its clip plays nothing and keeps no speed.
    let key = |time: f32| rot_scene::timeline::TimelineKey {
        time,
        translation: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
        ease: rot_scene::timeline::TimelineEase::Linear,
        curve: None,
    };
    scene.animation_clips.insert(
        "clip-bob".into(),
        rot_scene::animation_clip::AnimationClip {
            duration: 2.0,
            keys: vec![key(0.0), key(2.0)],
            ..Default::default()
        },
    );
    scene
}

/// A one-second clip that moves the rig.
pub(crate) fn clip() -> Arc<rot_scene::Clip> {
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig", "property": "translation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]]}
        ]
    }))
    .unwrap();
    Arc::new(rot_scene::Clip::decode(&bytes).unwrap())
}

/// A value other than the scene's, as the file writes it and as `log`
/// prints it back.
fn new_value(entry: &RuntimeField) -> (String, String) {
    let (json, shown) = match entry.kind {
        ValueKind::Number => match entry.range {
            Some((low, high)) if !(low..=high).contains(&0.75) => ("12", "12"),
            _ => ("0.75", "0.75"),
        },
        ValueKind::Whole => ("1", "1"),
        ValueKind::Toggle if matches!(entry.field, "enabled" | "interactable" | "emitting") => {
            ("false", "false")
        }
        ValueKind::Toggle => ("true", "true"),
        ValueKind::Color => ("[0.25, 0.5, 0.75]", "0.25, 0.5, 0.75"),
        ValueKind::Text => ("\"Changed\"", "Changed"),
    };
    (json.to_owned(), shown.to_owned())
}

#[test]
fn every_runtime_field_set_by_a_visual_script_reads_back_and_lands_where_its_entry_says() {
    let mut problems = Vec::new();
    for entry in RUNTIME_FIELDS {
        let at = format!("{}.{}", entry.component, entry.field);
        let mut scene = scene(entry);
        let (value, shown) = new_value(entry);
        let read = format!(
            r#"{{ "do": "log", "message": {{ "component": "{}", "field": "{}" }} }}"#,
            entry.component, entry.field
        );
        // The script: read at start, set on the first update, read after.
        attach_visual(
            &mut scene,
            "subject",
            &format!(
                r#"{{ "variables": [{{ "name": "ticks", "value": 0 }}],
                "events": [
                    {{ "on": "start", "actions": [{read}] }},
                    {{ "on": "update", "actions": [
                        {{ "do": "add", "var": "ticks", "value": 1 }},
                        {{ "do": "if", "condition": {{ "left": {{ "var": "ticks" }}, "op": "==", "right": 1 }},
                          "then": [{{ "do": "set_component_property", "component": "{}", "field": "{}", "value": {value} }}],
                          "else": [{read}] }}
                    ] }}
                ] }}"#,
                entry.component, entry.field
            ),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_clips(BTreeMap::from([(CLIP.to_owned(), clip())]));
        let mut runtime = match engine.reset_component(&scene, 0) {
            Ok(runtime) => runtime,
            Err(error) => {
                problems.push(format!("{at}: Play did not start: {error}"));
                continue;
            }
        };
        let mut lines: Vec<String> = Vec::new();
        let mut take = |runtime: &mut crate::Runtime| {
            lines.extend(
                runtime
                    .take_script_logs()
                    .into_iter()
                    .map(|log| format!("{:?} {}", log.level, log.message)),
            );
        };
        take(&mut runtime);
        LANDED.with(|landed| landed.borrow_mut().clear());
        engine.step(&mut runtime).unwrap();
        let landed = LANDED.with(|landed| landed.borrow_mut().drain(..).collect::<Vec<_>>());
        take(&mut runtime);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut runtime).unwrap();
        take(&mut runtime);
        let expected = format!("Info {shown}");
        if lines.first() == Some(&expected) {
            problems.push(format!("{at}: the scene already holds {shown}"));
        }
        if lines.len() < 2 || lines[1..].iter().any(|line| *line != expected) {
            problems.push(format!(
                "{at}: read {lines:?}, expected {expected} after the set"
            ));
        }
        let wanted = BTreeSet::from([entry.lands]);
        if landed != [wanted.clone()] {
            problems.push(format!("{at}: landed {landed:?}, expected {wanted:?}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
