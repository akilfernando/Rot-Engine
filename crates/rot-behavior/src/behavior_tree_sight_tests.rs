//! Can See's cone, eye and target heights and blocking layers.
use rot_scene::behavior_tree::BehaviorTree;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::navigation::NavAgent;
use rot_scene::physics_settings::PhysicsSettings;
use serde_json::json;

use crate::navigation_tests::level;
use crate::physics::tests::box_object;
use crate::{Engine, Limits, SceneSession};

const GLASS: u8 = 3;
const GUARD: [f32; 3] = [0.0, 0.5, -5.0];

fn guard(can_see: serde_json::Value) -> ObjectNode {
    let mut node = json!({"type": "can_see", "tag": "visitor", "distance": 6.0, "store": "target"});
    for (key, value) in can_see.as_object().unwrap() {
        node[key] = value.clone();
    }
    let tree: BehaviorTree = serde_json::from_value(json!({
        "blackboard": [{"name": "target", "type": "object"}],
        "root": {"type": "sequence", "children": [node, {"type": "wait", "seconds": 60.0}]}
    }))
    .unwrap();
    tree.validate().unwrap();
    let mut object = box_object("guard", GUARD, [0.3, 0.5, 0.3], None);
    for (id, kind) in [
        ("guard-nav", Component::NavAgent(NavAgent::default())),
        ("guard-tree", Component::BehaviorTree(tree)),
    ] {
        object.components.push(ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        });
    }
    object
}

fn visitor(position: [f32; 3]) -> ObjectNode {
    let mut object = box_object("visitor", position, [0.1; 3], None);
    object
        .components
        .retain(|part| !matches!(part.kind, Component::Collider { .. }));
    object.tags.push("visitor".into());
    object
}

/// Whether the guard, turned by `turn` degrees about Y, sees a visitor
/// `offset` from it in the first tick.
fn sees_in(
    mut scene: ComponentScene,
    can_see: serde_json::Value,
    turn: f32,
    offset: [f32; 3],
) -> bool {
    let mut guard = guard(can_see);
    guard.transform.rotation[1] = turn.to_radians();
    let at = std::array::from_fn(|axis| GUARD[axis] + offset[axis]);
    scene.objects.extend([guard, visitor(at)]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut settings = PhysicsSettings::default();
    settings
        .set_layer_name(GLASS, Some("Glass".into()))
        .unwrap();
    let session = SceneSession::new(vec![], scene.id.clone()).with_physics_settings(settings);
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    let state = runtime.behavior_tree_states().remove("guard-tree").unwrap();
    let seen = state.blackboard[0].2.is_some();
    assert_eq!(seen, state.running.is_some());
    seen
}

fn sees(can_see: serde_json::Value, turn: f32, offset: [f32; 3]) -> bool {
    sees_in(level(), can_see, turn, offset)
}

#[test]
fn can_see_cone_takes_a_target_ahead_and_leaves_out_beside_and_behind() {
    let ahead = [0.0, 0.0, 3.0];
    let beside = [3.0, 0.0, 0.0];
    let behind = [0.0, 0.0, -3.0];
    let diagonal = [2.0, 0.0, 2.0];
    // An object at rest faces +Z, as a Nav Agent walking that way does.
    for (angle, expected) in [
        (360.0, [true, true, true, true]),
        (200.0, [true, true, false, true]),
        (120.0, [true, false, false, true]),
        (60.0, [true, false, false, false]),
    ] {
        let node = json!({ "angle": angle });
        let seen = [ahead, beside, behind, diagonal].map(|at| sees(node.clone(), 0.0, at));
        assert_eq!(seen, expected, "{angle} degrees");
    }
    // Turned a quarter to the left it faces +X.
    let node = json!({"angle": 90.0});
    assert!(sees(node.clone(), 90.0, beside));
    assert!(!sees(node.clone(), 90.0, ahead));
    assert!(sees(node, 180.0, behind));
}

#[test]
fn can_see_cone_edges() {
    // Exactly on the edge is inside, a little past it is not.
    assert!(sees(json!({"angle": 90.0}), 0.0, [2.0, 0.0, 2.0]));
    assert!(!sees(json!({"angle": 90.0}), 0.0, [2.01, 0.0, 2.0]));
    assert!(sees(json!({"angle": 180.0}), 0.0, [2.0, 0.0, 0.0]));
    assert!(!sees(json!({"angle": 180.0}), 0.0, [2.0, 0.0, -0.01]));
    // Height does not count: the cone is measured on the ground plane.
    assert!(sees(json!({"angle": 20.0}), 0.0, [0.0, 4.0, 1.0]));
    // Straight above has no direction on the ground, so it is not left out.
    assert!(sees(json!({"angle": 20.0}), 0.0, [0.0, 3.0, 0.0]));
    // The distance still counts.
    assert!(!sees(json!({"angle": 20.0}), 0.0, [0.0, 0.0, 6.1]));
}

/// The level with a wall `height` high two units ahead of the guard.
fn low_wall(height: f32, layer: u8) -> ComponentScene {
    let mut scene = level();
    let mut wall = box_object(
        "low-wall",
        [0.0, height * 0.5, -3.0],
        [2.0, height * 0.5, 0.1],
        None,
    );
    wall.layer = layer;
    scene.objects.push(wall);
    scene
}

#[test]
fn can_see_from_eye_height_over_a_low_wall_to_a_target_height() {
    // The guard's and the visitor's positions are 0.5 above the ground.
    let behind = [0.0, 0.0, 4.0];
    let wall = || low_wall(1.0, 0);
    assert!(!sees_in(wall(), json!({}), 0.0, behind));
    // The eye at 1.7 looks down to 0.5: the ray is at 1.1 over the wall.
    let eye = json!({"eye_height": 1.2});
    assert!(sees_in(wall(), eye.clone(), 0.0, behind));
    // A wall of 1.4 hides the visitor's middle but not its head.
    assert!(!sees_in(low_wall(1.4, 0), eye, 0.0, behind));
    let head = json!({"eye_height": 1.2, "target_height": 1.1});
    assert!(sees_in(low_wall(1.4, 0), head.clone(), 0.0, behind));
    // Crouching, the visitor's position is lower and the same settings
    // no longer clear the wall.
    let crouching = [0.0, -0.4, 4.0];
    let node = json!({"eye_height": 0.7, "target_height": 0.6});
    assert!(sees_in(wall(), node.clone(), 0.0, behind));
    assert!(!sees_in(wall(), node, 0.0, crouching));
}

#[test]
fn can_see_is_blocked_only_by_its_blocking_layers() {
    let behind = [0.0, 0.0, 4.0];
    let glass = || low_wall(2.0, GLASS);
    assert!(!sees_in(glass(), json!({}), 0.0, behind));
    let through = json!({"blocking_layers": !(1_u32 << GLASS)});
    assert!(sees_in(glass(), through.clone(), 0.0, behind));
    // The same setting still stops at a wall on another layer.
    assert!(!sees_in(low_wall(2.0, 0), through, 0.0, behind));
    let only_glass = json!({"blocking_layers": 1_u32 << GLASS});
    assert!(!sees_in(glass(), only_glass.clone(), 0.0, behind));
    assert!(sees_in(low_wall(2.0, 0), only_glass, 0.0, behind));
}
