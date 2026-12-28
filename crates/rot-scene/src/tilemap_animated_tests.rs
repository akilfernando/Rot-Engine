//! Animated tiles: the saved shape, validation and the frame game time picks.
use super::super::{TileCells, Tilemap};
use super::AnimatedTile;

/// A 4 by 2 sheet, a 3 by 2 map. Tile 1 animates through 5, 6 and 7.
fn water() -> Tilemap {
    let mut map = Tilemap {
        texture: Some("tiles".into()),
        columns: 4,
        rows: 2,
        width: 3,
        height: 2,
        animated_tiles: vec![AnimatedTile {
            tile: 1,
            frames: vec![5, 6, 7],
            fps: 4.0,
        }],
        ..Tilemap::default()
    };
    map.layers[0].cells = map.painted(0, [(0, 0, 1), (2, 1, 1), (1, 0, 2)]).unwrap();
    map
}

#[test]
fn an_animated_tile_saves_only_when_listed_and_round_trips() {
    let map = water();
    map.validate("pond").unwrap();
    let wire = serde_json::to_value(&map).unwrap();
    assert_eq!(
        wire["animated_tiles"],
        serde_json::json!([{"tile":1,"frames":[5,6,7],"fps":4.0}])
    );
    let back: Tilemap = serde_json::from_value(wire).unwrap();
    assert_eq!(back, map);
    // Without animated tiles the map saves exactly as before.
    let still = Tilemap {
        animated_tiles: Vec::new(),
        ..map.clone()
    };
    let text = serde_json::to_string(&still).unwrap();
    assert!(!text.contains("animated"), "{text}");
    assert_eq!(
        text,
        concat!(
            r#"{"texture":"tiles","columns":4,"rows":2,"cell_size":1.0,"width":3,"height":2,"#,
            r#""cells":"AQACAAAAAAAAAAEA","color":[1.0,1.0,1.0,1.0]}"#
        )
    );
    // Unknown fields in an entry are refused.
    let bad = r#"{"animated_tiles":[{"tile":1,"frames":[1],"fps":1.0,"speed":2}]}"#;
    assert!(serde_json::from_str::<Tilemap>(bad).is_err());
}

#[test]
fn each_validation_issue_is_refused_by_field() {
    let reject = |change: fn(&mut Tilemap)| {
        let mut map = water();
        change(&mut map);
        let error = map.validate("pond").unwrap_err().to_string();
        assert!(error.contains("pond has invalid animated_tiles"), "{error}");
    };
    // A frame outside the sheet's eight tiles, or the empty tile.
    reject(|map| map.animated_tiles[0].frames[1] = 9);
    reject(|map| map.animated_tiles[0].frames[1] = 0);
    // The standing tile outside the sheet, or empty.
    reject(|map| map.animated_tiles[0].tile = 9);
    reject(|map| map.animated_tiles[0].tile = 0);
    // An empty frame list.
    reject(|map| map.animated_tiles[0].frames.clear());
    // A tile listed twice.
    reject(|map| {
        let again = map.animated_tiles[0].clone();
        map.animated_tiles.push(again);
    });
    // Speed outside 0.1 to 240 frames a second, or not a number.
    reject(|map| map.animated_tiles[0].fps = 0.0);
    reject(|map| map.animated_tiles[0].fps = 241.0);
    reject(|map| map.animated_tiles[0].fps = f32::NAN);
    // Too many frames, or too many animated tiles.
    reject(|map| map.animated_tiles[0].frames = vec![2; Tilemap::MAX_TILE_FRAMES + 1]);
    reject(|map| {
        map.columns = 16;
        map.rows = 16;
        map.animated_tiles = (1..=Tilemap::MAX_ANIMATED_TILES as u16 + 1)
            .map(|tile| AnimatedTile {
                tile,
                frames: vec![tile],
                fps: 1.0,
            })
            .collect();
    });
    // At the limits it is fine; two tiles may share frames.
    let mut map = water();
    map.columns = 16;
    map.rows = 16;
    map.animated_tiles = (1..=Tilemap::MAX_ANIMATED_TILES as u16)
        .map(|tile| AnimatedTile {
            tile,
            frames: vec![200; Tilemap::MAX_TILE_FRAMES],
            fps: 240.0,
        })
        .collect();
    map.validate("pond").unwrap();
}

#[test]
fn game_time_picks_the_frame_and_wraps() {
    let item = &water().animated_tiles[0];
    // Four frames a second: a new frame every quarter second, three frames.
    let shown: Vec<_> = [0.0, 0.2, 0.25, 0.49, 0.5, 0.74, 0.75, 1.0, 10.0]
        .iter()
        .map(|&time| item.frame_at(time))
        .collect();
    assert_eq!(shown, [0, 0, 1, 1, 2, 2, 0, 1, 1]);
    // A frame is never outside the list, whatever the time.
    for time in [-0.3, 1e300, f64::NAN, f64::INFINITY] {
        assert!(item.frame_at(time) < 3, "{time}");
    }
}

#[test]
fn a_frames_texture_offset_moves_the_first_frame_onto_it() {
    let map = water();
    // Tiles 5, 6 and 7 are columns 0, 1 and 2 of the sheet's second row.
    assert_eq!(map.animated_uv(0, 0), [1.0, 1.0, 0.0, 0.0]);
    assert_eq!(map.animated_uv(0, 1), [1.0, 1.0, 0.25, 0.0]);
    assert_eq!(map.animated_uv(0, 2), [1.0, 1.0, 0.5, 0.0]);
    let mut up = map.clone();
    up.animated_tiles[0].frames = vec![6, 2];
    // Up a row and along none: the offset in sampled v is half the sheet.
    assert_eq!(up.animated_uv(0, 1), [1.0, 1.0, 0.0, -0.5]);
}

#[test]
fn a_smaller_sheet_drops_frames_and_tiles_past_it() {
    let mut map = water();
    map.animated_tiles.push(AnimatedTile {
        tile: 8,
        frames: vec![2],
        fps: 1.0,
    });
    map.animated_tiles.push(AnimatedTile {
        tile: 3,
        frames: vec![6, 7],
        fps: 1.0,
    });
    map.rows = 1;
    map.layers[0].cells = TileCells::new(vec![1, 2, 0, 0, 0, 1]);
    map.keep_fitting_animated_tiles();
    // Tile 1 keeps no frame and tile 8 left the sheet; tile 3 has none left.
    assert!(map.animated_tiles.is_empty(), "{:?}", map.animated_tiles);
    map.validate("pond").unwrap();
    let mut wide = water();
    wide.columns = 2;
    wide.animated_tiles[0].frames = vec![3, 4, 6];
    wide.keep_fitting_animated_tiles();
    assert_eq!(wide.animated_tiles[0].frames, [3, 4]);
}

fn object() -> crate::component_scene::ObjectNode {
    crate::component_scene::ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "pond".into(),
        name: "Pond".into(),
        parent: None,
        transform: crate::Transform::default(),
        enabled: true,
        components: Vec::new(),
    }
}

/// What the shader samples at each corner: (u, 1 - v).
fn sampled(mesh: &rot_assets::Mesh) -> Vec<[f32; 2]> {
    let uv = mesh.texcoords.as_ref().unwrap();
    uv.iter().map(|[u, v]| [*u, 1.0 - v]).collect()
}

#[test]
fn animated_cells_draw_apart_with_their_first_frame_inset() {
    let map = water();
    let sorting = Default::default();
    let draws = map.draws(&object(), "pond", &sorting);
    let ids: Vec<_> = draws
        .iter()
        .map(|draw| draw.object.mesh.clone().unwrap())
        .collect();
    assert_eq!(ids, ["tilemap.pond", "tilemap.pond~0"]);
    assert_eq!(draws[0].sort_key, draws[1].sort_key);
    // The still draw holds tile 2's cell; the animated one tile 1's two.
    assert_eq!(draws[0].mesh.vertices.len(), 4);
    assert_eq!(draws[1].mesh.vertices.len(), 8);
    let inset = 1.0 / 256.0;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
    // Tile 5, the first frame, is column 0 of row 1: its quad stays a
    // hair inside it, as a still tile's does.
    let corners = sampled(&draws[1].mesh);
    assert!(near(corners[0][0], inset / 4.0) && near(corners[0][1], (2.0 - inset) / 2.0));
    assert!(near(corners[2][0], (1.0 - inset) / 4.0) && near(corners[2][1], (1.0 + inset) / 2.0));
    // Moved by a frame's offset, the inset carries over: frame 2 is tile 7.
    let [_, _, du, dv] = map.animated_uv(0, 2);
    assert!(
        near(corners[0][0] + du, (2.0 + inset) / 4.0)
            && near(corners[0][1] + dv, (2.0 - inset) / 2.0)
    );
    assert_eq!(
        map.animated_draws("pond"),
        [("tilemap.pond~0".to_owned(), 0, 0)]
    );
    // Rule Tiles, collision and one-way tiles see the standing tile.
    assert_eq!(map.cell(0, 0, 0), 1);
}

#[test]
fn a_map_listing_an_unpainted_animated_tile_draws_as_without_it() {
    let mut listed = water();
    // Tiles 3 and 2 only; tile 1 is listed but painted nowhere.
    listed.layers[0].cells = TileCells::new(vec![3, 0, 0, 0, 2, 0]);
    let mut plain = Tilemap {
        animated_tiles: Vec::new(),
        ..listed.clone()
    };
    // Its own cells, so neither map reads the other's cached mesh.
    plain.layers[0].cells = TileCells::new(vec![3, 0, 0, 0, 2, 0]);
    let (a, b) = (listed.layer_mesh(0).unwrap(), plain.layer_mesh(0).unwrap());
    assert_eq!(
        (&a.vertices, &a.texcoords, &a.indices),
        (&b.vertices, &b.texcoords, &b.indices)
    );
    assert!(listed.animated_draws("pond").is_empty());
    assert_eq!(
        listed.draws(&object(), "pond", &Default::default()).len(),
        1
    );
}

#[test]
fn animated_meshes_rebuild_only_when_their_cells_or_first_frame_change() {
    let map = water();
    let sorting = Default::default();
    let mesh =
        |map: &Tilemap, index: usize| map.draws(&object(), "pond", &sorting)[index].mesh.clone();
    let (still, animated) = (mesh(&map, 0), mesh(&map, 1));
    // Speed and later frames do not change what is built.
    let mut faster = map.clone();
    faster.animated_tiles[0].fps = 12.0;
    faster.animated_tiles[0].frames.push(8);
    assert!(std::sync::Arc::ptr_eq(&still, &mesh(&faster, 0)));
    assert!(std::sync::Arc::ptr_eq(&animated, &mesh(&faster, 1)));
    // Another first frame rebuilds the layer's meshes.
    let mut first = map.clone();
    first.animated_tiles[0].frames = vec![8];
    assert!(!std::sync::Arc::ptr_eq(&animated, &mesh(&first, 1)));
    // Hiding the layer draws neither.
    let mut hidden = map.clone();
    hidden.layers[0].visible = false;
    assert!(hidden.draws(&object(), "pond", &sorting).is_empty());
    assert!(hidden.animated_draws("pond").is_empty());
}

#[test]
fn a_rule_tile_whose_piece_is_animated_shows_that_animation() {
    // A 4 by 4 sheet that is one rule tile block; a lone cell picks the
    // single piece at the block's bottom right, tile 16, which animates.
    let mut map = Tilemap {
        columns: 4,
        rows: 4,
        width: 3,
        height: 3,
        rule_tiles: vec![super::super::RuleTile {
            name: "ground".into(),
            tile: 1,
        }],
        animated_tiles: vec![AnimatedTile {
            tile: 16,
            frames: vec![13, 14],
            fps: 2.0,
        }],
        ..Tilemap::default()
    };
    map.layers[0].cells = map
        .painted_with_rules(0, [(1, 1, 1)], Some("ground"))
        .unwrap();
    map.validate("ground").unwrap();
    assert_eq!(map.cell(0, 1, 1), 16);
    let draws = map.draws(&object(), "ground", &Default::default());
    let ids: Vec<_> = draws
        .iter()
        .map(|d| d.object.mesh.clone().unwrap())
        .collect();
    assert_eq!(ids, ["tilemap.ground~0"]);
    // A neighbour joins it: both pick other pieces and stop animating.
    map.layers[0].cells = map
        .painted_with_rules(0, [(2, 1, 1)], Some("ground"))
        .unwrap();
    assert_eq!(map.rule_tile_of(map.cell(0, 1, 1)), Some(0));
    assert_ne!(map.cell(0, 1, 1), 16);
    assert!(map.animated_draws("ground").is_empty());
}
