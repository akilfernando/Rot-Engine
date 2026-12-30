use super::*;
use crate::component_scene::ComponentInstance;
use glam::DQuat;

fn near(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
}

/// A steady zone: no gusts and no falloff.
fn steady(shape: WindShape) -> WindZone {
    WindZone {
        shape,
        strength: 2.0,
        gusts: 0.0,
        falloff: 0.0,
        ..WindZone::default()
    }
}

#[test]
fn a_wind_zone_round_trips_and_refuses_values_out_of_range() {
    let zone = WindZone {
        shape: WindShape::Sphere,
        size: [1.0, 2.0, 3.0],
        radius: 4.0,
        outward: true,
        strength: 2.5,
        gusts: 0.5,
        speed: 2.0,
        falloff: 0.75,
    };
    let instance = ComponentInstance {
        id: "fan".into(),
        enabled: true,
        kind: Component::WindZone(zone.clone()),
    };
    let text = serde_json::to_string(&instance).unwrap();
    assert_eq!(
        text,
        r#"{"id":"fan","enabled":true,"type":"wind_zone","shape":"sphere","size":[1.0,2.0,3.0],"radius":4.0,"outward":true,"strength":2.5,"gusts":0.5,"speed":2.0,"falloff":0.75}"#
    );
    let back: ComponentInstance = serde_json::from_str(&text).unwrap();
    assert_eq!(back, instance);
    let bare: ComponentInstance =
        serde_json::from_str(r#"{"id":"f","enabled":true,"type":"wind_zone"}"#).unwrap();
    assert_eq!(bare.kind, Component::WindZone(WindZone::default()));
    assert!(serde_json::from_str::<ComponentInstance>(
        r#"{"id":"f","enabled":true,"type":"wind_zone","force":1}"#
    )
    .is_err());

    assert!(zone.validate("fan").is_ok());
    for bad in [
        |zone: &mut WindZone| zone.size[1] = 0.0,
        |zone: &mut WindZone| zone.size[0] = f32::NAN,
        |zone: &mut WindZone| zone.radius = -1.0,
        |zone: &mut WindZone| zone.strength = 10.5,
        |zone: &mut WindZone| zone.strength = -0.1,
        |zone: &mut WindZone| zone.gusts = 1.1,
        |zone: &mut WindZone| zone.speed = f32::INFINITY,
        |zone: &mut WindZone| zone.falloff = -0.1,
    ] {
        let mut zone = zone.clone();
        bad(&mut zone);
        assert!(zone.validate("fan").is_err(), "{zone:?}");
    }
}

#[test]
fn a_zone_blows_inside_its_shape_as_its_object_stands() {
    // Turned a quarter about Y, forward (-Z) is -X; twice as wide.
    let matrix = DMat4::from_scale_rotation_translation(
        DVec3::new(2.0, 1.0, 1.0),
        DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
        DVec3::new(10.0, 1.0, 0.0),
    );
    let placed = steady(WindShape::Box).placed(&matrix, 3.0).unwrap();
    // The box is 8 along the object's X, which is the world's -Z.
    assert!(near(placed.at([10.0, 1.0, 3.9]), [-2.0, 0.0, 0.0]));
    assert!(near(placed.at([11.9, 2.9, -3.9]), [-2.0, 0.0, 0.0]));
    assert_eq!(placed.at([10.0, 1.0, 4.1]), [0.0; 3]);
    assert_eq!(placed.at([12.1, 1.0, 0.0]), [0.0; 3]);
    assert_eq!(placed.at([f32::NAN, 1.0, 0.0]), [0.0; 3]);

    let sphere = WindZone {
        outward: true,
        falloff: 1.0,
        ..steady(WindShape::Sphere)
    };
    let placed = sphere
        .placed(&DMat4::from_translation(DVec3::Y), 3.0)
        .unwrap();
    assert!(near(placed.at([1.0, 1.0, 0.0]), [1.0, 0.0, 0.0]));
    assert!(near(placed.at([0.0, 0.5, 0.0]), [0.0, -1.5, 0.0]));
    // A corner of the box round it is outside the sphere.
    assert_eq!(placed.at([1.5, 2.5, 0.0]), [0.0; 3]);
    assert_eq!(
        placed.at([0.0, 1.0, 0.0]),
        [0.0; 3],
        "no way out of the middle"
    );

    let everywhere = steady(WindShape::Scene);
    let flat = DMat4::from_scale(DVec3::new(0.0, 1.0, 1.0));
    let placed = everywhere.placed(&flat, 0.0).unwrap();
    assert!(near(placed.at([5000.0, -70.0, 3.0]), [0.0, 0.0, -2.0]));
    // Nothing is inside a box with no width, and calm air is no zone.
    assert_eq!(steady(WindShape::Box).placed(&flat, 0.0), None);
    let calm = WindZone {
        strength: 0.0,
        ..steady(WindShape::Scene)
    };
    assert_eq!(calm.placed(&DMat4::IDENTITY, 0.0), None);
}

#[test]
fn gusts_travel_downwind_and_repeat_with_the_clock() {
    let zone = WindZone {
        gusts: 0.5,
        speed: 0.5,
        ..steady(WindShape::Scene)
    };
    let at = |z: f32, time: f32| {
        zone.placed(&DMat4::IDENTITY, time)
            .unwrap()
            .at([0.0, 0.0, z])[2]
    };
    let values: Vec<f32> = (0..64).map(|step| -at(0.0, step as f32 / 32.0)).collect();
    let most = values.iter().copied().fold(0.0, f32::max);
    let least = values.iter().copied().fold(9.0, f32::min);
    assert!(
        (most - 2.0).abs() < 0.01 && (least - 1.0).abs() < 0.01,
        "{least} to {most}"
    );
    // Four units downwind (-Z) is half a gust later: a second at this speed.
    assert!((at(-4.0, 1.5) - at(0.0, 0.5)).abs() < 1e-5);
    assert_eq!(at(1.0, 7.25), at(1.0, 7.25));
    assert!((at(1.0, 7.25) - at(1.0, 9.25)).abs() < 1e-5);
    // Hours into a game the gusts are as smooth as at its start.
    assert!((at(1.0, 0.25) - at(1.0, 86_400.25)).abs() < 1e-2);
}

#[test]
fn zones_add_to_each_other_and_to_the_scenes_wind() {
    let breeze = Wind {
        direction: 90.0,
        strength: 0.4,
        speed: 0.5,
    };
    let zones = || {
        let up = DMat4::from_rotation_x(std::f64::consts::FRAC_PI_2);
        vec![
            steady(WindShape::Box)
                .placed(&DMat4::IDENTITY, 1.0)
                .unwrap(),
            steady(WindShape::Sphere).placed(&up, 1.0).unwrap(),
        ]
    };
    let field = WindField::new(breeze, zones(), 1.0);
    let alone = WindField::new(breeze, Vec::new(), 1.0);
    let point = [0.5, 0.5, 0.5];
    let both = field.zones_at(point);
    assert!(near(both, [0.0, 2.0, -2.0]), "{both:?}");
    let (all, breeze_only) = (field.at(point), alone.at(point));
    assert!(near(all, std::array::from_fn(|i| both[i] + breeze_only[i])));
    assert!(breeze_only[2] > 0.0 && breeze_only[2] <= 0.4 && breeze_only[1] == 0.0);
    // Only the box reaches its own corner.
    assert!(near(field.zones_at([1.9, 1.9, 1.9]), [0.0, 0.0, -2.0]));
    assert!(WindField::new(Wind::default(), Vec::new(), 1.0).is_calm());
    assert!(!alone.is_calm() && !field.is_calm());
}

#[test]
fn plants_lean_along_the_ground_and_no_further_than_the_most() {
    assert_eq!(plant_lean([0.3, 5.0, -0.4]), [0.3, -0.4]);
    let [x, z] = plant_lean([3.0, 0.0, 4.0]);
    assert!((x - 0.6).abs() < 1e-6 && (z - 0.8).abs() < 1e-6);
}

#[test]
fn only_enabled_zones_on_enabled_objects_blow() {
    let object = |id: &str, zones: &[(&str, bool)]| {
        let components: Vec<_> = (zones.iter())
            .map(|(id, on)| serde_json::json!({"id": id, "enabled": on, "type": "wind_zone"}))
            .collect();
        serde_json::json!({"id": id, "name": id, "enabled": true, "parent": null,
            "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "components": components})
    };
    let scene: ComponentScene = ComponentScene::read_json(
        serde_json::to_vec(&serde_json::json!({
            "format": "rot-scene", "format_version": 23,
            "scene": {"id": "s", "objects": [
                object("none", &[]),
                object("on", &[("a", true), ("b", false)]),
                object("off", &[("c", true)]),
            ]}
        }))
        .unwrap()
        .as_slice(),
    )
    .unwrap();
    let zones = WindZones::of(&scene);
    assert_eq!(zones, WindZones(vec![1, 2]));
    let matrices = vec![DMat4::IDENTITY; 3];
    let placed = zones.placed(&scene, |index| index != 2, &matrices);
    assert_eq!(placed.len(), 1);
    assert!(zones.placed(&scene, |_| true, &matrices[..1]).is_empty());
}
