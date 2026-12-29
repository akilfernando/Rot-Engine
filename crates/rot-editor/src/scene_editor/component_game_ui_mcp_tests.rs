//! Game UI through MCP: sliced images, the Dropdown, opacity and fonts.
use super::*;
use rot_scene::component_scene::ComponentScene as Scene23;
use rot_scene::component_scene::ComponentSession;
use rot_scene::{Scene, Session};
use serde_json::{json, Value};

/// An 8 by 8 Base Color PNG in a fresh project folder.
fn write_png(path: &std::path::Path, size: u32) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&vec![200; (size * size * 4) as usize])
        .unwrap();
}

/// A project with a Canvas and a panel object, and a 32 by 32 texture.
fn editor(project: &std::path::Path) -> ComponentWorkspace {
    let path = project.join("scene.json");
    let scene = Scene23::from_legacy(&Session::new(Scene::empty("menu")).unwrap()).unwrap();
    scene.save_new(&path).unwrap();
    write_png(&project.join("frame.png"), 32);
    let mut assets = rot_assets::AssetStore::open(project).unwrap();
    assets
        .import_texture("frame", "frame.png", TextureRole::BaseColor)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.assets = Some(assets);
    editor.command(Action::CreateUiImage);
    editor
}

fn edit(editor: &mut ComponentWorkspace, edits: Value) -> Value {
    let request = json!({
        "expected_session_token": "session",
        "expected_revision": editor.session.revision().to_string(),
        "expected_asset_revision": editor.material_asset_revision().to_string(),
        "edits": edits,
    });
    editor.ai_command("session", "scene_components_edit", &request)
}

fn image_object(editor: &ComponentWorkspace) -> ObjectNode {
    editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == "Image")
        .unwrap()
        .clone()
}

#[test]
fn mcp_sets_a_sliced_image_and_refuses_borders_wider_than_its_texture() {
    let project = tempfile::tempdir().unwrap();
    let mut editor = editor(project.path());
    let object = image_object(&editor);
    let image = |border: [f32; 4]| {
        json!([{
            "operation": "replace",
            "object_id": object.id,
            "component": {
                "id": format!("{}-drawable", object.id),
                "enabled": true,
                "type": "ui_image",
                "texture": "frame",
                "draw_as": "sliced",
                "border": border,
                "fill_center": false,
            }
        }])
    };
    let refused = edit(&mut editor, image([20.0, 20.0, 4.0, 4.0]));
    assert_eq!(
        refused["error"]["code"], "image_border_too_large",
        "{refused}"
    );
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("width 32"),
        "{refused}"
    );
    let accepted = edit(&mut editor, image([12.0, 12.0, 8.0, 8.0]));
    assert_eq!(accepted["ok"], true, "{accepted}");
    let Component::UiImage(value) = &image_object(&editor).components[1].kind else {
        panic!("an Image");
    };
    assert_eq!(value.draw_as, UiImageDrawAs::Sliced);
    assert_eq!(value.border, [12.0, 12.0, 8.0, 8.0]);
    assert!(!value.fill_center);
    let inspected = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({ "object_id": object.id, "component_id": object.components[1].id }),
    );
    let read = inspected.to_string();
    for field in [
        r#""draw_as":"sliced""#,
        r#""border":[12.0,12.0,8.0,8.0]"#,
        r#""fill_center":false"#,
    ] {
        assert!(read.contains(field), "{field}: {inspected}");
    }
    assert!(editor.save());
    let saved = std::fs::read_to_string(project.path().join("scene.json")).unwrap();
    assert!(saved.contains("\"draw_as\": \"sliced\""));
    let catalog = rot_scene::component_catalog::catalog();
    assert_eq!(catalog["ui_image"]["draw_as"]["default"], "simple");
}

#[test]
fn create_ui_dropdown_makes_a_box_with_three_options_and_mcp_edits_it() {
    use crate::scene_editor::component_help::type_key;
    let project = tempfile::tempdir().unwrap();
    let mut editor = editor(project.path());
    editor.command(Action::CreateUiDropdown);
    let object = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == "Dropdown")
        .unwrap()
        .clone();
    let kinds: Vec<_> = object
        .components
        .iter()
        .map(|component| type_key(&component.kind))
        .collect();
    assert_eq!(kinds, ["ui_rect", "ui_image", "ui_dropdown"]);
    let Component::UiDropdown(dropdown) = &object.components[2].kind else {
        panic!("a Dropdown");
    };
    assert_eq!(dropdown, &UiDropdown::default());
    assert_eq!(dropdown.options.len(), 3);
    // Options with a Localization Key and a value, through MCP.
    let replace = |value: u32| {
        json!([{
            "operation": "replace",
            "object_id": object.id,
            "component": {
                "id": object.components[2].id,
                "enabled": true,
                "type": "ui_dropdown",
                "options": [
                    {"text": "Low"},
                    {"text": "High", "key": "quality.high"}
                ],
                "value": value,
            }
        }])
    };
    let refused = edit(&mut editor, replace(2));
    assert!(
        refused["error"].is_object(),
        "a value past the options: {refused}"
    );
    let accepted = edit(&mut editor, replace(1));
    assert_eq!(accepted["ok"], true, "{accepted}");
    let inspected = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({ "object_id": object.id, "component_id": object.components[2].id }),
    );
    let read = inspected.to_string();
    assert!(
        read.contains(r#"{"text":"Low"}"#) && read.contains(r#""key":"quality.high""#),
        "{inspected}"
    );
    assert!(read.contains(r#""value":1"#), "{inspected}");
    // A Dropdown cannot join a Button on one object.
    let button = edit(
        &mut editor,
        json!([{
            "operation": "add",
            "object_id": object.id,
            "component": {"id": "extra-button", "enabled": true, "type": "ui_button"}
        }]),
    );
    assert!(button["error"].is_object(), "{button}");
    assert!(editor.save());
}

/// A new stick takes the project's 2D Axis; a new button waits for a choice.
/// Both sit in the corners thumbs reach, and MCP changes them.
#[test]
fn create_on_screen_controls_feed_an_action_and_mcp_edits_them() {
    use rot_scene::game_ui::{UiOnScreenControl, UiOnScreenKind};
    let project = tempfile::tempdir().unwrap();
    let mut editor = editor(project.path());
    editor.input_action_map = serde_json::from_value(json!({
        "jump": {"kind": {"type": "button", "keys": ["space"]}},
        "move": {"kind": {"type": "axis2d", "up": [], "down": [], "left": [], "right": [],
            "stick": "left"}},
    }))
    .unwrap();
    let mut create = |action: Action| {
        editor.command(action);
        assert_eq!(editor.error, None);
        let object = editor.session.scene().objects.last().unwrap().clone();
        let (Component::UiRect(rect), Component::UiOnScreenControl(value)) =
            (&object.components[0].kind, &object.components[1].kind)
        else {
            panic!("a Rect Transform and an On-Screen Control: {object:?}");
        };
        (object.clone(), rect.anchor_min, value.clone())
    };
    let (_, corner, stick) = create(Action::CreateOnScreenStick);
    assert_eq!(corner, [0.0, 0.0]);
    assert_eq!(
        (stick.control, &*stick.action),
        (UiOnScreenKind::Stick, "move")
    );
    let (object, corner, button) = create(Action::CreateOnScreenButton);
    assert_eq!(corner, [1.0, 0.0]);
    assert_eq!(
        (button.control, &*button.action),
        (UiOnScreenKind::Button, "")
    );

    let accepted = edit(
        &mut editor,
        json!([{
            "operation": "replace",
            "object_id": object.id,
            "component": {
                "id": object.components[1].id,
                "enabled": true,
                "type": "ui_on_screen_control",
                "control": "button",
                "action": "jump",
                "touch_only": true,
            }
        }]),
    );
    assert_eq!(accepted["ok"], true, "{accepted}");
    let object = editor.session.scene().objects.last().unwrap();
    let expected = UiOnScreenControl {
        control: UiOnScreenKind::Button,
        action: "jump".into(),
        touch_only: true,
        ..Default::default()
    };
    assert_eq!(
        object.components[1].kind,
        Component::UiOnScreenControl(expected)
    );
}

/// MCP alone builds a Canvas with a sliced panel at half opacity, a Text
/// with a Font, and a Dropdown with keyed options; saves; and the scene
/// reads back with every field.
#[test]
fn mcp_alone_builds_a_sliced_panel_a_dropdown_and_a_text_with_a_font() {
    let project = tempfile::tempdir().unwrap();
    let mut editor = editor(project.path());
    let call = |editor: &mut ComponentWorkspace, op: &str, mut args: Value| {
        args["expected_session_token"] = json!("session");
        args["expected_revision"] = json!(editor.session.revision().to_string());
        if op == "scene_components_edit" {
            args["expected_asset_revision"] = json!(editor.material_asset_revision().to_string());
        }
        let answer = editor.ai_command("session", op, &args);
        assert_eq!(answer["ok"], true, "{op}: {answer}");
        answer
    };
    for (id, name, parent) in [
        ("menu", "Menu", None),
        ("panel", "Panel", Some("menu")),
        ("title", "Title", Some("panel")),
        ("size", "Size", Some("panel")),
    ] {
        let mut args = json!({"object_id": id, "name": name});
        if let Some(parent) = parent {
            args["parent_id"] = json!(parent);
        }
        call(&mut editor, "scene_create", args);
    }
    let add = |object: &str, component: Value| json!({"operation": "add", "object_id": object, "component": component});
    let rect = |id: &str, offsets: [[f32; 2]; 2], opacity: f32| {
        json!({"id": id, "enabled": true, "type": "ui_rect",
            "offset_min": offsets[0], "offset_max": offsets[1], "opacity": opacity})
    };
    call(
        &mut editor,
        "scene_components_edit",
        json!({"edits": [
            add("menu", json!({"id": "menu-canvas", "enabled": true, "type": "ui_canvas"})),
            add("panel", rect("panel-rect", [[-200.0, -150.0], [200.0, 150.0]], 0.5)),
            add("panel", json!({"id": "panel-image", "enabled": true, "type": "ui_image",
                "texture": "frame", "draw_as": "sliced", "border": [12, 12, 12, 12]})),
            add("title", rect("title-rect", [[-150.0, 80.0], [150.0, 130.0]], 1.0)),
            add("title", json!({"id": "title-text", "enabled": true, "type": "ui_text",
                "text": "Options", "font": "Assets/Fonts/Title.ttf"})),
            add("size", rect("size-rect", [[-80.0, -15.0], [80.0, 15.0]], 1.0)),
            add("size", json!({"id": "size-image", "enabled": true, "type": "ui_image"})),
            add("size", json!({"id": "size-dropdown", "enabled": true, "type": "ui_dropdown",
                "options": [{"text": "Small"}, {"text": "Large", "key": "size.large"}],
                "value": 1})),
        ]}),
    );
    assert!(editor.save());
    let saved = std::fs::read_to_string(project.path().join("scene.json")).unwrap();
    for field in [
        r#""draw_as": "sliced""#,
        r#""opacity": 0.5"#,
        r#""font": "Assets/Fonts/Title.ttf""#,
        r#""type": "ui_dropdown""#,
        r#""key": "size.large""#,
    ] {
        assert!(saved.contains(field), "{field}");
    }
    let read = Scene23::read_json(saved.as_bytes()).unwrap();
    read.validate().unwrap();
    let dropdown = read
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::UiDropdown(dropdown) => Some(dropdown.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(dropdown.value, 1);
    assert_eq!(dropdown.options[1].key, "size.large");
    // The catalog describes each new field for an agent.
    let catalog = rot_scene::component_catalog::catalog();
    for (kind, field) in [
        ("ui_image", "draw_as"),
        ("ui_image", "border"),
        ("ui_image", "fill_center"),
        ("ui_rect", "opacity"),
        ("ui_text", "font"),
        ("ui_input_field", "font"),
        ("ui_dropdown", "options"),
        ("ui_dropdown", "value"),
    ] {
        assert!(catalog[kind][field].is_object(), "{kind}.{field}");
    }
}
