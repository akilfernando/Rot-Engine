use glam::{DQuat, DVec3, EulerRot};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::{JointKind, RigidBodyType};

use super::super::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

pub(crate) fn joint(
    id: &str,
    kind: JointKind,
    connected: Option<&str>,
    anchor: [f32; 3],
    connected_anchor: [f32; 3],
    limits: Option<[f32; 2]>,
) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Joint {
            kind,
            connected_body: connected.map(Into::into),
            anchor,
            connected_anchor,
            axis: [1.0, 0.0, 0.0],
            limits,
            rest_length: 1.0,
            stiffness: 100.0,
            damping: 5.0,
            collide_connected: false,
            motor: None,
            break_force: None,
            break_torque: None,
        },
    }
}

/// Where physics has a body, by Rigid Body component ID.
pub(crate) fn body_pose(runtime: &Runtime, component_id: &str) -> (DVec3, DQuat) {
    let physics = runtime
        .component_world
        .as_ref()
        .and_then(|world| world.physics.as_ref())
        .expect("a physics world")
        .borrow();
    let slot = &physics.body_slots[physics.component_to_body[component_id]];
    let body = &physics.world.bodies[slot.handle];
    let (t, r) = (body.translation(), body.rotation());
    (
        DVec3::new(t.x, t.y, t.z),
        DQuat::from_xyzw(r.x, r.y, r.z, r.w).normalize(),
    )
}

/// The world pose an object is drawn at.
pub(crate) fn drawn_pose(runtime: &Runtime, object_id: &str) -> (DVec3, DQuat) {
    let world = runtime.component_world.as_ref().expect("component world");
    let index = world.object_indices[object_id];
    (
        world.world_matrices[index].w_axis.truncate(),
        world.world_rotations[index].normalize(),
    )
}

/// A box hanging from a world anchor 2 units to its left by a Ball joint.
fn ball_scene(limits: Option<[f32; 2]>, yaw: f32) -> ComponentScene {
    let mut scene = base_scene();
    scene.gravity = Some([0.0, -20.0, 0.0]);
    let mut arm = box_object(
        "arm",
        [0.0, 5.0, 0.0],
        [0.4, 0.2, 0.2],
        Some(rb_component("arm-rb", RigidBodyType::Dynamic)),
    );
    arm.transform.rotation = [0.0, yaw, 0.0];
    let turn = DQuat::from_euler(EulerRot::ZYX, 0.0, f64::from(yaw), 0.0);
    let pivot = DVec3::new(0.0, 5.0, 0.0) + turn * DVec3::new(-2.0, 0.0, 0.0);
    arm.components.push(joint(
        "arm-ball",
        JointKind::Ball,
        None,
        [-2.0, 0.0, 0.0],
        pivot.as_vec3().to_array(),
        limits,
    ));
    scene.objects.push(arm);
    scene
}

fn turned_from_authored(limits: Option<[f32; 2]>, yaw: f32) -> f64 {
    let scene = ball_scene(limits, yaw);
    let authored = DQuat::from_euler(EulerRot::ZYX, 0.0, f64::from(yaw), 0.0);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut most = 0.0_f64;
    for _ in 0..180 {
        engine.step(&mut runtime).unwrap();
        let (_, rotation) = body_pose(&runtime, "arm-rb");
        most = most.max(authored.angle_between(rotation));
    }
    most
}

#[test]
fn ball_limits_hold_each_axis_from_the_authored_pose() {
    // Unlimited, the arm swings down a quarter turn and past.
    let free = turned_from_authored(None, 0.0);
    assert!(free > 1.2, "an unlimited Ball swings freely: {free}");
    // Limited, it stops near 0.3 rad on the swing axis.
    let held = turned_from_authored(Some([-0.3, 0.3]), 0.0);
    assert!(held < 0.4, "a limited Ball holds its range: {held}");
    // An arm authored at a turn keeps that turn as its rest: it does not
    // snap toward the world axes, and still stops near its limit.
    let turned = turned_from_authored(Some([-0.3, 0.3]), 1.1);
    assert!(
        turned < 0.4,
        "limits are measured from the authored pose: {turned}"
    );
}

fn chained(id: &str, parent: Option<&str>, x: f32) -> ObjectNode {
    let mut object = box_object(
        id,
        [x, if parent.is_some() { 0.0 } else { 5.0 }, 0.0],
        [0.3, 0.2, 0.2],
        Some(rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic)),
    );
    object.parent = parent.map(Into::into);
    object.components.push(match parent {
        None => joint(
            &format!("{id}-ball"),
            JointKind::Ball,
            None,
            [-0.5, 0.0, 0.0],
            [x - 0.5, 5.0, 0.0],
            None,
        ),
        Some(parent) => joint(
            &format!("{id}-ball"),
            JointKind::Ball,
            Some(parent),
            [-0.5, 0.0, 0.0],
            [0.5, 0.0, 0.0],
            None,
        ),
    });
    object
}

#[test]
fn dynamic_chain_draws_each_body_where_physics_put_it_this_step() {
    // Three Dynamic bodies, each the child of the one before, swinging from
    // a world anchor. Each is drawn where physics put it in the same step,
    // not one step behind its parent.
    let mut scene = base_scene();
    scene.gravity = Some([0.0, -20.0, 0.0]);
    scene.objects.push(chained("a", None, 0.0));
    scene.objects.push(chained("b", Some("a"), 1.0));
    scene.objects.push(chained("c", Some("b"), 1.0));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut travelled = 0.0;
    let start = drawn_pose(&runtime, "c").0;
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        for id in ["a", "b", "c"] {
            let (drawn_at, drawn_turn) = drawn_pose(&runtime, id);
            let (body_at, body_turn) = body_pose(&runtime, &format!("{id}-rb"));
            assert!(
                drawn_at.distance(body_at) < 1e-4,
                "{id} drawn at {drawn_at}, body at {body_at}"
            );
            assert!(
                drawn_turn.angle_between(body_turn) < 1e-4,
                "{id} drawn turned {drawn_turn}, body {body_turn}"
            );
        }
        travelled = drawn_pose(&runtime, "c").0.distance(start);
    }
    assert!(travelled > 0.5, "the chain swings: {travelled}");
}
