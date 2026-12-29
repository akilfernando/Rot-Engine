//! Shader switches in the editor: the rows, the material and instance
//! commands, and what one build carries.
use super::*;
use crate::scene_editor::component_workspace::ComponentWorkspace;
use rot_render::ShaderSwitch;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use serde_json::json;

const MOSSY: &str = "override moss: bool = true;\noverride wet: bool = false;\nfn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {\n  if moss { return base * vec3<f32>(0.4, 0.8, 0.3); }\n  return select(base, base * 0.5, wet);\n}";

fn switch(name: &str, default: bool) -> ShaderSwitch {
    ShaderSwitch {
        name: name.into(),
        default,
    }
}

fn frame(
    context: &egui::Context,
    key: Option<egui::Key>,
    declared: &[ShaderSwitch],
    stored: &mut BTreeMap<String, bool>,
) -> (bool, String) {
    let mut changed = false;
    let events = key.map_or_else(Vec::new, |key| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    });
    let mut output = context.run_ui(
        egui::RawInput {
            focused: true,
            events,
            ..Default::default()
        },
        |ui| changed |= rows(ui, declared, stored),
    );
    let text = format!("{:?}", output.shapes);
    output.textures_delta.clear();
    (changed, text)
}

/// Tab reaches the first checkbox and Space toggles it: off is stored,
/// and back at the shader's default nothing is. A stored switch the shader
/// lost stays and is named.
#[test]
fn a_row_stores_only_a_change_and_names_a_switch_the_shader_lost() {
    let declared = [switch("moss", true), switch("wet", false)];
    let context = egui::Context::default();
    let mut stored = BTreeMap::from([("snow".to_owned(), true)]);
    let (_, text) = frame(&context, None, &declared, &mut stored);
    for shown in ["moss", "wet", "Kept, but not in this shader: snow"] {
        assert!(text.contains(shown), "{shown}");
    }
    frame(&context, Some(egui::Key::Tab), &declared, &mut stored);
    let mut toggles = 0;
    let mut expected = stored.clone();
    expected.insert("moss".into(), false);
    let (changed, _) = frame(&context, Some(egui::Key::Space), &declared, &mut stored);
    toggles += usize::from(changed);
    assert_eq!(stored, expected);
    let (changed, _) = frame(&context, Some(egui::Key::Space), &declared, &mut stored);
    toggles += usize::from(changed);
    assert_eq!(toggles, 2);
    assert_eq!(stored, BTreeMap::from([("snow".to_owned(), true)]));

    let (_, text) = frame(&context, None, &[], &mut BTreeMap::new());
    assert!(
        !text.contains("Shader Switches"),
        "no rows without switches"
    );
}

#[test]
fn the_material_command_stores_switches_and_an_edited_shader_keeps_them() {
    let directory = tempfile::tempdir().unwrap();
    let initial = ComponentScene::read_json(
        &include_bytes!("../../../../examples/content/unlit-materials/compare.scene.json")[..],
    )
    .unwrap();
    let path = directory.path().join("compare.scene.json");
    let lit = initial.materials["lit"].clone();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::new(initial).unwrap());
    editor.assets = Some(rot_assets::AssetStore::open(directory.path()).unwrap());
    let set = |editor: &mut ComponentWorkspace, fields: serde_json::Value| {
        let mut material = json!({
            "name": "Lit", "tint": lit.tint, "base_color_texture": null,
            "filter": "linear", "address": "repeat", "response": lit.response,
        });
        for (key, value) in fields.as_object().unwrap() {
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
    };
    let row = |editor: &mut ComponentWorkspace| {
        editor.ai_command("scene", "material_inspect", &json!({}))["result"]["materials"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["material_id"] == "lit")
            .unwrap()
            .clone()
    };
    let plain = row(&mut editor);
    assert!(plain["material"].get("shader_switches").is_none());
    assert!(plain.get("shader_switches_declared").is_none());

    let reply = set(
        &mut editor,
        json!({"surface_shader": MOSSY, "shader_switches": {"moss": false}}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let shown = row(&mut editor);
    assert_eq!(shown["material"]["shader_switches"], json!({"moss": false}));
    assert_eq!(
        shown["shader_switches_declared"],
        json!([{"name":"moss","default":true},{"name":"wet","default":false}])
    );

    // Omitted keeps them; they survive Save, reopen, and an edited shader.
    let edited = MOSSY.replace("override moss: bool = true;\n", "").replace(
        "  if moss { return base * vec3<f32>(0.4, 0.8, 0.3); }\n",
        "",
    );
    let reply = set(&mut editor, json!({"surface_shader": edited}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(editor.save());
    let reopened = ComponentSession::open(&path).unwrap();
    let kept = &reopened.scene().materials["lit"];
    assert_eq!(
        kept.shader_switches,
        BTreeMap::from([("moss".to_owned(), false)])
    );
    // The lost switch changes nothing in what compiles.
    let source = rot_render::resolve_material_shader(kept, None).unwrap();
    assert_eq!(&*source, edited);

    let revision = editor.session.revision();
    for (value, expected) in [
        (json!({"moss": 1}), "true or false"),
        (json!({"2nd": true}), "2nd"),
    ] {
        let reply = set(&mut editor, json!({"shader_switches": value}));
        assert_eq!(reply["ok"], false, "{reply}");
        let message = reply["error"]["message"].as_str().unwrap();
        assert!(message.contains(expected), "{message}");
    }
    assert_eq!(editor.session.revision(), revision);
    let reply = set(&mut editor, json!({"shader_switches": null}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(row(&mut editor)["material"]
        .get("shader_switches")
        .is_none());
}
