//! A Polygon collider blocks and is found by queries along its outline,
//! concave parts included.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, ColliderShape, Outline, RigidBodyType};

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits};

/// A fixed object at `at` whose only collider is the outline `points`.
fn polygon(id: &str, at: [f32; 3], points: &[[f32; 2]]) -> ObjectNode {
    let mut object = box_object(id, at, [0.5; 3], None);
    object.components.remove(0);
    if let Component::Collider { shape, .. } = &mut object.components[0].kind {
        *shape = ColliderShape::Polygon {
            points: Outline::new(points).unwrap(),
            depth: 1.0,
        };
    }
    object
}

/// A dynamic body held in the XY plane that does not turn.
fn planar(mut object: ObjectNode, sphere: Option<f32>) -> ObjectNode {
    if let Some(radius) = sphere {
        if let Component::Collider { shape, .. } = &mut object.components[1].kind {
            *shape = ColliderShape::Sphere { radius };
        }
    }
    let mut body = rb_component(&format!("{}-rb", object.id), RigidBodyType::Dynamic);
    if let Component::RigidBody {
        lock_translation,
        lock_rotation,
        ..
    } = &mut body.kind
    {
        lock_translation[2] = true;
        *lock_rotation = [true; 3];
    }
    object.components.push(body);
    object
}

/// Sets every Collider on `object` to `friction`.
fn rough(mut object: ObjectNode, friction: f32) -> ObjectNode {
    for component in &mut object.components {
        if let Component::Collider {
            friction: value, ..
        } = &mut component.kind
        {
            *value = friction;
        }
    }
    object
}

fn run(scene: &ComponentScene, ticks: usize) -> crate::Runtime {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
    }
    runtime
}

#[test]
fn a_body_rests_on_a_gentle_ramp_and_slides_down_a_steep_one() {
    let at = |runtime: &crate::Runtime, id: &str| runtime.object_translation(id).unwrap();
    let mut scene = base_scene();
    // Friction 1 holds a box on a rise of 1 in 4 (14 degrees) but not on
    // one of 4 in 3 (53 degrees).
    scene.objects.push(rough(
        polygon("gentle", [0.0; 3], &[[0.0, 0.0], [6.0, 0.0], [6.0, 1.5]]),
        1.0,
    ));
    scene.objects.push(rough(
        polygon(
            "steep",
            [20.0, 0.0, 0.0],
            &[[0.0, 0.0], [3.0, 0.0], [3.0, 4.0]],
        ),
        1.0,
    ));
    let body = |id: &str, x: f32, y: f32| {
        rough(
            planar(box_object(id, [x, y, 0.0], [0.3; 3], None), None),
            1.0,
        )
    };
    scene.objects.push(body("holds", 3.0, 1.6));
    scene.objects.push(body("slides", 22.0, 3.6));
    let settled = run(&scene, 60);
    let later = run(&scene, 180);
    let holds = (at(&settled, "holds"), at(&later, "holds"));
    // On the slope y = x / 4, a box 0.6 tall stands a little above it.
    assert!(
        holds.0[1] > holds.0[0] / 4.0 && holds.0[1] < holds.0[0] / 4.0 + 0.5,
        "rests on the ramp: {holds:?}"
    );
    assert!(
        (holds.1[0] - holds.0[0]).abs() < 0.01 && (holds.1[1] - holds.0[1]).abs() < 0.01,
        "stays: {holds:?}"
    );
    let slides = (at(&settled, "slides"), at(&later, "slides"));
    assert!(slides.1[0] < slides.0[0] - 0.3, "slides down: {slides:?}");
    assert!(slides.1[1] < slides.0[1], "and drops: {slides:?}");
}

#[test]
fn a_concave_l_holds_a_ball_in_its_inner_corner() {
    let mut scene = base_scene();
    // A floor 1 high along x = 0..4 and a wall 1 wide up x = 0..1. Its
    // hull would fill the corner up to the line from (4, 1) to (1, 4).
    scene.objects.push(polygon(
        "corner",
        [0.0; 3],
        &[
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [1.0, 1.0],
            [1.0, 4.0],
            [0.0, 4.0],
        ],
    ));
    scene.objects.push(planar(
        box_object("ball", [1.6, 3.5, 0.0], [0.3; 3], None),
        Some(0.3),
    ));
    let runtime = run(&scene, 120);
    let [x, y, _] = runtime.object_translation("ball").unwrap();
    assert!(
        (1.25..=1.35).contains(&y),
        "on the floor, not the hull: {y}"
    );
    assert!((1.25..=4.0).contains(&x), "inside the corner: {x}");
}

#[test]
fn a_crossing_outline_is_refused_by_name() {
    let mut scene = base_scene();
    scene.objects.push(polygon(
        "bow",
        [0.0; 3],
        &[[0.0, 0.0], [3.0, 2.0], [3.0, 0.0], [0.0, 1.0]],
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let error = engine.reset_component(&scene, 0).map(|_| ()).unwrap_err();
    assert!(
        error
            .message
            .contains("polygon collider edges 1 and 3 cross"),
        "{}",
        error.message
    );
}

#[test]
fn a_raycast_and_an_overlap_find_the_outline_and_not_its_hull() {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    scene.objects.push(polygon(
        "corner",
        [0.0; 3],
        &[
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 1.0],
            [1.0, 1.0],
            [1.0, 4.0],
            [0.0, 4.0],
        ],
    ));
    scene.script_files.insert(
        "probe".into(),
        ScriptFile {
            asset_id: "probe".into(),
            path: "Scripts/probe.lua".into(),
            text: r#"return {
    on_update = function(_, _, _, host)
        if host.frame() ~= 1 then return end
        local down = host.raycast({2, 6, 0}, {0, -1, 0}, 10)
        host.log(string.format("ray %s %.3f", down.object_id, down.point[2]))
        local wall = host.raycast({3, 3, 0}, {-1, 0, 0}, 10)
        host.log(string.format("wall %.3f %.3f", wall.point[1], wall.normal[1]))
        local sphere = {type = "sphere", radius = 0.2}
        host.log("in " .. #host.overlap_all(sphere, {0.5, 2, 0}))
        host.log("corner " .. #host.overlap_all(sphere, {2, 2, 0}))
    end,
}"#
            .into(),
        },
    );
    let mut probe = box_object("probe", [10.0, 10.0, 0.0], [0.1; 3], None);
    probe.components.push(ComponentInstance {
        id: "probe-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("probe".into()),
                source_id: "probe".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene.objects.push(probe);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut logs = Vec::new();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        logs.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message),
        );
    }
    assert_eq!(
        logs,
        ["ray corner 1.000", "wall 1.000 1.000", "in 1", "corner 0"]
    );
}
