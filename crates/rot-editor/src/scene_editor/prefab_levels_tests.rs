//! Apply to a chosen prefab on a copy of `examples/content/nested-prefabs`,
//! with its files on disk.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, sample_editor, LANTERN, STALL,
};
use crate::workspace::Action;
use rot_scene::component_scene::ObjectNode;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const BLUE: &str = "prefab-nested-blue-stall";

fn put(editor: &mut ComponentWorkspace, object: ObjectNode) {
    let revision = editor.session.revision();
    editor.session.put_object(revision, object).unwrap();
    editor.refresh();
}

/// The Flame of a stall's Lantern, or of a Lantern placed on its own.
fn flame(editor: &ComponentWorkspace, root: &str) -> ObjectNode {
    let scene = editor.session.scene();
    let lantern = scene
        .objects
        .iter()
        .find(|object| object.name == "Lantern" && object.parent.as_deref() == Some(root))
        .map_or(root, |object| &object.id);
    scene.objects[child_named(editor, lantern, "Flame")].clone()
}

/// Give the north (Blue) stall's Flame another size.
fn change_flame(editor: &mut ComponentWorkspace) -> ObjectNode {
    let mut object = flame(editor, "north-stall");
    object.transform.scale = [0.6, 0.6, 0.6];
    put(editor, object.clone());
    object
}

/// Which placed Lanterns have the new size.
fn grown(editor: &ComponentWorkspace) -> Vec<&'static str> {
    ["east-stall", "west-stall", "north-stall", "square-lantern"]
        .into_iter()
        .filter(|root| flame(editor, root).transform.scale == [0.6, 0.6, 0.6])
        .collect()
}

fn on_disk(editor: &ComponentWorkspace) -> BTreeMap<String, Vec<u8>> {
    let root = project_directory(&editor.path);
    editor
        .prefab_files
        .values()
        .map(|file| {
            (
                display_name(&file.source).to_owned(),
                std::fs::read(root.join(&file.source)).unwrap(),
            )
        })
        .collect()
}

fn offered(editor: &ComponentWorkspace, row: &Row) -> Vec<String> {
    row.apply_to
        .iter()
        .map(|level| editor.prefab_display_name(&level.asset))
        .collect()
}

#[test]
fn a_flame_goes_to_the_lantern_the_market_stall_or_the_blue_stall() {
    for (level, name, follow) in [
        (BLUE, "Blue Stall", vec!["north-stall"]),
        (
            STALL,
            "Market Stall",
            vec!["east-stall", "west-stall", "north-stall"],
        ),
        (
            LANTERN,
            "Lantern",
            vec!["east-stall", "west-stall", "north-stall", "square-lantern"],
        ),
    ] {
        let (_folder, mut editor) = sample_editor();
        let object = change_flame(&mut editor);
        let before = editor.session.scene().clone();
        let files = on_disk(&editor);
        let steps = editor.session.history_position().0;
        let rows = editor.override_rows("north-stall");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            offered(&editor, &rows[0]),
            ["Lantern", "Market Stall", "Blue Stall"]
        );
        editor
            .apply_override_to(&object.id, &rows[0].property, level)
            .unwrap();
        assert_eq!(grown(&editor), follow);
        assert!(editor.override_rows("north-stall").is_empty());
        assert_eq!(editor.session.history_position().0, steps + 1);
        assert_eq!(
            editor.session.history_label(true),
            Some(format!("Apply to {name}").as_str())
        );
        let changed: Vec<String> = on_disk(&editor)
            .into_iter()
            .filter(|(name, bytes)| &files[name] != bytes)
            .map(|(name, _)| name)
            .collect();
        assert_eq!(changed, [name]);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before);
        assert_eq!(on_disk(&editor), files);
        editor.command(Action::Redo);
        assert_eq!(grown(&editor), follow);
    }
}

#[test]
fn a_prefab_changed_on_disk_stops_the_apply_and_changes_nothing() {
    let (_folder, mut editor) = sample_editor();
    let object = change_flame(&mut editor);
    let property = editor.override_rows("north-stall")[0].property.clone();
    // The Lantern is on the way, though the Market Stall takes the value.
    let path = project_directory(&editor.path).join(&editor.prefab_files[LANTERN].source);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.push(b'\n');
    std::fs::write(&path, &bytes).unwrap();
    let before = editor.session.scene().clone();
    let files = on_disk(&editor);
    for level in [LANTERN, STALL] {
        editor
            .apply_override_to(&object.id, &property, level)
            .unwrap_err();
        assert_eq!(editor.session.scene(), &before);
        assert_eq!(on_disk(&editor), files);
    }
}

#[test]
fn prefab_mode_and_play_refuse_and_a_plain_lantern_keeps_its_button() {
    let (_folder, mut editor) = sample_editor();
    // One prefab could own it: the button is as it was.
    let mut object = flame(&editor, "square-lantern");
    object.transform.scale = [0.6, 0.6, 0.6];
    put(&mut editor, object);
    let rows = editor.override_rows("square-lantern");
    assert_eq!(offered(&editor, &rows[0]), ["Lantern"]);
    assert!(!has_menu(&rows[0]));

    editor.open_prefab_stage(STALL).unwrap();
    let mut object = flame(&editor, "stall-lantern");
    object.transform.scale = [0.7, 0.7, 0.7];
    put(&mut editor, object.clone());
    let row = editor.override_rows("stall-lantern").remove(0);
    let error = editor
        .apply_override_to(&object.id, &row.property, LANTERN)
        .unwrap_err();
    assert!(error
        .to_string()
        .ends_with("Apply isn't available in Prefab Mode. Open Lantern.prefab to change it."));
}

/// Open the row's menu with the pointer and read it.
#[test]
fn the_apply_menu_names_each_prefab_with_what_else_changes() {
    let (_folder, mut editor) = sample_editor();
    change_flame(&mut editor);
    let row = editor.override_rows("north-stall").remove(0);
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut target = egui::Rect::NOTHING;
    let mut chosen = None;
    let mut draw = |events: Vec<egui::Event>, target: &mut egui::Rect| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800., 800.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                let drawn = ui.scope(|ui| editor.apply_menu(ui, "Apply", &row, None, true));
                *target = drawn.response.rect;
                chosen = chosen.take().or(drawn.inner);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.job.text.clone(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let click = |at: egui::Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(at), button(true), button(false)]
    };
    draw(vec![], &mut target);
    draw(
        click(target.left_center() + egui::vec2(8., 0.)),
        &mut target,
    );
    let mut texts = Vec::new();
    for _ in 0..8 {
        texts = draw(vec![], &mut target);
    }
    let names: Vec<&str> = texts.iter().map(|(text, _)| text.as_str()).collect();
    for text in [
        "Lantern",
        "Market Stall",
        "Blue Stall",
        "Other prefabs: 2 · Other copies here: 3",
        "Other prefabs: 1 · Other copies here: 2",
        "Other prefabs: 0 · Other copies here: 0",
    ] {
        assert!(names.contains(&text), "{text}: {names:?}");
    }
    let stall = texts
        .iter()
        .find(|(text, _)| text == "Market Stall")
        .unwrap();
    draw(click(stall.1.center()), &mut target);
    assert_eq!(chosen.as_deref(), Some(STALL));
}

fn mcp(editor: &mut ComponentWorkspace, mut args: Value) -> Value {
    args["expected_session_token"] = json!("scene");
    args["expected_revision"] = json!(editor.session.revision().to_string());
    editor.ai_command("scene", "scene_prefab", &args)
}

#[test]
fn agents_change_a_prefab_and_apply_to_one_of_apply_to() {
    let (_folder, mut editor) = sample_editor();
    let object = change_flame(&mut editor);
    let facts = editor.override_facts("north-stall").unwrap();
    let apply_to: Vec<&str> = facts["values"][0]["apply_to"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["prefab_id"].as_str().unwrap())
        .collect();
    assert_eq!(apply_to, [LANTERN, STALL, BLUE]);
    let reply = mcp(
        &mut editor,
        json!({"action":"apply","object_id":object.id,"property":"scale","prefab_id":STALL}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(grown(&editor), ["east-stall", "west-stall", "north-stall"]);
    // A prefab that does not hold the object is refused.
    let mut again = flame(&editor, "north-stall");
    again.transform.scale = [0.9, 0.9, 0.9];
    put(&mut editor, again.clone());
    let reply = mcp(
        &mut editor,
        json!({"action":"apply","object_id":again.id,"property":"scale",
            "prefab_id":"prefab-nested-brazier"}),
    );
    assert_eq!(reply["ok"], false, "{reply}");

    let before = editor.session.scene().clone();
    let change = json!({"action":"change","object_ids":["north-stall","east-stall"],
        "asset_id":"prefab-nested-brazier","preview":true});
    let reply = mcp(&mut editor, change.clone());
    assert_eq!(reply["result"]["changed"], false, "{reply}");
    let dropped = reply["result"]["dropped"].clone();
    assert_eq!(
        dropped,
        json!(["Flame · Scale: this change is dropped."]),
        "{reply}"
    );
    assert_eq!(editor.session.scene(), &before);
    let mut change = change;
    change["preview"] = json!(false);
    let reply = mcp(&mut editor, change);
    assert_eq!(reply["result"]["changed"], true, "{reply}");
    assert_eq!(reply["result"]["dropped"], dropped);
    child_named(&editor, "east-stall", "Bowl");
    child_named(&editor, "north-stall", "Bowl");
}
