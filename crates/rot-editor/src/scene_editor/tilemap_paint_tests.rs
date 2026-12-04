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
    assert!(tilemap.cells.is_empty());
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
    editor.stroke_tile(&component, (0, 0));
    editor.stroke_tile(&component, (3, 0));
    editor.stroke_tile(&component, (3, 2));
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
        assert_eq!(painted.cell(x, y), 3, "({x}, {y}) joined into the stroke");
    }
    assert_eq!(
        painted.cells.as_slice().iter().filter(|&&c| c != 0).count(),
        6
    );

    editor.stroke_tile(&component, (5, 5));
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
    editor.stroke_tile(&component, (1, 0));
    editor.stroke_tile(&component, (2, 0));
    editor.finish_tile_stroke();
    assert_eq!(editor.session.history_label(true), Some("Erase Tiles"));
    let (_, _, erased) = tilemap(&editor);
    assert_eq!(
        (erased.cell(0, 0), erased.cell(1, 0), erased.cell(2, 0)),
        (3, 0, 0)
    );

    editor.command(Action::Undo);
    assert_eq!(tilemap(&editor).2.cell(1, 0), 3);
    editor.command(Action::Undo);
    assert!(tilemap(&editor).2.cells.is_empty());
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
    assert_eq!((map.cell(15, 0), map.cell(2, 3), map.cell(2, 2)), (1, 8, 0));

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
        tilemap(&editor).2.cells.is_empty(),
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
        map.cells.as_slice().iter().filter(|&&c| c == tile).count()
    };
    editor.command(Action::PaintTiles);
    editor.tile_tool.shape = Shape::Box;
    editor.tile_tool.tile = 2;
    let revision = editor.session.revision();
    // A Box drag keeps only its corners: the rectangle is where it ends.
    editor.stroke_tile(&component, (1, 1));
    editor.stroke_tile(&component, (6, 2));
    editor.stroke_tile(&component, (4, 3));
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
        (boxed.cell(1, 1), boxed.cell(4, 3), boxed.cell(5, 2)),
        (2, 2, 0)
    );

    // Fill paints the empty cells joined to the clicked one: all but the box.
    editor.tile_tool.shape = Shape::Fill;
    editor.tile_tool.tile = 3;
    editor.fill_tiles(&owner, &component, (0, 0));
    assert_eq!(editor.session.revision(), revision + 2, "one edit per Fill");
    assert_eq!(painted(&editor, 3), 16 * 8 - 12);
    assert_eq!(painted(&editor, 2), 12);

    // Fill with the eraser clears only the box's joined cells.
    editor.command(Action::EraseTiles);
    assert_eq!(editor.tile_tool.shape, Shape::Fill, "the shape stays");
    editor.fill_tiles(&owner, &component, (2, 2));
    assert_eq!(editor.session.revision(), revision + 3);
    assert_eq!(editor.session.history_label(true), Some("Erase Tiles"));
    assert_eq!((painted(&editor, 2), painted(&editor, 0)), (0, 12));

    // A Box with the eraser.
    editor.tile_tool.shape = Shape::Box;
    editor.stroke_tile(&component, (0, 0));
    editor.stroke_tile(&component, (15, 0));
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
        tilemap(&editor).2.cells.is_empty(),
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
    assert_eq!((map.cell(4, 7), map.cell(5, 3), map.cell(6, 0)), (4, 1, 0));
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
        tilemap(&editor).2.cell(0, 0),
        0,
        "one Undo takes back the flood"
    );
}
