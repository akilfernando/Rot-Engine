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
