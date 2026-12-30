//! The Height Map and Coat rows, `scene_material_set` with their fields and
//! the coat a placed model brings.
use super::super::*;
use super::*;
use rot_scene::component_scene::ComponentSession;
use rot_scene::surface_layers::{COAT_MAPS_SHARED_WITH_SHADER, LAYERS_SHARED_WITH_TERRAIN};
use serde_json::{json, Value};

fn editor(directory: &std::path::Path) -> ComponentWorkspace {
    let scene = ComponentScene::read_json(
        &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
    )
    .unwrap();
    let file = std::fs::File::create(directory.join("bumps.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[128; 16])
        .unwrap();
    let mut assets = AssetStore::open(directory).unwrap();
    for (id, role) in [
        ("bumps", TextureRole::Data),
        ("paint", TextureRole::BaseColor),
    ] {
        assets.import_texture(id, "bumps.png", role).unwrap();
    }
    let mut editor = ComponentWorkspace::new(
        directory.join("compare.scene.json"),
        ComponentSession::new(scene).unwrap(),
    );
    editor.textures = assets.texture_snapshots();
    editor.assets = Some(assets);
    editor
}

/// Set "lit" to the plain fields and `extra`.
fn set(editor: &mut ComponentWorkspace, extra: Value) -> Value {
    let mut material = json!({
        "name": "Lit", "tint": [0.5, 0.5, 0.5], "base_color_texture": null,
        "filter": "linear", "address": "repeat",
        "response": {"type": "dielectric", "roughness": 0.5},
    });
    for (key, value) in extra.as_object().unwrap() {
        material[key] = value.clone();
    }
    let request = json!({
        "expected_session_token": "scene",
        "expected_revision": editor.session.revision().to_string(),
        "expected_asset_revision": editor.material_asset_revision().to_string(),
        "material_id": "lit",
        "material": material,
    });
    editor.ai_command("scene", "scene_material_set", &request)
}

fn inspected(editor: &mut ComponentWorkspace) -> Value {
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap()
        .clone()
}

#[test]
fn surface_layers_mcp_edit_keeps_clears_and_refuses_shared_slots() {
    let directory = tempfile::tempdir().unwrap();
    let mut editor = editor(directory.path());
    let plain = inspected(&mut editor);
    for key in ["height", "coat", "coat_roughness", "height_texture"] {
        assert!(plain["material"].get(key).is_none(), "{key}: {plain}");
    }

    let reply = set(
        &mut editor,
        json!({"height_texture": "bumps", "height": 0.03, "coat": 0.75,
            "coat_roughness": 0.25, "coat_texture": "bumps"}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let row = inspected(&mut editor);
    let near = |key: &str, wanted: f64| {
        assert!((row["material"][key].as_f64().unwrap() - wanted).abs() < 1e-6);
    };
    near("height", 0.03);
    near("coat", 0.75);
    near("coat_roughness", 0.25);
    assert_eq!(row["material"]["height_texture"], "bumps");
    assert_eq!(row["material"]["coat_texture"], "bumps");
    assert!(row["material"].get("coat_roughness_texture").is_none());
    assert!(row["height_texture"].is_object(), "{row}");

    // Omitted keeps every one; null clears a map and nothing else.
    let reply = set(&mut editor, json!({"name": "Renamed"}));
    assert_eq!(reply["ok"], true, "{reply}");
    let kept = &editor.session.scene().materials["lit"];
    assert_eq!((kept.height, kept.coat), (0.03, 0.75));
    assert_eq!(kept.height_texture.as_deref(), Some("bumps"));
    let reply = set(&mut editor, json!({"height_texture": null}));
    assert_eq!(reply["ok"], true, "{reply}");
    let cleared = &editor.session.scene().materials["lit"];
    assert_eq!(cleared.height_texture, None);
    assert_eq!(cleared.coat_texture.as_deref(), Some("bumps"));

    let revision = editor.session.revision();
    for (extra, expected) in [
        (
            json!({"terrain_layers": ["paint"]}),
            LAYERS_SHARED_WITH_TERRAIN,
        ),
        (
            json!({"shader_textures": [{"texture": "bumps", "linear": true}],
                "surface_shader": "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * texture_a(uv).r; }"}),
            COAT_MAPS_SHARED_WITH_SHADER,
        ),
        (json!({"height_texture": "paint"}), "unavailable"),
        (json!({"height": 2}), "Height"),
        (json!({"coat": -0.5}), "Coat"),
        (json!({"coat_roughness": "smooth"}), "Coat Roughness"),
    ] {
        let reply = set(&mut editor, extra.clone());
        assert_eq!(reply["ok"], false, "{extra}: {reply}");
        assert!(
            reply["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains(expected)),
            "{extra}: {reply}"
        );
    }
    assert_eq!(editor.session.revision(), revision);
}

/// The text a material's rows show.
fn rows(material: &OpaqueMaterial) -> String {
    let data = BTreeMap::from([("bumps".to_owned(), "bumps.png".to_owned())]);
    let mut value = material.clone();
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |ui| {
        height_rows(ui, &mut value, &data, &mut plain_row);
        coat_rows(ui, &mut value, &data, &mut plain_row);
    });
    output.textures_delta.clear();
    assert_eq!(&value, material, "drawing alone changes nothing");
    format!("{:?}", output.shapes)
}

#[test]
fn rows_follow_the_material_and_name_what_shares_its_slots() {
    let plain = OpaqueMaterial {
        response: MaterialResponse::dielectric(),
        ..Default::default()
    };
    let shown = rows(&plain);
    assert!(shown.contains("\"Height Map\"") && shown.contains("\"Coat\""));
    assert!(!shown.contains("\"Height\"") && !shown.contains("\"Coat Roughness\""));

    let mut both = plain.clone();
    both.height_texture = Some("bumps".into());
    both.coat = 1.0;
    let shown = rows(&both);
    for text in [
        "Height",
        "bumps.png",
        "Coat Roughness",
        "Coat Map",
        "Coat Rough Map",
    ] {
        assert!(shown.contains(&format!("{text:?}")), "{text}");
    }

    both.surface_shader = Some("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base * texture_a(uv).r; }".into());
    let shown = rows(&both);
    assert!(shown.contains(COAT_MAPS_SHARED_WITH_SHADER) && !shown.contains("\"Coat Map\""));

    let mut unlit = plain.clone();
    unlit.response = MaterialResponse::Unlit;
    let shown = rows(&unlit);
    assert!(shown.contains("\"Height Map\"") && !shown.contains("\"Coat\""));

    let mut terrain = plain;
    terrain.terrain_layers = vec!["paint".into()];
    let shown = rows(&terrain);
    assert!(shown.contains(LAYERS_SHARED_WITH_TERRAIN));
    assert!(!shown.contains("\"Height Map\"") && !shown.contains("\"Coat\""));
}

#[test]
fn a_placed_model_keeps_its_coat_and_a_plain_one_gets_none() {
    use crate::scene_editor::model_placement::imported_material;
    let source = |coat: Value| -> rot_assets::ModelMaterial {
        let mut value = json!({
            "base_color_factor": [0.5, 0.1, 0.1], "roughness": 0.6,
            "base_color_texture": null, "linear": true, "repeat": true,
        });
        for (key, field) in coat.as_object().unwrap() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    };
    let placed = imported_material(
        "Paint",
        &source(json!({"coat": 0.75, "coat_roughness": 0.25,
            "coat_texture": "wear", "coat_roughness_texture": "wear"})),
    );
    assert_eq!((placed.coat, placed.coat_roughness), (0.75, 0.25));
    assert_eq!(placed.coat_texture.as_deref(), Some("wear"));
    assert_eq!(placed.coat_roughness_texture.as_deref(), Some("wear"));
    placed.validate().unwrap();

    let plain = imported_material("Paint", &source(json!({})));
    let saved = serde_json::to_string(&plain).unwrap();
    assert!(!saved.contains("coat") && !saved.contains("height"));
}
