//! Layers inside one Tilemap: the saved shapes, draw order and collision.
use super::*;
use crate::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};

fn three_layers() -> Tilemap {
    let mut map = Tilemap {
        texture: Some("tiles".into()),
        columns: 4,
        rows: 2,
        width: 3,
        height: 2,
        ..Tilemap::default()
    };
    map.layers = vec![
        TileLayer {
            collision: true,
            ..TileLayer::new("Ground")
        },
        TileLayer {
            order: 1,
            ..TileLayer::new("Decoration")
        },
        TileLayer {
            order: 3,
            visible: false,
            ..TileLayer::new("Foreground")
        },
    ];
    for (layer, cells) in [(0, [(0, 0, 1)]), (1, [(1, 0, 2)]), (2, [(2, 1, 3)])] {
        map.layers[layer].cells = map.painted(layer, cells).unwrap();
    }
    map
}

#[test]
fn three_layers_round_trip_under_layers_with_nothing_at_the_top() {
    let map = three_layers();
    map.validate("tiles").unwrap();
    let wire = serde_json::to_value(&map).unwrap();
    assert!(wire.get("cells").is_none() && wire.get("collision").is_none());
    assert_eq!(
        wire["layers"],
        serde_json::json!([
            {"name": "Ground", "cells": "AQAAAAAAAAAAAAAA", "collision": true},
            {"name": "Decoration", "cells": "AAACAAAAAAAAAAAA", "order": 1},
            {"name": "Foreground", "cells": "AAAAAAAAAAAAAAMA", "order": 3, "visible": false},
        ])
    );
    let back: Tilemap = serde_json::from_value(wire).unwrap();
    assert_eq!(back, map);
    assert_eq!(
        [back.cell(0, 0, 0), back.cell(1, 1, 0), back.cell(2, 2, 1)],
        [1, 2, 3]
    );
    // Cells at the top beside layers are refused, naming the conflict.
    let mut both = serde_json::to_value(&map).unwrap();
    both["collision"] = true.into();
    let error = serde_json::from_value::<Tilemap>(both)
        .unwrap_err()
        .to_string();
    assert!(error.contains("each layer"), "{error}");
}

#[test]
fn one_plain_layer_saves_in_the_shape_before_layers() {
    let mut map = three_layers();
    map.layers.truncate(1);
    map.layers[0].name = TileLayer::FIRST_NAME.into();
    let wire = serde_json::to_value(&map).unwrap();
    assert!(wire.get("layers").is_none(), "{wire}");
    assert_eq!(wire["cells"], "AQAAAAAAAAAAAAAA");
    assert_eq!(wire["collision"], true);
    assert_eq!(serde_json::from_value::<Tilemap>(wire).unwrap(), map);
    // A renamed, offset or hidden single layer keeps its settings in a list.
    for change in [
        (|l: &mut TileLayer| l.name = "Ground".into()) as fn(&mut TileLayer),
        |l| l.order = 2,
        |l| l.visible = false,
    ] {
        let mut changed = map.clone();
        change(&mut changed.layers[0]);
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["layers"].as_array().unwrap().len(), 1);
        assert_eq!(serde_json::from_value::<Tilemap>(wire).unwrap(), changed);
    }
}

#[test]
fn a_one_layer_map_writes_the_bytes_it_wrote_before_layers() {
    let mut map = three_layers();
    map.layers.truncate(1);
    map.layers[0].name = TileLayer::FIRST_NAME.into();
    map.one_way_tiles = vec![1];
    map.sorting_order = -2;
    // Field for field in the order the map was written before layers.
    assert_eq!(
        serde_json::to_string(&map).unwrap(),
        concat!(
            r#"{"texture":"tiles","columns":4,"rows":2,"cell_size":1.0,"#,
            r#""width":3,"height":2,"cells":"AQAAAAAAAAAAAAAA","collision":true,"#,
            r#""one_way_tiles":[1],"sorting_order":-2,"color":[1.0,1.0,1.0,1.0]}"#
        )
    );
}

#[test]
fn the_platformer_scenes_tilemaps_save_as_they_are_written() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/platformer-2d/platformer.scene.json")
        .canonicalize()
        .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let raw: serde_json::Value = serde_json::from_str(&text).unwrap();
    let scene = ComponentScene::read_json(text.as_bytes()).unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    let tilemaps = |scene: &serde_json::Value| -> Vec<serde_json::Value> {
        scene["scene"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|object| object["components"].as_array().unwrap().clone())
            .filter(|component| component["type"] == "tilemap")
            .collect()
    };
    let (mut before, after) = (tilemaps(&raw), tilemaps(&saved));
    // Colour is always written, as it was before layers.
    for map in &mut before {
        if map.get("color").is_none() {
            map["color"] = serde_json::json!([1.0, 1.0, 1.0, 1.0]);
        }
    }
    assert!(before.len() >= 2);
    assert_eq!(before, after);
}

#[test]
fn layers_are_validated_by_count_name_and_order() {
    let reject = |change: fn(&mut Tilemap), expected: &str| {
        let mut map = three_layers();
        change(&mut map);
        let error = map.validate("tiles").unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    };
    reject(|m| m.layers.clear(), "invalid layers");
    reject(
        |m| m.layers = vec![TileLayer::new("A"); 9],
        "invalid layers",
    );
    reject(|m| m.layers[1].name = "Ground".into(), "two layers named");
    reject(|m| m.layers[1].name = " ".into(), "needs a name");
    reject(|m| m.layers[1].name = "x".repeat(65), "at most 64");
    reject(|m| m.layers[1].order = 40_000, "layer order");
    reject(|m| m.layers[2].cells = TileCells::new(vec![1]), "cells");
    let map = three_layers();
    assert_eq!(map.layer_index(None), Ok(0));
    assert_eq!(map.layer_index(Some("Foreground")), Ok(2));
    let error = map.layer_index(Some("Sky")).unwrap_err();
    assert!(
        error.contains("\"Sky\"") && error.contains("Ground, Decoration, Foreground"),
        "{error}"
    );
    assert_eq!(map.free_layer_name(), "Layer 1");
}

#[test]
fn colliders_come_only_from_layers_with_collision_on() {
    let mut map = three_layers();
    // Ground (cell 0, 0) collides; Decoration (1, 0) and Foreground do not.
    let boxes = map.colliders();
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].0.offset, [0.5, 0.5, 0.0]);
    // A hidden layer still collides when its Collision is on.
    map.layers[2].collision = true;
    let offsets: Vec<_> = map.colliders().iter().map(|(b, _)| b.offset).collect();
    assert_eq!(offsets, [[0.5, 0.5, 0.0], [2.5, 1.5, 0.0]]);
    assert!(map.collides());
    // One-way tiles apply on each colliding layer.
    map.one_way_tiles = vec![3];
    let flags: Vec<_> = map.colliders().iter().map(|(_, up)| *up).collect();
    assert_eq!(flags, [false, true]);
    for layer in &mut map.layers {
        layer.collision = false;
    }
    assert!(map.colliders().is_empty() && !map.collides());
}

#[test]
fn a_sprite_between_two_layers_draws_between_them() {
    let mut map = three_layers();
    map.sorting_order = 4;
    map.layers[2].visible = true;
    let tiles = ComponentInstance {
        id: "level".into(),
        enabled: true,
        kind: Component::Tilemap(map),
    };
    // The runner sits at order 6: over Ground (4) and Decoration (5),
    // under Foreground (7).
    let runner = ComponentInstance {
        id: "runner".into(),
        enabled: true,
        kind: Component::SpriteRenderer(crate::sprite::SpriteRenderer {
            sorting_order: 6,
            ..Default::default()
        }),
    };
    let object = |id: &str, components| ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        transform: crate::Transform::default(),
        enabled: true,
        components,
    };
    let mut scene =
        ComponentScene::from_legacy(&crate::Session::new(crate::Scene::empty("l")).unwrap())
            .unwrap();
    scene.objects = vec![object("level", vec![tiles]), object("runner", vec![runner])];
    scene.validate().unwrap();
    let frame =
        crate::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    let sprites = frame.sprites().unwrap();
    let key = |material: &str| sprites.get(material).unwrap().sorting_order;
    let order = [
        key("tilemap.level"),
        key("tilemap.level#1"),
        key("sprite.runner"),
        key("tilemap.level#2"),
    ];
    assert_eq!(order, [4, 5, 6, 7]);
    // Three layer draws, first to last, each with its own mesh.
    let draws: Vec<_> = frame
        .scene()
        .objects
        .iter()
        .filter_map(|draw| draw.mesh.clone())
        .collect();
    assert_eq!(
        draws,
        ["tilemap.level", "tilemap.level#1", "tilemap.level#2"]
    );
    assert!(draws
        .iter()
        .all(|id| frame.generated_meshes().get(id).is_some()));
    // A hidden layer draws nothing.
    let Component::Tilemap(map) = &mut scene.objects[0].components[0].kind else {
        unreachable!()
    };
    map.layers[1].visible = false;
    let frame =
        crate::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
    assert!(frame.generated_meshes().get("tilemap.level#1").is_none());
    assert!(frame.generated_meshes().get("tilemap.level#2").is_some());
}

#[test]
fn resizing_keeps_every_layers_cells_by_position() {
    let mut map = three_layers();
    map.resize(4, 2);
    assert_eq!(
        [map.cell(0, 0, 0), map.cell(1, 1, 0), map.cell(2, 2, 1)],
        [1, 2, 3]
    );
    assert!(map.layers.iter().all(|l| l.cells.as_slice().len() == 8));
}
