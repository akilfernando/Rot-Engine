//! The Light Shafts rows and what an AI app leaves out.
use super::*;
use rot_scene::component_scene::ComponentInstance;
use rot_scene::{Light, Transform};
use serde_json::json;

/// The texts a panel draws.
fn drawn(mut content: impl FnMut(&mut egui::Ui)) -> Vec<String> {
    let output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| content(ui));
    let texts = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    output.drop_without_applying_deltas();
    texts
}

fn shows(texts: &[String], text: Text) -> bool {
    texts.iter().any(|shown| shown == text.plain())
}

#[test]
fn the_fogs_rows_open_with_its_switch() {
    let rows = [
        Text::SceneFogShaftStrength,
        Text::SceneFogShaftScattering,
        Text::SceneFogShaftQuality,
    ];
    for enabled in [false, true] {
        let mut shafts = LightShafts {
            enabled,
            ..Default::default()
        };
        let texts = drawn(|ui| edit_fog_shafts(ui, &mut shafts));
        assert!(shows(&texts, Text::LightShafts));
        for row in rows {
            assert_eq!(shows(&texts, row), enabled, "{}", row.plain());
        }
    }
}

#[test]
fn only_points_and_spots_offer_the_switch_and_it_says_why_nothing_shows() {
    let look = |light: Light, mut on: bool, hidden| {
        drawn(|ui| {
            light_field(ui, &light.kind, &mut on, hidden);
        })
    };
    let need = Some(Text::LightShaftsNeedFog);
    for light in [Light::directional(None), Light::area(None)] {
        assert!(look(light, true, need).is_empty());
    }
    for light in [Light::point(None), Light::spot(None)] {
        let off = look(light.clone(), false, need);
        assert!(shows(&off, Text::LightShafts) && !shows(&off, Text::LightShaftsNeedFog));
        assert!(shows(
            &look(light.clone(), true, need),
            Text::LightShaftsNeedFog
        ));
        assert!(!shows(&look(light, true, None), Text::LightShaftsNeedFog));
    }
    let hdr = DisplayProfile::SurfaceHdr {
        exposure_stops: 0.0,
    };
    let mut fog = Fog::mist();
    assert_eq!(hidden_by(hdr, None), need);
    assert_eq!(hidden_by(hdr, Some(&fog)), need);
    fog.light_shafts.enabled = true;
    assert_eq!(hidden_by(hdr, Some(&fog)), None);
    assert_eq!(
        hidden_by(DisplayProfile::LegacySdr, Some(&fog)),
        Some(Text::LightShaftsSurfaceHdrOnly)
    );
}

#[test]
fn a_replaced_light_or_fog_keeps_what_an_ai_app_leaves_out() {
    let mut light = Light::spot(None);
    light.light_shafts = true;
    let mut object: ObjectNode = serde_json::from_value(json!({
        "id": "lamp", "name": "Lamp", "enabled": true, "parent": null,
        "transform": Transform::default(), "components": []
    }))
    .unwrap();
    let part = |light: &Light| ComponentInstance {
        id: "bulb".into(),
        enabled: true,
        kind: Component::Light {
            color: light.color,
            intensity: light.intensity,
            kind: light.kind.clone(),
            affects_layers: light.affects_layers,
            cookie: None,
            light_shafts: light.light_shafts,
        },
    };
    object.components.push(part(&light));
    let on = |object: &ObjectNode| {
        matches!(
            object.components[0].kind,
            Component::Light {
                light_shafts: true,
                ..
            }
        )
    };
    let sent = json!({"type": "light", "id": "bulb"});
    let named = json!({"type": "light", "id": "bulb", "light_shafts": false});
    assert_eq!(to_keep(&object, &named), None);
    let kept = to_keep(&object, &sent).expect("left out");
    light.light_shafts = false;
    object.components[0] = part(&light);
    keep(&mut object, &kept);
    assert!(on(&object));
    // Not on a light that has no switch.
    object.components[0] = part(&Light::directional(None));
    keep(&mut object, &kept);
    assert!(!on(&object));

    let mut had = Fog::mist();
    had.light_shafts.enabled = true;
    let mut fog = Some(Fog::ground_haze());
    keep_in_fog(Some(&had), &json!({"color": [0, 0, 0]}), &mut fog);
    assert!(fog.unwrap().light_shafts.enabled);
    let mut fog = Some(Fog::ground_haze());
    keep_in_fog(Some(&had), &json!({"light_shafts": {}}), &mut fog);
    assert!(!fog.unwrap().light_shafts.enabled);
    let mut none = None;
    keep_in_fog(Some(&had), &json!(null), &mut none);
    assert_eq!(none, None);
}
