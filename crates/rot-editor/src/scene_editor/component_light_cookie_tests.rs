//! The Cookie row of a light in the Inspector.
use super::*;
use rot_scene::component_scene::ComponentInstance;
use rot_scene::{Light, Transform};

fn light(id: String, texture: Option<String>) -> ObjectNode {
    let light = Light::spot(None);
    let mut object: ObjectNode = serde_json::from_value(serde_json::json!({
        "id": format!("object-{id}"), "name": id, "enabled": true, "parent": null,
        "transform": Transform::default(), "components": []
    }))
    .unwrap();
    object.components.push(ComponentInstance {
        id,
        enabled: true,
        kind: Component::Light {
            color: light.color,
            intensity: light.intensity,
            kind: light.kind,
            affects_layers: light.affects_layers,
            cookie: texture.map(LightCookie::new),
            light_shafts: false,
        },
    });
    object
}

#[test]
fn only_the_lights_past_sixteen_different_pictures_are_past_the_limit() {
    let mut objects: Vec<_> = (0..17)
        .map(|index| {
            light(
                format!("lamp-{index:02}"),
                Some(format!("picture-{index:02}")),
            )
        })
        .collect();
    objects.push(light("lamp-17".into(), Some("picture-03".into())));
    objects.push(light("lamp-18".into(), None));
    assert!(!past_limit(&objects, "lamp-15"));
    assert!(past_limit(&objects, "lamp-16"));
    assert!(!past_limit(&objects, "lamp-17"), "it shares a picture");
    assert!(!past_limit(&objects, "lamp-18"));
    // Turning another light off makes room.
    objects[0].components[0].enabled = false;
    assert!(!past_limit(&objects, "lamp-16"));
}

/// The texts one light's Cookie rows draw.
fn drawn(kind: &LightKind, cookie: Option<LightCookie>, legacy: bool, past: bool) -> Vec<String> {
    let mut value = cookie;
    let mut texts = Vec::new();
    let output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
        fields(ui, kind, &mut value, None, legacy, past);
    });
    for shape in &output.shapes {
        if let egui::Shape::Text(text) = &shape.shape {
            texts.push(text.galley.text().to_owned());
        }
    }
    output.drop_without_applying_deltas();
    texts
}

#[test]
fn spots_and_suns_offer_a_cookie_and_only_a_sun_a_size() {
    let cookie = Some(LightCookie::new("leaves"));
    let shows = |texts: &[String], text: Text| texts.iter().any(|shown| shown == text.plain());
    for kind in [Light::point(None).kind, Light::area(None).kind] {
        assert!(drawn(&kind, None, false, false).is_empty());
    }
    let spot = Light::spot(None).kind;
    let sun = Light::directional(None).kind;
    let texts = drawn(&spot, cookie.clone(), false, true);
    assert!(shows(&texts, Text::LightCookie) && !shows(&texts, Text::LightCookieSize));
    assert!(shows(&texts, Text::LightCookiePastLimit), "{texts:?}");
    let texts = drawn(&sun, None, true, false);
    assert!(shows(&texts, Text::LightCookie) && !shows(&texts, Text::LightCookieSize));
    assert!(!shows(&texts, Text::LightCookieSurfaceHdrOnly));
    let texts = drawn(&sun, cookie, true, false);
    assert!(shows(&texts, Text::LightCookieSize));
    assert!(shows(&texts, Text::LightCookieSurfaceHdrOnly));
}
