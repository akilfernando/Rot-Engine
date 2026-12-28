use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::json;

/// A demo scene with a selected 16 by 8 Tilemap on a 4 by 2 sheet.
fn editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
    let path = folder.path().join("scene.scene.json");
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    let revision = editor.session.revision();
    editor.command(Action::CreateTilemap);
    assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
    let mut object = editor.session.scene().objects.last().unwrap().clone();
    assert_eq!(object.name, "Tilemap");
    let Component::Tilemap(tilemap) = &mut object.components[0].kind else {
        panic!("a Tilemap")
    };
    assert_eq!((tilemap.width, tilemap.height), (16, 8));
    assert!(tilemap.layers[0].cells.is_empty());
    (tilemap.columns, tilemap.rows) = (4, 2);
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
    editor
}

fn tilemap(editor: &ComponentWorkspace) -> (String, String, Tilemap) {
    let object = editor.session.scene().objects.last().unwrap();
    let Component::Tilemap(tilemap) = &object.components[0].kind else {
        panic!("a Tilemap")
    };
    (
        object.id.clone(),
        object.components[0].id.clone(),
        tilemap.clone(),
    )
}

#[test]
fn a_stroke_is_one_undo_entry_written_on_release_and_escape_cancels_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (_, component, _) = tilemap(&editor);
    editor.command(Action::PaintTiles);
    assert!(editor.tile_tool.owner.is_some(), "Paint Tiles is armed");
    editor.tile_tool.tile = 3;
    let revision = editor.session.revision();
    editor.stroke_tile(&component, 0, (0, 0));
    editor.stroke_tile(&component, 0, (3, 0));
    editor.stroke_tile(&component, 0, (3, 2));
    assert_eq!(
        editor.session.revision(),
        revision,
        "nothing while dragging"
    );
    assert!(editor.authored_edit_pending(), "MCP waits for the stroke");
    editor.finish_tile_stroke();
    assert_eq!(
        editor.session.revision(),
        revision + 1,
        "one edit on release"
    );
    assert_eq!(editor.session.history_label(true), Some("Paint Tiles"));
    let (_, _, painted) = tilemap(&editor);
    for (x, y) in [(0, 0), (1, 0), (2, 0), (3, 0), (3, 1), (3, 2)] {
        assert_eq!(
            painted.cell(0, x, y),
            3,
            "({x}, {y}) joined into the stroke"
        );
    }
    assert_eq!(
        painted.layers[0]
            .cells
            .as_slice()
            .iter()
            .filter(|&&c| c != 0)
            .count(),
        6
    );

    editor.stroke_tile(&component, 0, (5, 5));
    editor.escape_tile_tool();
    assert!(
        editor.tile_tool.owner.is_some(),
        "Escape drops only the stroke"
    );
    editor.finish_tile_stroke();
    assert_eq!(
        editor.session.revision(),
        revision + 1,
        "a cancelled stroke writes nothing"
    );
    editor.escape_tile_tool();
    assert!(
        editor.tile_tool.owner.is_none(),
        "a second Escape puts the brush away"
    );

    editor.command(Action::EraseTiles);
    editor.stroke_tile(&component, 0, (1, 0));
    editor.stroke_tile(&component, 0, (2, 0));
    editor.finish_tile_stroke();
    assert_eq!(editor.session.history_label(true), Some("Erase Tiles"));
    let (_, _, erased) = tilemap(&editor);
    assert_eq!(
        (
            erased.cell(0, 0, 0),
            erased.cell(0, 1, 0),
            erased.cell(0, 2, 0)
        ),
        (3, 0, 0)
    );

    editor.command(Action::Undo);
    assert_eq!(tilemap(&editor).2.cell(0, 1, 0), 3);
    editor.command(Action::Undo);
    assert!(tilemap(&editor).2.layers[0].cells.is_empty());
}

#[test]
fn mcp_paints_cells_and_fills_as_one_guarded_edit_and_pages_rows() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    let mcp = |editor: &mut ComponentWorkspace, fields: serde_json::Value| {
        let mut edit =
            json!({"operation":"paint_tiles","object_id":owner,"component_id":component});
        edit.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[edit],
            }),
        )
    };
    let revision = editor.session.revision();
    let painted = mcp(&mut editor, json!({"fill":[0,0,15,0,1],"cells":[[2,3,8]]}));
    assert_eq!(painted["ok"], true, "{painted}");
    assert_eq!(painted["result"]["painted_count"], 17);
    assert_eq!(editor.session.revision(), revision + 1);
    let (_, _, map) = tilemap(&editor);
    assert_eq!(
        (map.cell(0, 15, 0), map.cell(0, 2, 3), map.cell(0, 2, 2)),
        (1, 8, 0)
    );

    for (fields, field) in [
        (json!({"cells":[[0,0,9]]}), "Tile 9"),
        (json!({"cells":[[16,0,1]]}), "Cell (16, 0)"),
        (json!({"cells":[[0,0]]}), "(cells)"),
        (json!({"cells":vec![json!([0, 0, 1]); 4097]}), "(cells)"),
        (json!({"fill":[3,0,1,0,1]}), "(fill)"),
        (json!({"fill":[0,0,0,0,70000]}), "(fill)"),
        (json!({}), "(edit)"),
    ] {
        let refused = mcp(&mut editor, fields);
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused.to_string().contains(field),
            "{refused} names {field}"
        );
    }
    assert_eq!(
        editor.session.revision(),
        revision + 1,
        "refusals change nothing"
    );

    let unchanged = mcp(&mut editor, json!({"cells":[[0,0,1]]}));
    assert_eq!(unchanged["result"]["changed"], false, "{unchanged}");

    let page = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":owner,"component_id":component}),
    );
    let result = &page["result"];
    assert_eq!(
        (result["width"].clone(), result["height"].clone()),
        (json!(16), json!(8))
    );
    let rows = result["component"]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 8, "{page}");
    assert_eq!(rows[0], json!(vec![1; 16]));
    assert_eq!(rows[3][2], 8);
    assert!(result["component"].get("cells").is_none(), "{page}");
    assert_eq!(result["next_placements_offset"], serde_json::Value::Null);

    editor.command(Action::Undo);
    assert!(
        tilemap(&editor).2.layers[0].cells.is_empty(),
        "one Undo removes the paint"
    );
}

#[test]
fn inspect_pages_wide_maps_under_4096_cells() {
    let object = ObjectNode {
        id: "map".into(),
        name: "Map".into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Default::default(),
        components: Vec::new(),
    };
    let tilemap = Tilemap {
        width: 256,
        height: 20,
        ..Tilemap::default()
    };
    let component = ComponentInstance {
        id: "tiles".into(),
        enabled: true,
        kind: Component::Tilemap(tilemap.clone()),
    };
    let first = inspect(&object, &component, &tilemap, 0).unwrap();
    assert_eq!(first["component"]["rows"].as_array().unwrap().len(), 16);
    assert_eq!(first["next_placements_offset"], "16");
    let last = inspect(&object, &component, &tilemap, 16).unwrap();
    assert_eq!(last["component"]["rows"].as_array().unwrap().len(), 4);
    assert_eq!(last["next_placements_offset"], serde_json::Value::Null);
    assert!(inspect(&object, &component, &tilemap, 21).is_none());
}

#[test]
fn the_cursor_ray_finds_the_cell_on_a_moved_map() {
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
    let view = DMat4::look_at_rh(DVec3::new(0.0, 0.0, 10.0), DVec3::ZERO, DVec3::Y);
    let matrix = DMat4::orthographic_rh(-10.0, 10.0, -5.0, 5.0, 0.1, 100.0) * view;
    let projector = Projector {
        matrix,
        inverse: matrix.inverse(),
        rect,
    };
    let tilemap = Tilemap {
        cell_size: 0.5,
        ..Tilemap::default()
    };
    let world = DMat4::from_translation(DVec3::new(-2.0, -1.0, 0.0));
    // World (0.3, 0.2) is local (2.3, 1.2): column 4, row 2.
    let point = egui::pos2(100.0 + 0.3 * 10.0, 50.0 - 0.2 * 10.0);
    assert_eq!(cell_at(projector, point, world, &tilemap), Some((4, 2)));
    // Left of the map's origin is off the grid.
    let outside = egui::pos2(100.0 - 2.5 * 10.0, 50.0);
    assert_eq!(cell_at(projector, outside, world, &tilemap), None);
}

#[test]
fn a_line_between_cells_has_no_gaps() {
    let cells: Vec<_> = line((0, 0), (4, 2)).collect();
    assert_eq!(cells.first(), Some(&(0, 0)));
    assert_eq!(cells.last(), Some(&(4, 2)));
    for pair in cells.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1);
    }
}

#[test]
fn box_and_fill_are_one_undo_step_each_with_the_brush_or_the_eraser() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    let painted = |editor: &ComponentWorkspace, tile: u16| {
        let map = tilemap(editor).2;
        map.layers[0]
            .cells
            .as_slice()
            .iter()
            .filter(|&&c| c == tile)
            .count()
    };
    editor.command(Action::PaintTiles);
    editor.tile_tool.shape = Shape::Box;
    editor.tile_tool.tile = 2;
    let revision = editor.session.revision();
    // A Box drag keeps only its corners: the rectangle is where it ends.
    editor.stroke_tile(&component, 0, (1, 1));
    editor.stroke_tile(&component, 0, (6, 2));
    editor.stroke_tile(&component, 0, (4, 3));
    assert_eq!(
        editor.session.revision(),
        revision,
        "nothing while dragging"
    );
    editor.finish_tile_stroke();
    assert_eq!(
        editor.session.revision(),
        revision + 1,
        "one edit on release"
    );
    assert_eq!(editor.session.history_label(true), Some("Paint Tiles"));
    let boxed = tilemap(&editor).2;
    assert_eq!(painted(&editor, 2), 4 * 3);
    assert_eq!(
        (
            boxed.cell(0, 1, 1),
            boxed.cell(0, 4, 3),
            boxed.cell(0, 5, 2)
        ),
        (2, 2, 0)
    );

    // Fill paints the empty cells joined to the clicked one: all but the box.
    editor.tile_tool.shape = Shape::Fill;
    editor.tile_tool.tile = 3;
    editor.fill_tiles(&owner, &component, 0, (0, 0));
    assert_eq!(editor.session.revision(), revision + 2, "one edit per Fill");
    assert_eq!(painted(&editor, 3), 16 * 8 - 12);
    assert_eq!(painted(&editor, 2), 12);

    // Fill with the eraser clears only the box's joined cells.
    editor.command(Action::EraseTiles);
    assert_eq!(editor.tile_tool.shape, Shape::Fill, "the shape stays");
    editor.fill_tiles(&owner, &component, 0, (2, 2));
    assert_eq!(editor.session.revision(), revision + 3);
    assert_eq!(editor.session.history_label(true), Some("Erase Tiles"));
    assert_eq!((painted(&editor, 2), painted(&editor, 0)), (0, 12));

    // A Box with the eraser.
    editor.tile_tool.shape = Shape::Box;
    editor.stroke_tile(&component, 0, (0, 0));
    editor.stroke_tile(&component, 0, (15, 0));
    editor.finish_tile_stroke();
    assert_eq!(editor.session.revision(), revision + 4);
    assert_eq!(painted(&editor, 0), 12 + 16);

    // Each Undo takes back one of the four edits.
    editor.command(Action::Undo);
    assert_eq!((painted(&editor, 0), painted(&editor, 3)), (12, 116));
    editor.command(Action::Undo);
    assert_eq!((painted(&editor, 2), painted(&editor, 3)), (12, 116));
    editor.command(Action::Undo);
    assert_eq!((painted(&editor, 2), painted(&editor, 3)), (12, 0));
    editor.command(Action::Undo);
    assert!(
        tilemap(&editor).2.layers[0].cells.is_empty(),
        "the last removes the box"
    );
}

#[test]
fn mcp_flood_fills_like_the_palette_and_is_checked() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    let mcp = |editor: &mut ComponentWorkspace, fields: serde_json::Value| {
        let mut edit =
            json!({"operation":"paint_tiles","object_id":owner,"component_id":component});
        edit.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[edit],
            }),
        )
    };
    let revision = editor.session.revision();
    // A wall down column 5 splits the map; flood fills the left side only.
    let wall = mcp(&mut editor, json!({"fill":[5,0,5,7,1]}));
    assert_eq!(wall["ok"], true, "{wall}");
    let flooded = mcp(&mut editor, json!({"flood":[0,0,4]}));
    assert_eq!(flooded["ok"], true, "{flooded}");
    assert_eq!(flooded["result"]["painted_count"], 8 + 5 * 8);
    assert_eq!(editor.session.revision(), revision + 2, "one edit each");
    let (_, _, map) = tilemap(&editor);
    assert_eq!(
        (map.cell(0, 4, 7), map.cell(0, 5, 3), map.cell(0, 6, 0)),
        (4, 1, 0)
    );
    for (fields, field) in [
        (json!({"flood":[16,0,1]}), "outside"),
        (json!({"flood":[0,0,9]}), "Tile 9"),
        (json!({"flood":[0,0]}), "(flood)"),
        (json!({"flood":[0,0,1],"cells":[[0,0,1]]}), "(edit)"),
    ] {
        let refused = mcp(&mut editor, fields);
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused.to_string().contains(field),
            "{refused} names {field}"
        );
    }
    assert_eq!(
        editor.session.revision(),
        revision + 2,
        "refusals change nothing"
    );
    editor.command(Action::Undo);
    assert_eq!(
        tilemap(&editor).2.cell(0, 0, 0),
        0,
        "one Undo takes back the flood"
    );
}

/// The demo Tilemap on a 4 by 6 sheet whose rule tile "ground" is the 4 by
/// 4 block from tile 9: sheet rows 2 to 5.
fn ruled_editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
    let mut editor = editor(folder);
    let mut object = editor.session.scene().objects.last().unwrap().clone();
    let Component::Tilemap(tilemap) = &mut object.components[0].kind else {
        panic!("a Tilemap")
    };
    tilemap.rows = 6;
    tilemap.rule_tiles = vec![rot_scene::tilemap::RuleTile {
        name: "ground".into(),
        tile: 9,
    }];
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
    editor
}

/// The tile at block row `row` (from the sheet's top) and `column`.
fn piece(row: u32, column: u32) -> u16 {
    ((2 + row) * 4 + column + 1) as u16
}

#[test]
fn a_rule_tile_stroke_is_one_undo_step_that_restores_every_neighbour() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = ruled_editor(&folder);
    let (_, component, _) = tilemap(&editor);
    editor.command(Action::PaintTiles);
    editor.tile_tool.rule = Some("ground".into());
    // A Box from (1, 1) to (3, 3) picks corners, edges and centre.
    editor.tile_tool.shape = Shape::Box;
    editor.stroke_tile(&component, 0, (1, 1));
    editor.stroke_tile(&component, 0, (3, 3));
    editor.finish_tile_stroke();
    let square = tilemap(&editor).2;
    assert_eq!(
        [3, 2, 1].map(|y| [1, 2, 3].map(|x| square.cell(0, x, y))),
        [0, 1, 2].map(|row| [0, 1, 2].map(|column| piece(row, column)))
    );
    // A brush stroke out of the right edge: the edge it leaves from becomes
    // a centre, and its own cells end in the strip's right end.
    editor.tile_tool.shape = Shape::Brush;
    let revision = editor.session.revision();
    editor.stroke_tile(&component, 0, (4, 2));
    editor.stroke_tile(&component, 0, (6, 2));
    editor.finish_tile_stroke();
    assert_eq!(editor.session.revision(), revision + 1, "one edit");
    assert_eq!(editor.session.history_label(true), Some("Paint Tiles"));
    let grown = tilemap(&editor).2;
    assert_eq!(
        (
            grown.cell(0, 3, 2),
            grown.cell(0, 5, 2),
            grown.cell(0, 6, 2)
        ),
        (piece(1, 1), piece(3, 1), piece(3, 2))
    );
    // The eraser takes out the centre; its four neighbours pick again.
    editor.command(Action::EraseTiles);
    editor.stroke_tile(&component, 0, (2, 2));
    editor.finish_tile_stroke();
    let holed = tilemap(&editor).2;
    assert_eq!(holed.cell(0, 2, 3), piece(3, 1));
    assert_eq!(holed.cell(0, 1, 2), piece(1, 3));
    // One Undo each puts every neighbour back as it was.
    editor.command(Action::Undo);
    assert_eq!(tilemap(&editor).2.layers[0].cells, grown.layers[0].cells);
    editor.command(Action::Undo);
    assert_eq!(tilemap(&editor).2.layers[0].cells, square.layers[0].cells);
}

#[test]
fn fill_treats_a_rule_tiles_cells_as_one_tile() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = ruled_editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    editor.command(Action::PaintTiles);
    // Fill the empty map with the rule tile: one block of 16 by 8.
    editor.tile_tool.rule = Some("ground".into());
    editor.tile_tool.shape = Shape::Fill;
    editor.fill_tiles(&owner, &component, 0, (0, 0));
    let filled = tilemap(&editor).2;
    assert_eq!(
        (
            filled.cell(0, 0, 7),
            filled.cell(0, 5, 4),
            filled.cell(0, 15, 0)
        ),
        (piece(0, 0), piece(1, 1), piece(2, 2))
    );
    // A plain Fill from the centre reaches every edge and corner too.
    editor.tile_tool.rule = None;
    editor.tile_tool.tile = 2;
    let revision = editor.session.revision();
    editor.fill_tiles(&owner, &component, 0, (5, 4));
    assert_eq!(editor.session.revision(), revision + 1);
    assert!(tilemap(&editor).2.layers[0]
        .cells
        .as_slice()
        .iter()
        .all(|&cell| cell == 2));
}

#[test]
fn mcp_paints_with_a_rule_tile_and_refuses_an_unknown_name() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = ruled_editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    let mcp = |editor: &mut ComponentWorkspace, fields: serde_json::Value| {
        let mut edit =
            json!({"operation":"paint_tiles","object_id":owner,"component_id":component});
        edit.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[edit],
            }),
        )
    };
    let revision = editor.session.revision();
    // Any non-zero tile means the rule tile.
    let row = mcp(
        &mut editor,
        json!({"rule_tile":"ground","fill":[0,0,2,0,1],"cells":[[1,1,7]]}),
    );
    assert_eq!(row["ok"], true, "{row}");
    let map = tilemap(&editor).2;
    assert_eq!(
        [
            map.cell(0, 0, 0),
            map.cell(0, 1, 0),
            map.cell(0, 2, 0),
            map.cell(0, 1, 1)
        ],
        [piece(3, 0), piece(2, 1), piece(3, 2), piece(0, 3)]
    );
    // A flood with the rule tile takes five fields.
    let flood = mcp(&mut editor, json!({"rule_tile":"ground","flood":[5,5,1]}));
    assert_eq!(flood["ok"], true, "{flood}");
    assert_eq!(editor.session.revision(), revision + 2, "one edit each");
    for (fields, field) in [
        (
            json!({"rule_tile":"grass","cells":[[0,0,1]]}),
            "no rule tile named \\\"grass\\\"",
        ),
        (json!({"rule_tile":3,"cells":[[0,0,1]]}), "(rule_tile)"),
        (json!({"rule_tile":"ground"}), "(edit)"),
    ] {
        let refused = mcp(&mut editor, fields);
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused.to_string().contains(field),
            "{refused} names {field}"
        );
    }
    assert_eq!(
        editor.session.revision(),
        revision + 2,
        "refusals change nothing"
    );
}

/// The demo Tilemap with layers Ground, Decoration and Foreground, the
/// last hidden, through the Layers list's own edits.
fn layered_editor(folder: &tempfile::TempDir) -> ComponentWorkspace {
    use layers::LayerEdit;
    let mut editor = editor(folder);
    let (owner, component, _) = tilemap(&editor);
    for edit in [
        LayerEdit::Rename(0, "Ground".into()),
        LayerEdit::Add,
        LayerEdit::Rename(1, "Decoration".into()),
        LayerEdit::Add,
        LayerEdit::Rename(2, "Foreground".into()),
        LayerEdit::Order(2, 2),
        LayerEdit::Show(2, false),
    ] {
        let revision = editor.session.revision();
        editor
            .edit_tile_layers(&owner, &component, edit, revision)
            .unwrap();
        assert_eq!(editor.session.revision(), revision + 1, "one Undo step");
    }
    editor
}

#[test]
fn layer_edits_are_one_undo_step_each_and_pick_the_layer() {
    use layers::LayerEdit;
    let folder = tempfile::tempdir().unwrap();
    let mut editor = layered_editor(&folder);
    let (owner, component, map) = tilemap(&editor);
    let names: Vec<_> = map.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Ground", "Decoration", "Foreground"]);
    assert_eq!((map.layers[2].order, map.layers[2].visible), (2, false));
    assert_eq!(editor.tile_tool.layer, 2, "the last edit picks its layer");
    assert_eq!(
        editor.session.history_label(true),
        Some("Edit Tilemap Layers")
    );
    // Moving a layer keeps its cells and the pick follows it.
    let revision = editor.session.revision();
    editor
        .edit_tile_layers(&owner, &component, LayerEdit::Move(2, 0), revision)
        .unwrap();
    assert_eq!(tilemap(&editor).2.layers[0].name, "Foreground");
    assert_eq!(editor.tile_tool.layer, 0);
    assert_eq!(editor.session.history_label(true), Some("Move Up"));
    editor.command(Action::Undo);
    assert_eq!(tilemap(&editor).2.layers[2].name, "Foreground");
    // A name another layer has is refused and changes nothing.
    let revision = editor.session.revision();
    let taken = editor.edit_tile_layers(
        &owner,
        &component,
        LayerEdit::Rename(1, "Ground".into()),
        revision,
    );
    assert!(taken.is_err());
    assert_eq!(editor.session.revision(), revision);
    // Undo walks back through every layer edit to the one plain layer.
    for _ in 0..7 {
        editor.command(Action::Undo);
    }
    let plain = tilemap(&editor).2;
    assert_eq!(plain.layers.len(), 1);
    assert_eq!(plain.layers[0].name, "Layer 1");
}

#[test]
fn a_stroke_paints_the_picked_layer_only_in_one_undo_step() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = layered_editor(&folder);
    let (_, component, _) = tilemap(&editor);
    editor.command(Action::PaintTiles);
    editor.tile_tool.pick_layer(1);
    editor.tile_tool.tile = 2;
    let revision = editor.session.revision();
    editor.stroke_tile(&component, 1, (0, 0));
    editor.stroke_tile(&component, 1, (3, 0));
    editor.finish_tile_stroke();
    assert_eq!(editor.session.revision(), revision + 1, "one edit");
    let map = tilemap(&editor).2;
    assert_eq!(
        (0..4).map(|x| map.cell(1, x, 0)).collect::<Vec<_>>(),
        [2; 4]
    );
    assert!(map.layers[0].cells.is_empty() && map.layers[2].cells.is_empty());
    // A Fill on Ground leaves Decoration's row alone.
    editor.tile_tool.tile = 1;
    let (owner, component, _) = tilemap(&editor);
    editor.fill_tiles(&owner, &component, 0, (0, 0));
    let filled = tilemap(&editor).2;
    assert_eq!(filled.cell(0, 0, 0), 1);
    assert_eq!(filled.cell(1, 0, 0), 2);
    assert_eq!(filled.cell(1, 5, 5), 0);
    // The hidden Foreground refuses paint, naming the reason.
    let revision = editor.session.revision();
    editor.stroke_tile(&component, 2, (0, 0));
    editor.finish_tile_stroke();
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(
        editor.error.as_deref(),
        Some("Foreground is hidden. Show it to paint.")
    );
    editor.command(Action::Undo);
    assert!(tilemap(&editor).2.layers[0].cells.is_empty());
    assert_eq!(tilemap(&editor).2.cell(1, 3, 0), 2, "Undo takes one edit");
}

#[test]
fn mcp_paints_a_layer_by_name_and_refuses_an_unknown_one() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = layered_editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    let mcp = |editor: &mut ComponentWorkspace, fields: serde_json::Value| {
        let mut edit =
            json!({"operation":"paint_tiles","object_id":owner,"component_id":component});
        edit.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[edit],
            }),
        )
    };
    let revision = editor.session.revision();
    let named = mcp(&mut editor, json!({"layer":"Decoration","cells":[[1,1,3]]}));
    assert_eq!(named["ok"], true, "{named}");
    let first = mcp(&mut editor, json!({"fill":[0,0,1,0,1]}));
    assert_eq!(first["ok"], true, "{first}");
    let map = tilemap(&editor).2;
    assert_eq!(
        (map.cell(1, 1, 1), map.cell(0, 1, 1), map.cell(0, 1, 0)),
        (3, 0, 1),
        "no name means the first layer"
    );
    for (fields, expected) in [
        (
            json!({"layer":"Sky","cells":[[0,0,1]]}),
            "no layer named \\\"Sky\\\"",
        ),
        (json!({"layer":"Foreground","cells":[[0,0,1]]}), "hidden"),
        (json!({"layer":4,"cells":[[0,0,1]]}), "(layer)"),
    ] {
        let refused = mcp(&mut editor, fields);
        assert_eq!(refused["ok"], false, "{refused}");
        assert!(
            refused.to_string().contains(expected),
            "{refused} names {expected}"
        );
    }
    assert_eq!(editor.session.revision(), revision + 2);
    // Inspect gives each layer its own rows.
    let page = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":owner,"component_id":component}),
    );
    let layers = page["result"]["component"]["layers"].as_array().unwrap();
    assert_eq!(layers[1]["name"], "Decoration");
    assert_eq!(layers[1]["rows"][1][1], 3);
    assert_eq!(layers[0]["rows"][0][0], 1);
    assert!(layers.iter().all(|layer| layer.get("cells").is_none()));
}

/// The whole editor drawn once, with each accessible name and its rect.
fn labels(
    ctx: &egui::Context,
    editor: &mut ComponentWorkspace,
    time: f64,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Rect)> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 2400.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, true);
        },
    );
    output.textures_delta.clear();
    output
        .platform_output
        .accesskit_update
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let b = node.bounds()?;
                    let rect = egui::Rect::from_min_max(
                        egui::pos2(b.x0 as f32, b.y0 as f32),
                        egui::pos2(b.x1 as f32, b.y1 as f32),
                    );
                    Some((node.label()?.to_owned(), rect))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn animated_tiles_are_added_and_framed_from_the_palette_one_undo_step_each() {
    use crate::scene_editor::graph_canvas::tests::press;
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    crate::editor_theme::configure(&ctx);
    let time = std::cell::Cell::new(0.0);
    let frame = |editor: &mut ComponentWorkspace, events| {
        time.set(time.get() + 1.0 / 60.0);
        labels(&ctx, editor, time.get(), events)
    };
    // Click the control with this exact name, wherever it is drawn.
    let click = |editor: &mut ComponentWorkspace, name: &str| {
        let shown = frame(editor, Vec::new());
        let (_, rect) = shown
            .iter()
            .find(|(label, _)| label == name)
            .unwrap_or_else(|| panic!("no {name} among {shown:?}"))
            .clone();
        let at = rect.center();
        frame(editor, vec![egui::Event::PointerMoved(at)]);
        frame(editor, vec![press(at, true, egui::Modifiers::NONE)]);
        frame(editor, vec![press(at, false, egui::Modifiers::NONE)]);
    };
    let start = editor.session.revision();
    // Pick tile 3 in the palette and animate it.
    click(&mut editor, "Tile 3");
    assert_eq!(editor.tile_tool.tile, 3);
    click(&mut editor, "Add Animated Tile");
    assert_eq!(editor.session.revision(), start + 1, "one Undo step");
    assert_eq!(
        editor.session.history_label(true),
        Some("Add Animated Tile")
    );
    let (_, _, map) = tilemap(&editor);
    assert_eq!(map.animated_tiles.len(), 1);
    assert_eq!(
        (map.animated_tiles[0].tile, &map.animated_tiles[0].frames),
        (3, &vec![3])
    );
    // Pick frames from the sheet: tile 7, then tile 8, after the first.
    for tile in [7, 8] {
        click(&mut editor, &format!("Tile {tile}"));
        click(&mut editor, "Add Frame");
    }
    assert_eq!(editor.session.revision(), start + 3);
    assert_eq!(editor.session.history_label(true), Some("Add Frame"));
    assert_eq!(tilemap(&editor).2.animated_tiles[0].frames, [3, 7, 8]);
    // The palette marks the animated tile by name; the others stay plain.
    let shown = frame(&mut editor, Vec::new());
    let names: Vec<_> = shown.iter().map(|(label, _)| label.as_str()).collect();
    assert!(names.contains(&"Tile 3, animated"), "{names:?}");
    assert!(names.contains(&"Animated Tile 3"), "{names:?}");
    assert!(names.contains(&"Tile 7") && !names.contains(&"Tile 3"));
    // Tile 3 already animates: Add Animated Tile is off while it is picked.
    click(&mut editor, "Tile 3, animated");
    click(&mut editor, "Add Animated Tile");
    assert_eq!(editor.session.revision(), start + 3);
    // Each step undoes alone, and the saved scene has no list after all.
    editor.command(Action::Undo);
    assert_eq!(tilemap(&editor).2.animated_tiles[0].frames, [3, 7]);
    editor.command(Action::Undo);
    editor.command(Action::Undo);
    assert!(tilemap(&editor).2.animated_tiles.is_empty());
    let names: Vec<_> = frame(&mut editor, Vec::new())
        .into_iter()
        .map(|(label, _)| label)
        .collect();
    assert!(names.iter().any(|name| name == "Tile 3"), "{names:?}");
}

#[test]
fn mcp_sets_animated_tiles_through_the_catalog_and_refuses_bad_ones() {
    let folder = tempfile::tempdir().unwrap();
    let mut editor = editor(&folder);
    let (owner, component, _) = tilemap(&editor);
    let replace = |editor: &mut ComponentWorkspace, animated: serde_json::Value| {
        let (_, _, map) = tilemap(editor);
        let mut fields = serde_json::to_value(&map).unwrap();
        fields["animated_tiles"] = animated;
        fields["id"] = json!(component);
        fields["enabled"] = json!(true);
        fields["type"] = json!("tilemap");
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[{"operation":"replace","object_id":owner,"component":fields}],
            }),
        )
    };
    let painted = editor.ai_command(
        "session",
        "scene_components_edit",
        &json!({
            "expected_session_token":"session",
            "expected_revision":editor.session.revision().to_string(),
            "edits":[{"operation":"paint_tiles","object_id":owner,"component_id":component,
                "cells":[[0,0,1],[1,0,1],[2,0,2]]}],
        }),
    );
    assert_eq!(painted["ok"], true, "{painted}");
    let revision = editor.session.revision();
    let set = replace(&mut editor, json!([{"tile":1,"frames":[5,6,7],"fps":6}]));
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(editor.session.revision(), revision + 1);
    let inspected = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":owner,"component_id":component}),
    );
    let result = &inspected["result"];
    assert_eq!(
        result["component"]["animated_tiles"],
        json!([{"tile":1,"frames":[5,6,7],"fps":6.0}]),
        "{inspected}"
    );
    // Cells read back as the standing tile.
    assert_eq!(result["component"]["rows"][0][0], 1);
    for bad in [
        json!([{"tile":1,"frames":[9],"fps":6}]),
        json!([{"tile":1,"frames":[],"fps":6}]),
        json!([{"tile":1,"frames":[2],"fps":6},{"tile":1,"frames":[3],"fps":6}]),
        json!([{"tile":1,"frames":[2],"fps":0}]),
    ] {
        let refused = replace(&mut editor, bad.clone());
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
        assert!(refused.to_string().contains("animated_tiles"), "{refused}");
    }
    assert_eq!(editor.session.revision(), revision + 1);
    // Saved and reopened as set.
    assert!(editor.save());
    let reopened = ComponentSession::open(&editor.path).unwrap();
    assert_eq!(reopened.scene(), editor.session.scene());
    editor.command(Action::Undo);
    assert!(
        tilemap(&editor).2.animated_tiles.is_empty(),
        "one Undo step"
    );
}
