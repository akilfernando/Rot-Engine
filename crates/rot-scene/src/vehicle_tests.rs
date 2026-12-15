use super::*;
use crate::component_scene::{
    ComponentInstance, ComponentScene, ComponentSession, ObjectNode, PrefabSource,
};
use crate::{ColliderShape, Scene, Session, Transform};

fn node(id: &str, parent: Option<&str>, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Transform::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components,
    }
}

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

fn body(body_type: RigidBodyType) -> Component {
    Component::RigidBody {
        body_type,
        mass: 1000.0,
        linear_damping: 0.0,
        angular_damping: 0.05,
        gravity_scale: 1.0,
        lock_translation: [false; 3],
        lock_rotation: [false; 3],
        ccd: false,
    }
}

fn collider(role: ColliderRole) -> Component {
    Component::Collider {
        role,
        offset: [0.0; 3],
        shape: ColliderShape::Box {
            half_extents: [0.5; 3],
        },
        friction: 0.5,
        bounciness: 0.0,
        one_way: None,
        material: None,
    }
}

/// A car with four wheel objects (`fl`, `fr`, `rl`, `rr`) and a cone
/// beside it.
fn car_scene(vehicle: Vehicle) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("car")).unwrap()).unwrap();
    scene.objects.push(node(
        "car",
        None,
        vec![
            part("car-body", body(RigidBodyType::Dynamic)),
            part("car-box", collider(ColliderRole::Blocker)),
            part("car-vehicle", Component::Vehicle(vehicle)),
        ],
    ));
    for id in ["fl", "fr", "rl", "rr"] {
        scene.objects.push(node(id, Some("car"), Vec::new()));
    }
    scene.objects.push(node("cone", None, Vec::new()));
    scene
}

fn wheeled() -> Vehicle {
    let mut vehicle = Vehicle::default();
    for (wheel, id) in vehicle.wheels.iter_mut().zip(["fl", "fr", "rl", "rr"]) {
        wheel.object = Some(id.into());
    }
    vehicle
}

fn vehicle_of<'a>(scene: &'a ComponentScene, object: &str) -> &'a Vehicle {
    let object = scene.objects.iter().find(|item| item.id == object).unwrap();
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Vehicle(vehicle) => Some(vehicle),
            _ => None,
        })
        .unwrap()
}

#[test]
fn vehicle_round_trips_and_defaults_are_omitted() {
    let plain = car_scene(Vehicle::default());
    plain.validate().unwrap();
    let mut bytes = Vec::new();
    plain.write_json(&mut bytes).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("\"type\": \"vehicle\""), "{text}");
    for field in [
        "max_engine_force",
        "max_brake_force",
        "max_steer_degrees",
        "radius",
        "rest_length",
        "stiffness",
        "damping",
        "grip",
        "\"object\"",
    ] {
        assert!(!text.contains(field), "{field}: {text}");
    }
    assert!(text.contains("\"wheels\"") && text.contains("\"position\""));
    assert_eq!(ComponentScene::read_json(bytes.as_slice()).unwrap(), plain);
    // The default car: front pair steers, rear pair drives.
    let wheels = &vehicle_of(&plain, "car").wheels;
    assert_eq!(wheels.len(), 4);
    assert!(wheels[..2]
        .iter()
        .all(|wheel| wheel.steers && !wheel.drives));
    assert!(wheels[2..]
        .iter()
        .all(|wheel| wheel.drives && !wheel.steers));

    let mut full = wheeled();
    full.max_engine_force = 9000.0;
    full.max_brake_force = 100.0;
    full.max_steer_degrees = 12.0;
    full.wheels[0] = Wheel {
        object: Some("fl".into()),
        position: [-1.0, 0.25, -1.5],
        radius: 0.4,
        rest_length: 0.2,
        stiffness: 50_000.0,
        damping: 3_000.0,
        grip: 0.8,
        steers: true,
        drives: true,
    };
    let scene = car_scene(full.clone());
    scene.validate().unwrap();
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let back = ComponentScene::read_json(bytes.as_slice()).unwrap();
    assert_eq!(back, scene);
    assert_eq!(vehicle_of(&back, "car"), &full);
}

#[test]
fn vehicle_validation_names_what_is_wrong() {
    let error = |scene: ComponentScene| scene.validate().unwrap_err().to_string();

    // The Rigid Body rule.
    let mut scene = car_scene(wheeled());
    scene.objects[0].components.remove(0);
    assert!(error(scene).contains("needs a Dynamic Rigid Body"));
    let mut scene = car_scene(wheeled());
    scene.objects[0].components[0].kind = body(RigidBodyType::Kinematic);
    assert!(error(scene).contains("needs a Dynamic Rigid Body"));

    // Counts.
    let mut none = wheeled();
    none.wheels.clear();
    assert!(error(car_scene(none)).contains("1 to 8 wheels"));
    let nine = Vehicle {
        wheels: vec![Wheel::default(); 9],
        ..Vehicle::default()
    };
    assert!(error(car_scene(nine)).contains("1 to 8 wheels"));
    let eight = Vehicle {
        wheels: vec![Wheel::default(); 8],
        ..Vehicle::default()
    };
    car_scene(eight).validate().unwrap();

    // Ranges.
    type Edit = fn(&mut Vehicle);
    let cases: [(&str, Edit); 9] = [
        ("max_engine_force", |v| v.max_engine_force = -1.0),
        ("max_brake_force", |v| v.max_brake_force = f32::NAN),
        ("max_steer_degrees", |v| v.max_steer_degrees = 90.0),
        ("wheel 2 radius", |v| v.wheels[1].radius = 0.0),
        ("wheel 1 rest_length", |v| v.wheels[0].rest_length = -0.1),
        ("wheel 3 stiffness", |v| v.wheels[2].stiffness = 0.0),
        ("wheel 4 damping", |v| v.wheels[3].damping = f32::INFINITY),
        ("wheel 1 grip", |v| v.wheels[0].grip = -1.0),
        ("wheel 1 position", |v| v.wheels[0].position[1] = f32::NAN),
    ];
    for (name, edit) in cases {
        let mut vehicle = wheeled();
        edit(&mut vehicle);
        let message = error(car_scene(vehicle));
        assert!(message.contains(name), "{name}: {message}");
    }

    // References.
    let mut vehicle = wheeled();
    vehicle.wheels[0].object = Some("ghost".into());
    assert!(error(car_scene(vehicle)).contains("wheel 1 references missing object ghost"));
    let mut vehicle = wheeled();
    vehicle.wheels[1].object = Some("cone".into());
    assert!(error(car_scene(vehicle)).contains("must be a child of car"));
    let mut vehicle = wheeled();
    vehicle.wheels[1].object = Some("fl".into());
    assert!(error(car_scene(vehicle)).contains("two wheels on object fl"));

    // A wheel, or anything under it, holds no body and no blocker.
    let mut scene = car_scene(wheeled());
    scene.objects[1]
        .components
        .push(part("fl-box", collider(ColliderRole::Blocker)));
    assert!(error(scene).contains("cannot hold a Rigid Body or a blocking Collider"));
    let mut scene = car_scene(wheeled());
    scene.objects.push(node(
        "hub",
        Some("rr"),
        vec![part("hub-body", body(RigidBodyType::Kinematic))],
    ));
    let message = error(scene);
    assert!(
        message.contains("rr") && message.contains("hub"),
        "{message}"
    );
    // A sensor on a wheel is fine.
    let mut scene = car_scene(wheeled());
    scene.objects[1]
        .components
        .push(part("fl-sensor", collider(ColliderRole::Sensor)));
    scene.validate().unwrap();

    // One per object.
    let mut twice = car_scene(wheeled());
    twice.objects[0].components.push(part(
        "car-vehicle-2",
        Component::Vehicle(Vehicle::default()),
    ));
    assert!(error(twice).contains("more than one Vehicle"));
}

#[test]
fn vehicle_wheels_follow_prefab_placement_and_duplication() {
    let scene = car_scene(wheeled());
    let prefab = PrefabSource::from_selection(&scene, "car").unwrap();
    let mut session = ComponentSession::new(scene).unwrap();
    session
        .place_prefab(
            0,
            "car-prefab".into(),
            "cd".repeat(32),
            &prefab,
            "placed",
            Transform::default(),
            None,
        )
        .unwrap();
    let parts = &session.scene().prefabs["placed"].parts;
    let placed = vehicle_of(session.scene(), &parts["car"].object);
    for (wheel, id) in placed.wheels.iter().zip(["fl", "fr", "rl", "rr"]) {
        assert_eq!(wheel.object.as_deref(), Some(parts[id].object.as_str()));
    }

    let revision = session.revision();
    let copy = session.duplicate_selection(revision, &["car"]).unwrap();
    let copied = vehicle_of(session.scene(), &copy.object_ids["car"]);
    for (wheel, id) in copied.wheels.iter().zip(["fl", "fr", "rl", "rr"]) {
        assert_eq!(wheel.object.as_ref(), Some(&copy.object_ids[id]));
    }
    // The original still shows its own wheels.
    assert_eq!(
        vehicle_of(session.scene(), "car").wheels[0]
            .object
            .as_deref(),
        Some("fl")
    );
}
