//! A script's `layout`: groups that fold, tips, rows shown by a condition,
//! the fallback for a bad layout, and what MCP reports.
use super::script_hint_tests::{texts, Rig};
use super::*;
use rot_scene::component_scene::ComponentScene;
use rot_scene::PropertyValue;
use serde_json::{json, Value};

const SCRIPT: &str = r#"return {
    properties = {
        speed = { 5, min = 0, max = 10 },
        mode = { "walk", options = { "walk", "run", "fly" } },
        fly_height = 4,
        hover = false,
        label = "Walker",
        tint = { 1, 1, 1 },
    },
    layout = {
        { group = "Motion" },
        "speed",
        { "mode", tip = "How the walker travels." },
        { group = "Flying", show_if = { mode = "fly" } },
        "fly_height",
        "hover",
        { group = "Look", open = false },
        "label",
    },
    on_update = function() end,
}"#;

fn rig(saved: Value) -> Rig {
    Rig::with_script(SCRIPT, saved, |_| {})
}

/// The top of each text drawn, by text.
fn tops(shapes: &[egui::epaint::ClippedShape]) -> BTreeMap<String, f32> {
    texts(shapes)
        .into_iter()
        .map(|(text, rect)| (text, rect.top()))
        .collect()
}

fn has(shapes: &[egui::epaint::ClippedShape], text: &str) -> bool {
    texts(shapes).iter().any(|(drawn, _)| drawn == text)
}

fn center(shapes: &[egui::epaint::ClippedShape], text: &str) -> egui::Pos2 {
    texts(shapes)
        .into_iter()
        .find(|(drawn, _)| drawn == text)
        .unwrap_or_else(|| panic!("{text} is not drawn"))
        .1
        .center()
}

fn click(rig: &mut Rig, at: egui::Pos2) -> Vec<egui::epaint::ClippedShape> {
    rig.pointer(at, true);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    rig.frame(vec![egui::Event::PointerMoved(at), button(false)])
}

#[test]
fn rows_follow_the_layout_and_folding_a_group_changes_no_revision() {
    let mut rig = rig(json!({}));
    let shapes = rig.frame(vec![]);
    let top = tops(&shapes);
    let order = ["Motion", "speed", "mode", "Look", "tint"];
    for pair in order.windows(2) {
        assert!(top[pair[0]] < top[pair[1]], "{pair:?}: {top:?}");
    }
    // Flying is hidden while mode is walk; Look starts folded.
    for hidden in ["Flying", "fly_height", "hover", "label"] {
        assert!(!top.contains_key(hidden), "{hidden} is drawn");
    }

    // Clicking a heading folds and unfolds it without an edit.
    let look = center(&shapes, "Look");
    click(&mut rig, look);
    let shapes = rig.frame(vec![]);
    assert!(has(&shapes, "label"), "Look opens");
    assert!(tops(&shapes)["label"] < tops(&shapes)["tint"]);
    click(&mut rig, look);
    let shapes = rig.frame(vec![]);
    assert!(!has(&shapes, "label"), "Look folds");
    click(&mut rig, center(&shapes, "Motion"));
    let shapes = rig.frame(vec![]);
    assert!(
        !has(&shapes, "speed") && has(&shapes, "tint"),
        "Motion folds"
    );
    assert_eq!(rig.editor.session.revision(), 0, "folding is not an edit");

    // Tab reaches the heading, and Space opens it.
    let mut reached = false;
    for _ in 0..80 {
        rig.key(egui::Key::Tab);
        let shapes = rig.frame(vec![]);
        let look = center(&shapes, "Look");
        let focused = rig.ctx.memory(|memory| memory.focused());
        if focused
            .and_then(|id| rig.ctx.read_response(id))
            .is_some_and(|response| response.rect.contains(look))
        {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab reaches the Look heading");
    rig.key(egui::Key::Space);
    let shapes = rig.frame(vec![]);
    assert!(has(&shapes, "label"), "Space opens the focused heading");
    assert_eq!(rig.editor.session.revision(), 0);
}

#[test]
fn choosing_the_controlling_value_reveals_the_group_in_the_same_frame_as_one_undo_step() {
    let mut rig = rig(json!({}));
    let before = rig.editor.session.scene().clone();
    let combo = rig.rect(Text::ScriptChoice);
    click(&mut rig, combo.center());
    let shapes = rig.frame(vec![]);
    let fly = center(&shapes, "fly");
    let shapes = click(&mut rig, fly);
    // The frame that stores the choice already draws the group.
    assert!(has(&shapes, "Flying"), "the group shows in the same frame");
    assert!(has(&shapes, "fly_height") && has(&shapes, "hover"));
    assert_eq!(rig.editor.session.revision(), 1, "one edit");
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ScriptPropertyValue.plain())
    );
    // Only the value is written; the revealed fields are not.
    assert_eq!(
        rig.saved(),
        BTreeMap::from([("mode".to_owned(), PropertyValue::Text("fly".into()))])
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    let shapes = rig.frame(vec![]);
    assert!(!has(&shapes, "fly_height"), "Undo hides the group again");
}

#[test]
fn a_tip_is_the_label_s_hover_text() {
    let mut rig = rig(json!({}));
    rig.ctx
        .all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
    let shapes = rig.frame(vec![]);
    let mode = center(&shapes, "mode");
    let speed = center(&shapes, "speed");
    let mut tip_shown = false;
    for _ in 0..4 {
        let shapes = rig.frame(vec![egui::Event::PointerMoved(mode)]);
        tip_shown |= has(&shapes, "How the walker travels.");
    }
    assert!(tip_shown, "hovering mode shows its tip");
    // Without a tip, hover repeats the name, as before.
    let mut name_shown = 0;
    for _ in 0..4 {
        let shapes = rig.frame(vec![egui::Event::PointerMoved(speed)]);
        assert!(!has(&shapes, "How the walker travels."));
        name_shown += texts(&shapes)
            .iter()
            .filter(|(text, _)| text == "speed")
            .count();
    }
    assert!(name_shown > 4, "the name shows as the hover text");
}

#[test]
fn a_hidden_field_keeps_its_saved_value_saves_to_equal_bytes_and_can_be_set_by_mcp() {
    let saved = json!({
        "fly_height":{"type":"number","value":9.0},
        "hover":{"type":"bool","value":true},
    });
    let mut rig = rig(saved);
    let path = rig.editor.path.clone();
    let original = std::fs::read(&path).unwrap();
    for _ in 0..4 {
        let shapes = rig.frame(vec![]);
        assert!(!has(&shapes, "fly_height"));
    }
    assert_eq!(rig.editor.session.revision(), 0, "drawing does not edit");
    assert!(rig.editor.save());
    assert_eq!(std::fs::read(&path).unwrap(), original, "bytes equal");

    // MCP describes the layout; rows follow the Inspector's order.
    let rows = rig.rows();
    let names: Vec<_> = rows.iter().map(|row| row["name"].clone()).collect();
    assert_eq!(
        names,
        ["speed", "mode", "fly_height", "hover", "label", "tint"]
    );
    let show_if = json!({"property":"mode","value":{"type":"text","value":"fly"}});
    assert_eq!(
        rows[0],
        json!({"name":"speed","default":{"type":"number","value":5.0},
            "value":{"type":"number","value":5.0},"overridden":false,
            "range":{"min":0.0,"max":10.0},"group":"Motion"})
    );
    assert_eq!(
        rows[1],
        json!({"name":"mode","default":{"type":"text","value":"walk"},
            "value":{"type":"text","value":"walk"},"overridden":false,
            "options":["walk","run","fly"],"group":"Motion",
            "tooltip":"How the walker travels."})
    );
    assert_eq!(
        rows[2],
        json!({"name":"fly_height","default":{"type":"number","value":4.0},
            "value":{"type":"number","value":9.0},"overridden":true,
            "group":"Flying","show_if":show_if,"shown":false})
    );
    assert_eq!(rows[4]["group"], "Look");
    assert_eq!(
        rows[5],
        json!({"name":"tint","default":{"type":"vec3","value":[1.0,1.0,1.0]},
            "value":{"type":"vec3","value":[1.0,1.0,1.0]},"overridden":false})
    );

    // A hidden field can still be set.
    let set = rig.mcp(json!({"operation":"set_script_number","name":"fly_height","value":12}));
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(rig.saved()["fly_height"], PropertyValue::Number(12.0));
    let set = rig.mcp(json!({"operation":"set_script_text","name":"mode","value":"fly"}));
    assert_eq!(set["ok"], true, "{set}");
    let rows = rig.rows();
    assert_eq!(rows[2]["shown"], true, "{}", rows[2]);
    let shapes = rig.frame(vec![]);
    assert!(has(&shapes, "fly_height"));
}

#[test]
fn a_hidden_field_s_prefab_override_still_lists_under_overrides() {
    let mut rig = Rig::with_script(
        SCRIPT,
        json!({"fly_height":{"type":"number","value":9.0}}),
        |scene: &mut ComponentScene| {
            let owner = scene.objects[0].id.clone();
            let part = rot_scene::component_scene::PrefabPart {
                object: owner.clone(),
                components: [("script".to_owned(), "hinted".to_owned())].into(),
                transform_overrides: Default::default(),
                tint_overrides: Default::default(),
                static_overrides: Default::default(),
                material_overrides: Default::default(),
                script_overrides: [(
                    "script".to_owned(),
                    [("fly_height".to_owned(), Some(PropertyValue::Number(9.0)))].into(),
                )]
                .into(),
                tag_override: None,
                layer_override: None,
                field_overrides: Default::default(),
                added_components: Default::default(),
                removed_components: Default::default(),
            };
            scene.prefabs.insert(
                owner,
                rot_scene::component_scene::PrefabInstance {
                    added_objects: Default::default(),
                    removed_objects: Default::default(),
                    asset: "walker".into(),
                    source_hash: "0".repeat(64),
                    source_root: "root".into(),
                    parts: [("root".to_owned(), part)].into(),
                    materials: Default::default(),
                    sources: Default::default(),
                },
            );
        },
    );
    let shapes = rig.frame(vec![]);
    assert!(!has(&shapes, "fly_height"), "hidden by the layout");
    let owner = rig.owner.clone();
    let rows: Vec<_> = rig
        .editor
        .override_rows(&owner)
        .into_iter()
        .map(|row| row.field)
        .collect();
    assert_eq!(
        rows,
        [Text::PrefabFieldScript
            .plain()
            .replace("{name}", "fly_height")]
    );
}

#[test]
fn a_bad_layout_shows_every_field_in_order_with_one_warning() {
    let script = SCRIPT.replace("\"hover\",\n", "\"hover\", \"hover\",\n");
    let mut rig = Rig::with_script(&script, json!({}), |_| {});
    let shapes = rig.frame(vec![]);
    let top = tops(&shapes);
    let warning = "layout row 7 lists \"hover\" twice";
    assert!(top.contains_key(warning), "{top:?}");
    let order = [
        warning,
        "speed",
        "mode",
        "fly_height",
        "hover",
        "label",
        "tint",
    ];
    for pair in order.windows(2) {
        assert!(top[pair[0]] < top[pair[1]], "{pair:?}: {top:?}");
    }
    for heading in ["Motion", "Flying", "Look"] {
        assert!(!top.contains_key(heading));
    }
    let owner = rig.owner.clone();
    let detail = rig.editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":owner, "component_id":"hinted"}),
    );
    assert_eq!(
        detail["result"]["script_layout_warning"], warning,
        "{detail}"
    );
    let rows = rig.rows();
    assert!(rows
        .iter()
        .all(|row| row.get("group").is_none() && row.get("show_if").is_none()));
}
