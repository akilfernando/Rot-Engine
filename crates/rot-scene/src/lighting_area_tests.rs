//! Area Lights and cookies in scene data: what a file holds and what is
//! refused.
use super::*;
use serde_json::json;

#[test]
fn an_area_light_stores_only_what_is_not_the_default() {
    let light = Light::area(None);
    let stored = serde_json::to_value(&light.kind).unwrap();
    assert_eq!(
        stored,
        json!({"type":"area","shape":{"type":"rectangle","width":1.0,"height":1.0},"range":10.0})
    );
    assert_eq!(
        serde_json::from_value::<LightKind>(stored).unwrap(),
        light.kind
    );
    let disc = json!({"type":"area","shape":{"type":"disc","radius":0.5},"range":4.0,
        "two_sided":true});
    let kind: LightKind = serde_json::from_value(disc.clone()).unwrap();
    assert_eq!(serde_json::to_value(&kind).unwrap(), disc);
    // The other kinds are written as they always were.
    for (light, text) in [
        (Light::point(None), r#"{"type":"point","range":"#),
        (Light::spot(None), r#"{"type":"spot","range":"#),
        (Light::directional(None), r#"{"type":"directional"}"#),
    ] {
        let written = serde_json::to_string(&light).unwrap();
        assert!(written.contains(text), "{written}");
        assert!(!written.contains("cookie") && !written.contains("two_sided"));
    }
}

#[test]
fn an_area_lights_size_and_range_are_checked() {
    let lights = |light: Light| Lighting::Authored {
        ambient: Ambient::default(),
        lights: BTreeMap::from([("window".to_owned(), light)]),
    };
    let with = |shape: AreaShape| {
        let mut light = Light::area(None);
        if let LightKind::Area { shape: held, .. } = &mut light.kind {
            *held = shape;
        }
        lights(light).validate_clustered()
    };
    let rectangle = |width, height| with(AreaShape::Rectangle { width, height });
    rectangle(0.01, 1000.0).unwrap();
    with(AreaShape::Disc { radius: 500.0 }).unwrap();
    for bad in [0.0, -1.0, 1001.0, f32::NAN, f32::INFINITY] {
        assert!(rectangle(bad, 1.0).is_err(), "{bad}");
        assert!(rectangle(1.0, bad).is_err(), "{bad}");
        assert!(with(AreaShape::Disc { radius: bad }).is_err(), "{bad}");
    }
    let mut light = Light::area(None);
    if let LightKind::Area { range, .. } = &mut light.kind {
        *range = 0.0;
    }
    assert!(lights(light).validate_clustered().is_err());
}

#[test]
fn an_area_shape_changes_to_the_other_and_measures_itself() {
    let window = AreaShape::Rectangle {
        width: 3.0,
        height: 4.0,
    };
    assert_eq!(window.area(), 12.0);
    assert_eq!(window.half_size(), [1.5, 2.0]);
    assert_eq!(window.reach(), 2.5);
    let disc = window.as_disc();
    assert_eq!(disc, AreaShape::Disc { radius: 1.5 });
    assert_eq!(disc.reach(), 1.5);
    assert_eq!(
        disc.as_rectangle(),
        AreaShape::Rectangle {
            width: 3.0,
            height: 3.0
        }
    );
}

#[test]
fn a_spot_or_a_sun_stores_its_cookie_and_other_lights_refuse_one() {
    let stored = json!({"texture":"leaves","size":4.0});
    let cookie: LightCookie = serde_json::from_value(stored.clone()).unwrap();
    assert_eq!(serde_json::to_value(&cookie).unwrap(), stored);
    // The default size is left out.
    let plain = LightCookie::new("leaves");
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        json!({"texture":"leaves"})
    );
    let lights = |mut light: Light, cookie: &LightCookie| {
        light.cookie = Some(cookie.clone());
        Lighting::Authored {
            ambient: Ambient::default(),
            lights: BTreeMap::from([("lamp".to_owned(), light)]),
        }
        .validate_clustered()
    };
    lights(Light::spot(None), &cookie).unwrap();
    lights(Light::directional(None), &cookie).unwrap();
    assert!(lights(Light::point(None), &cookie).is_err());
    assert!(lights(Light::area(None), &cookie).is_err());
    for size in [0.0, -1.0, 10_001.0, f32::NAN] {
        let bad = LightCookie {
            size,
            ..cookie.clone()
        };
        assert!(lights(Light::directional(None), &bad).is_err(), "{size}");
    }
}

#[test]
fn a_sun_with_a_cookie_keeps_the_turn_about_its_direction() {
    let turn = DQuat::from_euler(EulerRot::ZYX, 0.4, 0.7, -1.1);
    let world = DMat4::from_scale_rotation_translation(
        DVec3::new(2.0, 0.5, 3.0),
        turn,
        DVec3::new(1.0, 2.0, 3.0),
    );
    let [x, y, z] = turned_sun_rotation(world).unwrap().map(f64::from);
    let kept = DQuat::from_euler(EulerRot::ZYX, z, y, x);
    assert!(kept.angle_between(turn) < 1e-5);
    // A flattened object still gives a whole rotation.
    let flat = DMat4::from_cols(
        DVec3::X.extend(0.0),
        glam::DVec4::ZERO,
        DVec3::NEG_Z.extend(0.0),
        glam::DVec4::W,
    );
    assert!(turned_sun_rotation(flat)
        .unwrap()
        .iter()
        .all(|v| v.is_finite()));
}
