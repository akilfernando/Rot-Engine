use super::*;
use crate::component_scene::ComponentInstance;
use crate::sprite::SpriteRenderer;
use crate::tilemap::Tilemap;
use crate::MaterialResponse;
use glam::{DQuat, DVec3};

fn object(light: Light2d, enabled: bool) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "torch".into(),
        name: "Torch".into(),
        enabled: true,
        parent: None,
        transform: crate::Transform::default(),
        components: vec![ComponentInstance {
            id: "glow".into(),
            enabled,
            kind: Component::Light2d(light),
        }],
    }
}

fn resolve(light: Light2d, world: DMat4) -> Option<DrawLight2d> {
    DrawLight2d::resolve(
        &object(light, true),
        0,
        world,
        &SortingLayers::default(),
        None,
    )
}

#[test]
fn a_light_round_trips_and_leaves_out_what_it_does_not_limit() {
    let light = Light2d::default();
    light.validate("glow").unwrap();
    let wire = serde_json::to_value(&light).unwrap();
    assert_eq!(
        wire,
        serde_json::json!({"kind": "point", "color": [1.0, 1.0, 1.0], "intensity": 1.0,
            "inner_radius": 0.0, "outer_radius": 4.0})
    );
    let light = Light2d {
        kind: Light2dKind::Global,
        angle: 60.0,
        sorting_layers: vec![2],
        min_order: -4,
        max_order: 9,
        ..light
    };
    let wire = serde_json::to_string(&light).unwrap();
    assert_eq!(serde_json::from_str::<Light2d>(&wire).unwrap(), light);
    let part: ComponentInstance = serde_json::from_value(serde_json::json!({
        "id": "glow", "enabled": true, "type": "light_2d"
    }))
    .unwrap();
    assert_eq!(part.kind, Component::Light2d(Light2d::default()));
}

#[test]
fn every_field_is_bounded() {
    let reject = |field: &str, change: fn(&mut Light2d)| {
        let mut light = Light2d::default();
        change(&mut light);
        let error = light.validate("glow").unwrap_err().to_string();
        assert!(error.contains(field), "{error}");
    };
    reject("color", |light| light.color[1] = 1.5);
    reject("intensity", |light| light.intensity = f32::NAN);
    reject("inner radius", |light| light.inner_radius = 5.0);
    reject("outer radius", |light| light.outer_radius = 0.0);
    reject("angle", |light| light.angle = 0.0);
    reject("order range", |light| light.min_order = 40_000);
    reject("order range", |light| {
        light.min_order = 2;
        light.max_order = 1;
    });
    reject("sorting layers", |light| light.sorting_layers = vec![0; 33]);
}

/// Files and draws of sprites and tilemaps without Lit stay as they were.
#[test]
fn lit_is_absent_when_off_and_changes_only_the_response() {
    let (sprite, map) = (SpriteRenderer::default(), Tilemap::default());
    for wire in [
        serde_json::to_string(&sprite).unwrap(),
        serde_json::to_string(&map).unwrap(),
    ] {
        assert!(!wire.contains("lit"), "{wire}");
    }
    assert_eq!(sprite.material().response, MaterialResponse::Unlit);
    assert_eq!(map.material().response, MaterialResponse::Unlit);
    let lit_sprite = SpriteRenderer {
        lit: true,
        ..sprite.clone()
    };
    let lit_map = Tilemap { lit: true, ..map };
    let material = lit_sprite.material();
    assert_eq!(material.response, MaterialResponse::Lit2d);
    assert_eq!(lit_map.material().response, MaterialResponse::Lit2d);
    let unlit = crate::OpaqueMaterial {
        response: MaterialResponse::Unlit,
        ..material
    };
    assert_eq!(unlit, sprite.material());
    let wire = serde_json::to_string(&lit_sprite).unwrap();
    assert_eq!(
        serde_json::from_str::<SpriteRenderer>(&wire).unwrap(),
        lit_sprite
    );
    let wire = serde_json::to_string(&lit_map).unwrap();
    assert_eq!(serde_json::from_str::<Tilemap>(&wire).unwrap(), lit_map);
}

#[test]
fn a_light_reaches_the_layers_and_orders_it_names() {
    let (layers, front) = SortingLayers::default().added("Front").unwrap();
    let (layers, top) = layers.added("Top").unwrap();
    let reaches = |light: &Light2d, layer, order| {
        light
            .reach(&layers)
            .iter()
            .any(|[low, high]| (*low..=*high).contains(&layers.sort_key(layer, order)))
    };
    let every = Light2d::default();
    for layer in [0, front, top] {
        for order in [-32_768, 0, 32_767] {
            assert!(reaches(&every, layer, order));
        }
    }
    let some = Light2d {
        sorting_layers: vec![front],
        min_order: -1,
        max_order: 2,
        ..Light2d::default()
    };
    assert!(reaches(&some, front, -1) && reaches(&some, front, 2));
    assert!(!reaches(&some, front, -2) && !reaches(&some, front, 3));
    assert!(!reaches(&some, 0, 0) && !reaches(&some, top, 0));
    // An order range alone holds on every layer.
    let orders = Light2d {
        sorting_layers: Vec::new(),
        ..some.clone()
    };
    assert!(reaches(&orders, top, 0) && !reaches(&orders, top, 3));
    // A removed layer is Default for a light as it is for a sprite.
    let gone = Light2d {
        sorting_layers: vec![77],
        ..some
    };
    assert!(reaches(&gone, 0, 0) && reaches(&gone, 77, 0) && !reaches(&gone, front, 0));
}

#[test]
fn a_light_follows_its_object_but_not_its_scale() {
    let world = DMat4::from_scale_rotation_translation(
        DVec3::new(3.0, 0.5, 1.0),
        DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2),
        DVec3::new(1.0, 2.0, 3.0),
    );
    let light = resolve(Light2d::default(), world).unwrap();
    assert_eq!(light.center, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(light.outer_radius, 4.0);
    assert!((light.up - Vec3::NEG_X).length() < 1e-6, "{:?}", light.up);
    assert!((light.right - Vec3::Y).length() < 1e-6);
    // A light squashed flat gives none, and nothing that is not a number.
    let flat = resolve(Light2d::default(), DMat4::from_scale(DVec3::ZERO)).unwrap();
    assert_eq!((flat.right, flat.up), (Vec3::ZERO, Vec3::ZERO));
}

#[test]
fn a_script_changes_a_light_and_a_dark_one_is_left_out() {
    let set = Light2dRuntimeOverride {
        enabled: Some(true),
        intensity: Some(2.0),
        color: Some([0.5, 0.25, 0.0]),
        outer_radius: Some(1.0),
    };
    let light = Light2d {
        inner_radius: 3.0,
        ..Light2d::default()
    };
    let owner = object(light.clone(), false);
    let layers = SortingLayers::default();
    let draw = |set| DrawLight2d::resolve(&owner, 0, DMat4::IDENTITY, &layers, set);
    assert!(draw(None).is_none());
    let lit = draw(Some(&set)).unwrap();
    assert_eq!(lit.color, [1.0, 0.5, 0.0]);
    assert_eq!((lit.inner_radius, lit.outer_radius), (1.0, 1.0));
    for dark in [
        Light2d {
            intensity: 0.0,
            ..light.clone()
        },
        Light2d {
            color: [0.0; 3],
            ..light
        },
    ] {
        assert!(resolve(dark, DMat4::IDENTITY).is_none());
    }
}
