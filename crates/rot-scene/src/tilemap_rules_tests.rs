use super::*;

/// A 5 × 5 map on a 4 × 6 sheet whose rule tile "ground" starts at tile 9:
/// the block fills sheet rows 2 to 5.
fn ground() -> Tilemap {
    Tilemap {
        columns: 4,
        rows: 6,
        width: 5,
        height: 5,
        rule_tiles: vec![RuleTile {
            name: "ground".into(),
            tile: 9,
        }],
        ..Tilemap::default()
    }
}

/// The tile at block row `row` (from the sheet's top) and `column`.
fn piece(row: u32, column: u32) -> u16 {
    ((2 + row) * 4 + column + 1) as u16
}

fn paint(tilemap: &Tilemap, edits: &[(u32, u32, u16)], rule: Option<&str>) -> Tilemap {
    let mut painted = tilemap.clone();
    painted.layers[0].cells = tilemap
        .painted_with_rules(0, edits.iter().copied(), rule)
        .unwrap();
    painted
}

fn square(x0: u32, y0: u32, side: u32) -> Vec<(u32, u32, u16)> {
    (y0..y0 + side)
        .flat_map(|y| (x0..x0 + side).map(move |x| (x, y, 1)))
        .collect()
}

#[test]
fn the_piece_table_matches_the_block_picture() {
    // Read each block position's connections from the picture: the 3 × 3
    // patch, the vertical strip on the right, the horizontal strip along
    // the bottom and the single tile in the corner.
    let mut seen = [false; 16];
    for row in 0..4u8 {
        for column in 0..4u8 {
            let (up, down, left, right) = match (row, column) {
                (3, 3) => (false, false, false, false),
                (_, 3) => (row > 0, row < 2, false, false),
                (3, _) => (false, false, column > 0, column < 2),
                _ => (row > 0, row < 2, column > 0, column < 2),
            };
            let mask = [(up, UP), (right, RIGHT), (down, DOWN), (left, LEFT)]
                .into_iter()
                .filter(|&(joined, _)| joined)
                .fold(0, |mask, (_, bit)| mask | bit);
            assert_eq!(PIECE[usize::from(mask)], row * 4 + column, "mask {mask}");
            assert!(!seen[usize::from(mask)], "mask {mask} twice");
            seen[usize::from(mask)] = true;
        }
    }
}

#[test]
fn one_painted_cell_picks_the_single_tile() {
    let tilemap = paint(&ground(), &[(2, 2, 1)], Some("ground"));
    assert_eq!(tilemap.cell(0, 2, 2), piece(3, 3));
    tilemap.validate("level").unwrap();
    // A row of three picks the horizontal strip; a column the vertical one.
    let row = paint(
        &ground(),
        &[(1, 0, 1), (2, 0, 1), (3, 0, 1)],
        Some("ground"),
    );
    assert_eq!(
        [row.cell(0, 1, 0), row.cell(0, 2, 0), row.cell(0, 3, 0)],
        [piece(3, 0), piece(3, 1), piece(3, 2)]
    );
    let column = paint(
        &ground(),
        &[(0, 1, 1), (0, 2, 1), (0, 3, 1)],
        Some("ground"),
    );
    assert_eq!(
        [
            column.cell(0, 0, 3),
            column.cell(0, 0, 2),
            column.cell(0, 0, 1)
        ],
        [piece(0, 3), piece(1, 3), piece(2, 3)]
    );
}

/// The 3 × 3 square at (1, 1), top row first as on the sheet.
fn patch(tilemap: &Tilemap) -> [[u16; 3]; 3] {
    [3, 2, 1].map(|y| [1, 2, 3].map(|x| tilemap.cell(0, x, y)))
}

#[test]
fn a_square_picks_corners_edges_and_centre_and_erasing_repicks_its_neighbours() {
    let block = paint(&ground(), &square(1, 1, 3), Some("ground"));
    // Map rows count up, so the top map row shows the block's top row.
    assert_eq!(
        patch(&block),
        [0, 1, 2].map(|row| [0, 1, 2].map(|column| piece(row, column)))
    );
    // Erasing the centre, plainly or with the rule tile armed, re-picks its
    // four neighbours and leaves the corners.
    for rule in [None, Some("ground")] {
        let holed = paint(&block, &[(2, 2, 0)], rule);
        assert_eq!(
            patch(&holed),
            [
                [piece(0, 0), piece(3, 1), piece(0, 2)],
                [piece(1, 3), 0, piece(1, 3)],
                [piece(2, 0), piece(3, 1), piece(2, 2)],
            ],
            "{rule:?}"
        );
        // Painting it back mends all four.
        assert_eq!(
            patch(&paint(&holed, &[(2, 2, 7)], Some("ground"))),
            patch(&block)
        );
    }
}

#[test]
fn plain_tiles_beside_a_rule_tile_are_untouched() {
    // Plain tile 1 sits left of the square before and after painting.
    let start = paint(&ground(), &[(0, 2, 1)], None);
    let block = paint(&start, &square(1, 1, 3), Some("ground"));
    assert_eq!(block.cell(0, 0, 2), 1);
    // The plain tile does not connect: the square's left edge stays an edge.
    assert_eq!(block.cell(0, 1, 2), piece(1, 0));
    // A plain tile painted beside the square is written as given and does
    // not change it.
    let beside = paint(&block, &[(4, 2, 2)], None);
    assert_eq!((beside.cell(0, 4, 2), patch(&beside)), (2, patch(&block)));
    // A tile from inside the block placed by hand is written as given and
    // counts as the rule tile: the edge beside it becomes a centre.
    let by_hand = paint(&block, &[(4, 2, piece(3, 3))], None);
    assert_eq!(by_hand.cell(0, 4, 2), piece(3, 3));
    assert_eq!(by_hand.cell(0, 3, 2), piece(1, 1));
}

#[test]
fn a_map_without_rule_tiles_paints_and_saves_as_before() {
    let mut plain = Tilemap {
        texture: Some("tiles".into()),
        columns: 4,
        rows: 2,
        width: 3,
        height: 2,
        ..Tilemap::default()
    };
    plain.layers[0].collision = true;
    let edits = [(0, 0, 1), (1, 0, 1), (2, 1, 8)];
    assert_eq!(
        plain.painted_with_rules(0, edits, None).unwrap(),
        plain.painted(0, edits).unwrap()
    );
    let mut painted = plain.clone();
    painted.layers[0].cells = plain.painted(0, edits).unwrap();
    let text = serde_json::to_string_pretty(&painted).unwrap();
    assert!(!text.contains("rule_tiles"), "{text}");
    let back: Tilemap = serde_json::from_str(&text).unwrap();
    assert_eq!(serde_json::to_string_pretty(&back).unwrap(), text);
    // With one, it saves under its own key and reads back.
    let ruled = paint(&ground(), &square(1, 1, 3), Some("ground"));
    let wire = serde_json::to_value(&ruled).unwrap();
    assert_eq!(
        wire["rule_tiles"],
        serde_json::json!([{"name": "ground", "tile": 9}])
    );
    assert_eq!(serde_json::from_value::<Tilemap>(wire).unwrap(), ruled);
    assert!(serde_json::from_str::<RuleTile>(r#"{"name":"a","tile":9,"x":1}"#).is_err());
}

#[test]
fn a_bad_rule_tile_is_refused_by_field_and_an_unknown_name_by_painting() {
    let reject = |rules: Vec<(&str, u16)>| {
        let tilemap = Tilemap {
            columns: 8,
            rows: 8,
            rule_tiles: rules
                .into_iter()
                .map(|(name, tile)| RuleTile {
                    name: name.into(),
                    tile,
                })
                .collect(),
            ..Tilemap::default()
        };
        tilemap.validate("level").map_err(|e| e.to_string())
    };
    // Two side by side on an 8-wide sheet fit.
    reject(vec![("a", 1), ("b", 5)]).unwrap();
    for bad in [
        vec![("a", 1), ("b", 2)],         // overlapping
        vec![("a", 1), ("b", 3 * 8 + 4)], // overlapping at a corner
        vec![("a", 6)],                   // off the sheet's right side
        vec![("a", 5 * 8 + 1)],           // off its bottom
        vec![("a", 0)],                   // no tile 0
        vec![("a", 1), ("a", 5)],         // duplicate name
        vec![("", 1)],                    // empty name
    ] {
        let error = reject(bad.clone()).unwrap_err();
        assert!(
            error.contains("level has invalid rule_tiles"),
            "{bad:?}: {error}"
        );
    }
    let long = "n".repeat(65);
    assert!(reject(vec![(&long, 1)]).unwrap_err().contains("rule_tiles"));
    let error = ground()
        .painted_with_rules(0, [(0, 0, 1)], Some("grass"))
        .unwrap_err();
    assert!(error.contains("no rule tile named \"grass\""), "{error}");
    // A map without rule tiles refuses a name too.
    let error = Tilemap::default()
        .painted_with_rules(0, [(0, 0, 1)], Some("ground"))
        .unwrap_err();
    assert!(error.contains("\"ground\""), "{error}");
}

#[test]
fn a_region_treats_a_rule_tiles_cells_as_one_tile() {
    let block = paint(&ground(), &square(1, 1, 3), Some("ground"));
    // Plain tile 2 beside the square is its own region.
    let block = paint(&block, &[(4, 2, 2)], None);
    let mut region = block.region(0, 2, 2, 100).unwrap();
    region.sort_unstable();
    assert_eq!(region, {
        let mut cells: Vec<_> = square(1, 1, 3)
            .into_iter()
            .map(|(x, y, _)| (x, y))
            .collect();
        cells.sort_unstable();
        cells
    });
    assert_eq!(block.region(0, 4, 2, 100).unwrap(), [(4, 2)]);
}

#[test]
fn the_platformer_samples_rule_tiled_platform_is_as_painting_picks_it() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/platformer-2d/platformer.scene.json");
    let scene =
        crate::component_scene::ComponentScene::read_json(std::fs::File::open(path).unwrap())
            .unwrap();
    let level = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|part| match &part.kind {
            crate::component_scene::Component::Tilemap(tilemap) if part.id == "level-tiles" => {
                Some(tilemap)
            }
            _ => None,
        })
        .unwrap();
    let platform: Vec<_> = (0..level.height)
        .flat_map(|y| (0..level.width).map(move |x| (x, y)))
        .filter(|&(x, y)| level.rule_tile_of(level.cell(0, x, y)).is_some())
        .map(|(x, y)| (x, y, 1))
        .collect();
    assert_eq!(platform.len(), 12, "Platform 1 is 6 by 2");
    let repainted = level
        .painted_with_rules(0, platform, Some("Platform"))
        .unwrap();
    assert_eq!(repainted, level.layers[0].cells);
}

#[test]
fn a_smaller_sheet_drops_rule_tiles_that_no_longer_fit() {
    let rule = |name: &str, tile| RuleTile {
        name: name.into(),
        tile,
    };
    let mut tilemap = Tilemap {
        columns: 8,
        rows: 4,
        rule_tiles: vec![rule("a", 1), rule("b", 5)],
        ..Tilemap::default()
    };
    tilemap.validate("level").unwrap();
    // Both blocks fill the sheet: no free block is left.
    assert_eq!(tilemap.free_rule_block(), None);
    tilemap.rule_tiles.pop();
    assert_eq!(tilemap.free_rule_block(), Some(5));
    tilemap.rule_tiles.push(rule("b", 5));
    // Six columns: "b" at tile 5 now starts in column 4 and runs off.
    tilemap.columns = 6;
    tilemap.keep_fitting_rule_tiles();
    assert_eq!(tilemap.rule_tiles, [rule("a", 1)]);
    tilemap.validate("level").unwrap();
    tilemap.rows = 3;
    tilemap.keep_fitting_rule_tiles();
    assert!(tilemap.rule_tiles.is_empty());
}
