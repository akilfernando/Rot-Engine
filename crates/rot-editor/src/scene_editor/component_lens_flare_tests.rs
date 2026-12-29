//! The Lens Flare in the Inspector and through MCP: presets, elements and
//! numbers are one Undo step each, and its pictures are found and checked.
use super::component_inspector::AddComponent;
use super::component_inspector_commit_tests::Rig;
use super::*;
use rot_scene::component_scene::{ComponentInstance, ComponentScene};
use rot_scene::lens_flare::{FlareElement, FlarePreset, FlareShape, LensFlare};
use serde_json::json;

fn rig(flare: LensFlare) -> Rig {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "glare".into(),
            enabled: true,
            kind: Component::LensFlare(flare),
        })
    });
    // Sections open over a few frames.
    for _ in 0..3 {
        rig.frame(vec![]);
    }
    rig
}

fn stored(scene: &ComponentScene) -> LensFlare {
    match &scene.objects[0].components[0].kind {
        Component::LensFlare(flare) => flare.clone(),
        other => panic!("not a flare: {other:?}"),
    }
}

fn find(shape: &egui::Shape, text: &str, found: &mut Option<egui::Pos2>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| find(shape, text, found)),
        egui::Shape::Text(drawn) if drawn.galley.job.text == text => {
            *found = Some(drawn.pos + drawn.galley.rect.center().to_vec2());
        }
        _ => {}
    }
}

/// Click the last drawn `text`.
fn click(rig: &mut Rig, text: &str) {
    let mut found = None;
    for clipped in rig.frame(vec![]) {
        find(&clipped.shape, text, &mut found);
    }
    let pos = found.unwrap_or_else(|| panic!("{text:?} is not drawn"));
    rig.frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        rig.frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    rig.frame(vec![]);
}

#[test]
fn a_preset_and_an_added_element_are_one_undo_step_each() {
    let bright = LensFlare {
        intensity: 3.0,
        color: [1.0, 0.5, 0.25],
        ..Default::default()
    };
    let mut rig = rig(bright.clone());
    let before = rig.editor.session.scene().clone();
    click(&mut rig, Text::FlareLamp.plain());
    rig.assert_change(before, Text::FlarePreset.plain(), |scene| {
        let lamp = FlarePreset::Lamp.flare();
        let expected = LensFlare {
            intensity: bright.intensity,
            color: bright.color,
            ..lamp
        };
        assert_eq!(stored(scene), expected, "Intensity and Color stay");
    });
    let mut rig = self::rig(bright.clone());
    let before = rig.editor.session.scene().clone();
    click(&mut rig, Text::FlareAddElement.plain());
    rig.assert_change(before, Text::FlareElements.plain(), |scene| {
        let mut expected = bright.clone();
        expected.elements.push(FlareElement::default());
        assert_eq!(stored(scene), expected);
    });
}

#[test]
fn a_typed_source_radius_is_one_undo_step_and_an_object_holds_one_flare() {
    let mut rig = rig(LensFlare::default());
    let before = rig.editor.session.scene().clone();
    let object = &before.objects[0];
    let can_add = component_lens_flare::can_add;
    assert!(!can_add(&AddComponent::LensFlare, object));
    assert!(can_add(&AddComponent::Light, object));
    assert!(can_add(&AddComponent::LensFlare, &before.objects[1]));
    rig.type_in(Text::FlareSourceRadius, "2.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::FlareSourceRadius.plain(), |scene| {
        assert_eq!(stored(scene).source_radius, 2.5)
    });
}

#[test]
fn a_flare_picture_goes_through_mcp_and_find_uses_lists_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255, 200, 100, 255])
        .unwrap();
    std::fs::write(folder.path().join("star.png"), png).unwrap();
    let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
    assets.import("star", "star.png").unwrap();
    let mut rig = rig(LensFlare::default());
    rig.editor.assets = Some(assets);
    let object = rig.editor.session.scene().objects[0].id.clone();
    let edit = |rig: &mut Rig, elements: serde_json::Value| {
        rig.editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":rig.editor.session.revision().to_string(),
                "expected_asset_revision":rig.editor.assets.as_ref().unwrap().revision().to_string(),
                "edits":[{"operation":"replace", "object_id":object, "component":{
                    "id":"glare", "enabled":true, "type":"lens_flare", "elements":elements,
                }}],
            }),
        )
    };
    let changed = edit(
        &mut rig,
        json!([{"shape":"texture", "texture":"star", "position":1.5}]),
    );
    assert_eq!(changed["ok"], true, "{changed}");
    let flare = stored(rig.editor.session.scene());
    assert_eq!(flare.elements[0].shape, FlareShape::Texture);
    assert_eq!(flare.elements[0].texture.as_deref(), Some("star"));
    let revision = rig.editor.session.revision();
    for (refused, why) in [
        (json!([{"texture":"no-such-picture"}]), "missing picture"),
        (json!([{"position":9}]), "position"),
        (json!([{"glow":1}]), "unknown field"),
    ] {
        let answer = edit(&mut rig, refused);
        assert_eq!(answer["ok"], false, "{why}: {answer}");
    }
    assert_eq!(rig.editor.session.revision(), revision);
    let uses = rig.editor.ai_command(
        "session",
        "asset_inspect",
        &json!({"usage_asset_id":"star"}),
    );
    assert_eq!(uses["result"]["uses"][0]["slot"], "lens_flare", "{uses}");
}
