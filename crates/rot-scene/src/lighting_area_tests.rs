//! Area Lights in scene data: what a file holds and what is refused.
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
