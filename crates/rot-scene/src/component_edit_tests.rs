use super::*;
use crate::component_catalog::COMPONENT_TYPES;

fn part(id: &str, kind: &str, fields: Value) -> ComponentInstance {
    let mut wire = starting_fields(kind);
    wire.extend(fields.as_object().unwrap().clone());
    wire.insert("type".into(), kind.into());
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: serde_json::from_value(Value::Object(wire)).unwrap(),
    }
}

fn object(id: &str, parent: Option<&str>, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        parent: parent.map(str::to_owned),
        components,
        ..check_scene(vec![ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: Vec::new(),
        }])
        .objects
        .remove(0)
    }
}

/// What an object already holds: the kind, with what it needs to be valid.
fn held(kind: &str) -> Vec<ComponentInstance> {
    let agent = || part("held-agent", "nav_agent", json!({}));
    let body = || part("held-body", "rigid_body", json!({}));
    let one = |fields: Value| vec![part("held", kind, fields)];
    match kind {
        "ai_controller" => vec![agent(), part("held", kind, json!({}))],
        "behavior_tree" => vec![
            agent(),
            part(
                "held",
                kind,
                json!({"blackboard": [], "root": {"type": "wait", "seconds": 1}}),
            ),
        ],
        "vehicle" => vec![
            body(),
            part("held", kind, json!({"wheels": [{"object": "child"}]})),
        ],
        "animator" => one(json!({
            "binding": {"clip": "walk", "looping": true, "targets": {"hip": "child"}},
        })),
        "script" => one(json!({
            "binding": {"object_id": "o", "source_id": "code", "enabled": true, "properties": {}},
            "source_kind": "asset",
        })),
        "skin" => one(json!({"joints": ["child"], "inverse_bind_matrices": [vec![0.0; 16]]})),
        "camera" => {
            one(json!({"view": {"type": "transform_perspective", "vertical_fov_degrees": 60}}))
        }
        "foliage" => one(json!({"geometry": {"type": "cube"}, "placements": []})),
        "timeline" => one(json!({"audio": [{"time": 0.5, "source": "peer-sound"}]})),
        "joint" => one(json!({"connected_body": "peer"})),
        "two_bone_ik" => one(json!({"target": "peer"})),
        "look_at" => one(json!({"target": "peer"})),
        "camera_area" => one(json!({"target": "peer"})),
        "particle_system" => one(json!({
            "sub_emitters": [{"trigger": "death", "target": "child", "count": 4}],
        })),
        "decal" | "sprite_renderer" => one(json!({"texture": "picture"})),
        kind if kind.starts_with("ui_") && !matches!(kind, "ui_canvas" | "ui_rect") => vec![
            part("held-rect", "ui_rect", json!({})),
            part("held", kind, json!({})),
        ],
        _ => one(json!({})),
    }
}

/// The scene around the edited object `o`: a vehicle's wheel or a shed it can
/// be under, a child, and a peer other components name.
fn world(parent: Option<&str>, components: Vec<ComponentInstance>) -> ComponentScene {
    let mut scene = check_scene(vec![
        object(
            "car",
            None,
            vec![
                part("car-body", "rigid_body", json!({})),
                part(
                    "car-vehicle",
                    "vehicle",
                    json!({"wheels": [{"object": "wheel"}]}),
                ),
            ],
        ),
        object("wheel", Some("car"), Vec::new()),
        object("yard", None, Vec::new()),
        object("shed", Some("yard"), Vec::new()),
        object("o", parent, components),
        object("child", Some("o"), Vec::new()),
        object(
            "peer",
            None,
            vec![part("peer-sound", "audio_source", json!({}))],
        ),
    ]);
    scene.sources.clear();
    scene
}

fn small(scene: &ComponentScene, id: &str) -> Result<(), String> {
    validate_edited_object(id, &|id| {
        let object = scene.objects.iter().find(|object| object.id == id)?;
        Some(EditedObject {
            id: &object.id,
            parent: object.parent.as_deref(),
            components: object.components.iter().collect(),
        })
    })
    .map_err(|error| error.to_string())
}

fn whole(scene: &ComponentScene) -> Result<(), String> {
    scene
        .validate()
        .map(drop)
        .map_err(|error| error.to_string())
}

/// Every kind a script can add, beside every kind an object can hold, on a
/// free object and under a wheel: the small check says what the scene's own
/// check says, word for word.
#[test]
fn the_small_check_agrees_with_the_whole_scene_for_every_pair_of_kinds() {
    let mut refused = Vec::new();
    let mut tried = 0;
    for existing in COMPONENT_TYPES {
        let before = held(existing);
        // A Target Group cannot have a parent, a Two Bone IK needs two and a
        // body cannot be under a wheel: each kind is tried where it can be.
        let places: Vec<_> = [None, Some("shed"), Some("wheel")]
            .into_iter()
            .filter(|place| whole(&world(*place, before.clone())).is_ok())
            .collect();
        assert!(
            !places.is_empty(),
            "{existing}: {:?}",
            whole(&world(None, before))
        );
        for place in places {
            for added in RUNTIME_COMPONENTS {
                let mut components = before.clone();
                components.push(part("added", added, json!({})));
                let scene = world(place, components);
                let expected = whole(&scene);
                assert_eq!(small(&scene, "o"), expected, "{added} beside {existing}");
                tried += 1;
                if expected.is_err() {
                    refused.push(format!("{added}+{existing}"));
                }
            }
        }
    }
    assert!(tried > 900, "{tried}");
    for pair in [
        "rigid_body+rigid_body",
        "rigid_body+character_controller",
        "rigid_body+nav_agent",
        "nav_obstacle+nav_agent",
        "mesh_renderer+water",
        "mesh_renderer+decal",
        "decal+sprite_renderer",
        "collider+target_group",
        "look_at+look_at",
        "collider+audio_source",
    ] {
        assert!(refused.contains(&pair.to_owned()), "{pair}: {refused:?}");
    }
}

#[test]
fn the_small_check_follows_names_to_other_objects() {
    let ring = |target: &str| {
        part(
            "ring",
            "particle_system",
            json!({"sub_emitters": [{"trigger": "death", "target": target, "count": 1}]}),
        )
    };
    let mut scene = world(None, vec![ring("peer")]);
    assert_eq!(small(&scene, "o"), Ok(()));
    let peer = scene.objects.iter_mut().find(|o| o.id == "peer").unwrap();
    peer.components.push(part(
        "peer-ring",
        "particle_system",
        json!({"sub_emitters": [{"trigger": "death", "target": "o", "count": 1}]}),
    ));
    assert_eq!(small(&scene, "o"), whole(&scene));
    assert!(small(&scene, "o").unwrap_err().contains("lead back"));

    for (kind, fields) in [
        (
            "particle_system",
            json!({"sub_emitters": [{"trigger": "death", "target": "nobody", "count": 1}]}),
        ),
        ("look_at", json!({"target": "nobody"})),
        ("look_at", json!({"target": "o"})),
        ("look_at", json!({"parent_share": 0.5})),
        ("light", json!({"intensity": 99})),
        ("rigid_body", json!({"mass": 0})),
    ] {
        let scene = world(None, vec![part("added", kind, fields)]);
        assert!(whole(&scene).is_err(), "{kind}");
        assert_eq!(small(&scene, "o"), whole(&scene), "{kind}");
    }
}

/// A removal can break a rule too: a Vehicle keeps its Rigid Body.
#[test]
fn taking_a_vehicles_body_is_refused() {
    let mut scene = world(None, held("vehicle"));
    assert_eq!(small(&scene, "o"), Ok(()));
    let object = scene.objects.iter_mut().find(|o| o.id == "o").unwrap();
    object
        .components
        .retain(|component| component.id != "held-body");
    assert_eq!(small(&scene, "o"), whole(&scene));
    assert!(small(&scene, "o")
        .unwrap_err()
        .contains("needs a Dynamic Rigid Body"));
}

#[test]
fn carried_assets_are_those_a_scene_and_its_prefabs_use() {
    let mesh = |asset: &str| {
        part(
            "m",
            "mesh_renderer",
            json!({"geometry": {"type": "imported", "asset": asset}}),
        )
    };
    let mut prefab = check_scene(vec![object("root", None, vec![mesh("rocket")])]);
    prefab.id = "prefab".into();
    let mut scene = world(
        None,
        vec![
            mesh("rock"),
            part("p", "particle_system", json!({"texture": "smoke"})),
            part("l", "line_renderer", json!({"texture": "rope"})),
            part("t", "trail_renderer", json!({"texture": "tail"})),
            part("a", "audio_source", json!({"clip": "hum"})),
        ],
    );
    scene.runtime_prefabs.insert(
        "rocket-prefab".into(),
        crate::component_scene::RuntimePrefab::new("root", prefab).unwrap(),
    );
    let carried = CarriedAssets::of(&scene);
    for known in [
        mesh("rock"),
        mesh("rocket"),
        part("s", "sprite_renderer", json!({"texture": "smoke"})),
        part("l", "line_renderer", json!({"texture": "tail"})),
        part("t", "trail_renderer", json!({"texture": "rope"})),
        part("b", "audio_source", json!({"clip": "hum"})),
        part("c", "collider", json!({})),
    ] {
        assert_eq!(carried.missing(&known.kind), None);
    }
    for (unknown, says) in [
        (mesh("statue"), "mesh \"statue\" is not loaded"),
        (
            part("s", "sprite_renderer", json!({"texture": "logo"})),
            "texture \"logo\"",
        ),
        (
            part("l", "line_renderer", json!({"texture": "logo"})),
            "texture \"logo\"",
        ),
        (
            part("t", "trail_renderer", json!({"texture": "logo"})),
            "texture \"logo\"",
        ),
        (
            part("d", "decal", json!({"normal_texture": "bumps"})),
            "normal map \"bumps\"",
        ),
        (
            part(
                "b",
                "audio_source",
                json!({"clip": "hum", "clips": ["bang"]}),
            ),
            "sound \"bang\"",
        ),
    ] {
        let missing = carried.missing(&unknown.kind).unwrap();
        assert!(missing.starts_with(says), "{missing}");
    }
}
