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
