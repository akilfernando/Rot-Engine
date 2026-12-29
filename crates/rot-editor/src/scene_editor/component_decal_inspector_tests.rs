//! The Decal's Normal Map, Normal Strength, Roughness and Metallic in the
//! Inspector and through MCP: each edit is one Undo step, and the Normal
//! Map picker says when the chosen texture is not Linear data.
use super::component_inspector_commit_tests::Rig;
use super::*;
use rot_assets::TextureRole;
use rot_scene::component_scene::{ComponentInstance, ComponentScene};
use rot_scene::decal::Decal;
use serde_json::json;

fn rig(decal: Decal) -> Rig {
    Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "mark-decal".into(),
            enabled: true,
            kind: Component::Decal(decal),
        })
    })
}

fn stored(scene: &ComponentScene) -> Decal {
    match &scene.objects[0].components[0].kind {
        Component::Decal(decal) => decal.clone(),
        other => panic!("not a decal: {other:?}"),
    }
}

/// Type `value` into `field`, press Enter, and check the one Undo step.
fn typed(decal: Decal, field: Text, value: &str, check: impl FnOnce(&Decal) -> bool) {
    let mut rig = rig(decal);
    let before = rig.editor.session.scene().clone();
    rig.type_in(field, value);
    assert_eq!(
        rig.editor.session.revision(),
        0,
        "typing stays in the field"
    );
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, field.plain(), |scene| {
        assert!(check(&stored(scene)), "{:?}", stored(scene))
    });
}

#[test]
fn decal_roughness_metallic_and_normal_strength_enter_save_one_edit_each() {
    typed(Decal::default(), Text::Roughness, "0.15", |decal| {
        decal.roughness == 0.15
    });
    typed(Decal::default(), Text::Metallic, "0.5", |decal| {
        decal.metallic == 0.5
    });
    let dented = Decal {
        normal_texture: Some("dents".into()),
        ..Decal::default()
    };
    typed(dented, Text::DecalNormalStrength, "1.5", |decal| {
        decal.normal_strength == 1.5
    });
}

#[test]
fn decal_fields_refuse_typed_values_outside_their_range() {
    for (field, value) in [(Text::Roughness, "0"), (Text::Metallic, "3")] {
        let mut rig = rig(Decal::default());
        rig.type_in(field, value);
        rig.key(egui::Key::Enter);
        let id = component_field::test_field(&rig.ctx, field).unwrap();
        assert_eq!(
            rig.ctx
                .data(|data| data.get_temp::<bool>(id.with("number-warning"))),
            Some(true),
            "{value} in {}",
            field.plain()
        );
        assert_eq!(rig.editor.session.revision(), 0);
    }
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
    fn collect(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                texts.push((text.galley.job.text.clone(), rect));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in shapes {
        collect(&clipped.shape, &mut found);
    }
    found
}

/// Click the topmost drawn `text` and return the next frame's shapes.
fn click(rig: &mut Rig, text: &str) -> Vec<egui::epaint::ClippedShape> {
    let shown = texts(&rig.frame(vec![]));
    let at = shown
        .iter()
        .rev()
        .find(|(drawn, _)| drawn == text)
        .unwrap_or_else(|| panic!("{text:?} is not drawn in {shown:?}"))
        .1
        .center();
    rig.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        rig.frame(vec![egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    rig.frame(vec![])
}

fn shows(shapes: &[egui::epaint::ClippedShape], text: &str) -> bool {
    texts(shapes).iter().any(|(drawn, _)| drawn == text)
}

/// A project with a Linear data normal map and a Base Color image.
fn assets(folder: &tempfile::TempDir) -> rot_assets::AssetStore {
    for (name, pixel) in [
        ("dents.png", [128, 128, 255, 255]),
        ("paint.png", [200, 40, 40, 255]),
    ] {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixel)
            .unwrap();
        std::fs::write(folder.path().join(name), png).unwrap();
    }
    let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
    assets
        .import_texture("dents", "dents.png", TextureRole::Data)
        .unwrap();
    assets.import("paint", "paint.png").unwrap();
    assets
}

#[test]
fn decal_normal_map_picker_is_one_undo_step_and_notes_a_colour_texture() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = rig(Decal {
        texture: Some("paint".into()),
        ..Decal::default()
    });
    rig.editor.assets = Some(assets(&folder));
    let before = rig.editor.session.scene().clone();
    let shapes = rig.frame(vec![]);
    assert!(shows(&shapes, Text::DecalNormalMap.plain()));
    // Normal Strength shows only with a Normal Map.
    assert!(!shows(&shapes, Text::DecalNormalStrength.plain()));
    assert!(!shows(&shapes, Text::DecalNormalMapNotData.plain()));
    // The Texture shows paint.png; the Normal Map is the only None.
    click(&mut rig, Text::ComponentNoTexture.plain());
    let shapes = click(&mut rig, "dents.png");
    assert_eq!(
        stored(rig.editor.session.scene()).normal_texture.as_deref(),
        Some("dents")
    );
    assert!(shows(&shapes, Text::DecalNormalStrength.plain()));
    assert!(!shows(&shapes, Text::DecalNormalMapNotData.plain()));
    rig.assert_change(before, Text::DecalNormalMap.plain(), |scene| {
        assert_eq!(stored(scene).normal_texture.as_deref(), Some("dents"));
    });
    // After Undo: a Base Color texture may be picked; the Inspector says it needs Linear data.
    click(&mut rig, Text::ComponentNoTexture.plain());
    let shapes = click(&mut rig, "paint.png");
    assert_eq!(
        stored(rig.editor.session.scene()).normal_texture.as_deref(),
        Some("paint")
    );
    assert!(shows(&shapes, Text::DecalNormalMapNotData.plain()));
}

#[test]
fn decal_shine_and_normal_map_round_trip_through_mcp_with_undo() {
    let folder = tempfile::tempdir().unwrap();
    let mut rig = rig(Decal::default());
    rig.editor.assets = Some(assets(&folder));
    let object = rig.editor.session.scene().objects[0].id.clone();
    let edit = |rig: &mut Rig, fields: serde_json::Value| {
        let mut component = json!({"id":"mark-decal", "enabled":true, "type":"decal"});
        component
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        rig.editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":rig.editor.session.revision().to_string(),
                "expected_asset_revision":rig.editor.assets.as_ref().unwrap().revision().to_string(),
                "edits":[{"operation":"replace", "object_id":object, "component":component}],
            }),
        )
    };
    let before = rig.editor.session.scene().clone();
    let changed = edit(
        &mut rig,
        json!({"normal_texture":"dents", "normal_strength":1.25, "roughness":0.1, "metallic":0.3}),
    );
    assert_eq!(changed["ok"], true, "{changed}");
    let inspected = rig.editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":object, "component_id":"mark-decal"}),
    );
    let component = &inspected["result"]["component"];
    assert_eq!(component["normal_texture"], "dents", "{inspected}");
    assert_eq!(component["normal_strength"].as_f64().unwrap() as f32, 1.25);
    assert_eq!(component["roughness"].as_f64().unwrap() as f32, 0.1);
    assert_eq!(component["metallic"].as_f64().unwrap() as f32, 0.3);
    let revision = rig.editor.session.revision();
    for invalid in [
        json!({"normal_strength":2.5}),
        json!({"roughness":0.0}),
        json!({"metallic":1.5}),
        json!({"normal_texture":"not an id"}),
    ] {
        let refused = edit(&mut rig, invalid.clone());
        assert_eq!(refused["ok"], false, "{invalid}: {refused}");
    }
    assert_eq!(rig.editor.session.revision(), revision);
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before, "one Undo step");
    // Back at their defaults, the fields leave the saved file.
    let saved = serde_json::to_value(stored(rig.editor.session.scene())).unwrap();
    for field in ["normal_texture", "normal_strength", "roughness", "metallic"] {
        assert!(saved.get(field).is_none(), "{field}: {saved}");
    }
}
