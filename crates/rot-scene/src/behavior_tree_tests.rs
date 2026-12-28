use super::*;
use crate::component_scene::{ComponentScene, ObjectNode};
use crate::{Scene, Session, Transform};
use serde_json::json;

fn scene() -> ComponentScene {
    ComponentScene::from_legacy(&Session::new(Scene::empty("yard")).unwrap()).unwrap()
}

fn node(id: &str) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: Vec::new(),
    }
}

fn tree_from(value: serde_json::Value) -> BehaviorTree {
    serde_json::from_value(value).unwrap()
}

fn refusal(value: serde_json::Value) -> String {
    tree_from(value).validate().unwrap_err().to_string()
}

fn guard_tree() -> serde_json::Value {
    json!({
        "blackboard": [
            {"name": "target", "type": "object"},
            {"name": "home", "type": "vector", "value": [1.0, 0.0, 2.0]},
            {"name": "alert", "type": "boolean", "value": false}
        ],
        "root": {"type": "selector", "children": [
            {"type": "sequence", "children": [
                {"type": "can_see", "tag": "visitor", "distance": 8.0, "store": "target"},
                {"type": "set_blackboard", "key": "alert", "value": true},
                {"type": "move_to", "key": "target"}
            ]},
            {"type": "sequence", "children": [
                {"type": "set_blackboard", "key": "target"},
                {"type": "move_to_tag", "tag": "north-post"},
                {"type": "wait", "seconds": 1.0},
                {"type": "move_to_tag", "tag": "south-post"}
            ]}
        ]}
    })
}

#[test]
fn behavior_tree_default_is_empty_on_the_wire_and_valid() {
    let tree = BehaviorTree::default();
    assert_eq!(serde_json::to_value(&tree).unwrap(), json!({}));
    assert_eq!(serde_json::from_str::<BehaviorTree>("{}").unwrap(), tree);
    tree.validate().unwrap();
    tree_from(guard_tree()).validate().unwrap();
}

#[test]
fn behavior_tree_refusals_name_the_node_by_its_path() {
    let cases = [
        (
            json!({"root": {"type": "sequence", "children": [
                {"type": "selector", "children": []}
            ]}}),
            "root.children[0]: Add at least one child to the Selector.",
        ),
        (
            json!({"root": {"type": "selector", "children": [
                {"type": "wait", "seconds": 1.0},
                {"type": "move_to", "key": "missing"}
            ]}}),
            "root.children[1]: Blackboard key missing is not declared.",
        ),
        (
            json!({"blackboard": [{"name": "alert", "type": "boolean"}],
                   "root": {"type": "sequence", "children": [
                {"type": "can_see", "tag": "visitor", "distance": 4.0, "store": "alert"}
            ]}}),
            "root.children[0]: Key alert is boolean; use an object key.",
        ),
        (
            json!({"blackboard": [{"name": "alert", "type": "boolean"}],
                   "root": {"type": "sequence", "children": [
                {"type": "wait", "seconds": 0.0},
                {"type": "set_blackboard", "key": "alert", "value": 2.0}
            ]}}),
            "root.children[1]: Key alert: Use a boolean value.",
        ),
        (
            json!({"blackboard": [{"name": "count", "type": "number", "value": "x"}]}),
            "blackboard[0]: Use a number value.",
        ),
        (
            json!({"root": {"type": "wait", "seconds": -1.0}}),
            "root: Distances and times must be finite and nonnegative.",
        ),
    ];
    for (value, expected) in cases {
        let error = refusal(value);
        assert!(error.contains(expected), "{error}");
    }

    // 257 nodes: the refusal names the first node past the limit.
    let waits: Vec<_> = (0..256)
        .map(|_| json!({"type": "wait", "seconds": 1.0}))
        .collect();
    let error = refusal(json!({"root": {"type": "selector", "children": waits}}));
    assert!(
        error.contains("root.children[255]: Use at most 256 nodes."),
        "{error}"
    );

    // Depth 33: the refusal names the first node past the limit.
    let mut node = json!({"type": "wait", "seconds": 1.0});
    for _ in 0..32 {
        node = json!({"type": "sequence", "children": [node]});
    }
    let error = refusal(json!({ "root": node }));
    let path = format!("root{}", ".children[0]".repeat(32));
    assert!(
        error.contains(&format!("{path}: Nest at most 32 levels.")),
        "{error}"
    );
}

#[test]
fn behavior_tree_paths_find_nodes() {
    let tree = tree_from(guard_tree());
    assert!(matches!(
        tree.root.at_path("root.children[1].children[2]"),
        Some(BtNode::Wait { .. })
    ));
    assert!(tree.root.at_path("root.children[2]").is_none());
    assert!(tree.root.at_path("rot").is_none());
}

fn component(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

#[test]
fn behavior_tree_owner_needs_a_nav_agent_and_no_ai_controller() {
    let bt = component("tree", Component::BehaviorTree(BehaviorTree::default()));
    let nav = component("nav", Component::NavAgent(Default::default()));
    let ai = component("ai", Component::AiController(Default::default()));
    let error = validate_owner("guard", std::slice::from_ref(&bt)).unwrap_err();
    assert!(error.to_string().contains("needs a Nav Agent"), "{error}");
    validate_owner("guard", &[bt.clone(), nav.clone()]).unwrap();
    let error = validate_owner("guard", &[bt.clone(), nav.clone(), ai.clone()]).unwrap_err();
    assert!(error.to_string().contains("Keep one"), "{error}");
    // The same rule holds from the AI Controller's side of a scene.
    let mut scene = scene();
    let mut object = node("guard");
    object.components = vec![ai, nav.clone(), bt.clone()];
    scene.objects.push(object);
    assert!(scene.validate().is_err());
    let error = validate_owner("guard", &[bt.clone(), nav, bt]).unwrap_err();
    assert!(error.to_string().contains("one Behavior Tree"), "{error}");
}

#[test]
fn behavior_tree_scene_round_trips() {
    let mut scene = scene();
    let mut post = node("north");
    post.tags.push("north-post".into());
    let mut guard = node("guard");
    guard.components = vec![
        component("guard-nav", Component::NavAgent(Default::default())),
        component(
            "guard-tree",
            Component::BehaviorTree(tree_from(guard_tree())),
        ),
    ];
    scene.objects.extend([post, guard]);
    scene.validate().unwrap();
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let read = ComponentScene::read_json(bytes.as_slice()).unwrap();
    assert_eq!(read, scene);
    let text = String::from_utf8(bytes).unwrap();
    assert!(
        text.contains("\"type\":\"behavior_tree\"") || text.contains("\"type\": \"behavior_tree\"")
    );
}

#[test]
fn behavior_tree_script_nodes_round_trip_and_refuse_bad_function_names() {
    let tree = tree_from(json!({
        "root": {"type": "sequence", "children": [
            {"type": "script_check", "function": "has_ammo"},
            {"type": "script_task", "function": "look_around"}
        ]}
    }));
    tree.validate().unwrap();
    assert!(tree
        .root
        .at_path("root.children[0]")
        .unwrap()
        .is_condition());
    assert!(!tree
        .root
        .at_path("root.children[1]")
        .unwrap()
        .is_condition());
    assert_eq!(
        serde_json::to_value(&tree.root).unwrap()["children"][1],
        json!({"type": "script_task", "function": "look_around"})
    );
    // An unknown field is refused as on every other node.
    let unknown = json!({"root": {"type": "script_task", "function": "a", "args": 1}});
    assert!(serde_json::from_value::<BehaviorTree>(unknown).is_err());
    let missing = json!({"root": {"type": "script_check"}});
    assert!(serde_json::from_value::<BehaviorTree>(missing).is_err());
    let long = "a".repeat(129);
    for bad in ["", "1st", "look around", "look-around", long.as_str()] {
        let message = refusal(json!({
            "root": {"type": "selector", "children": [
                {"type": "wait", "seconds": 1.0},
                {"type": "script_task", "function": bad}
            ]}
        }));
        assert!(
            message.contains("root.children[1]") && message.contains("Function names"),
            "{bad:?}: {message}"
        );
    }
    assert!(valid_function_name(&"a".repeat(128)));
    assert!(valid_function_name("_look_2"));
}

#[test]
fn behavior_tree_without_script_nodes_writes_the_same_bytes() {
    // The guard tree has no script nodes; it writes what it read.
    let tree = tree_from(guard_tree());
    assert!(!serde_json::to_string(&tree).unwrap().contains("script"));
    assert_eq!(serde_json::to_value(&tree).unwrap(), guard_tree());
}

#[test]
fn can_see_without_the_new_settings_saves_the_same_bytes() {
    let old = r#"{"type":"can_see","tag":"visitor","distance":8.0,"store":"target"}"#;
    let node: BtNode = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_string(&node).unwrap(), old);
    // The defaults written out are the same node, and are not saved.
    let spelled: BtNode = serde_json::from_value(json!({
        "type": "can_see", "tag": "visitor", "distance": 8.0, "store": "target",
        "angle": 360.0, "eye_height": 0.0, "target_height": 0.0,
        "blocking_layers": u32::MAX
    }))
    .unwrap();
    assert_eq!(spelled, node);
    // The sample scene that uses Can See saves the bytes it was read from.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/guard-patrol/guard-patrol-tree.scene.json");
    let bytes = std::fs::read(&path).unwrap();
    let session = crate::component_scene::ComponentSession::open(&path).unwrap();
    assert_eq!(session.saved_bytes().unwrap(), bytes);
}

#[test]
fn can_see_settings_round_trip_and_are_checked() {
    let node = json!({"type": "can_see", "tag": "visitor", "distance": 8.0, "angle": 110.0,
        "eye_height": 1.5, "target_height": -0.25, "blocking_layers": 5});
    let read: BtNode = serde_json::from_value(node.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), node);
    for (field, value, expected) in [
        ("angle", 0.0, "root: Angle must be above 0"),
        ("angle", 361.0, "root: Angle must be above 0"),
        ("eye_height", 1001.0, "root: Eye and target heights"),
        ("target_height", -1001.0, "root: Eye and target heights"),
    ] {
        let mut bad = node.clone();
        bad[field] = json!(value);
        let error = refusal(json!({ "root": bad }));
        assert!(error.contains(expected), "{error}");
    }
    let mut bad = node;
    bad["blocking_layers"] = json!(-1);
    assert!(serde_json::from_value::<BtNode>(bad).is_err());
}

#[test]
fn heard_noise_round_trips_and_is_checked() {
    let tree = |node: serde_json::Value| -> BehaviorTree {
        serde_json::from_value(serde_json::json!({
            "blackboard": [{"name": "at", "type": "vector"}, {"name": "who", "type": "object"}],
            "root": node
        }))
        .unwrap()
    };
    let plain = tree(serde_json::json!({"type": "heard_noise"}));
    assert_eq!(
        serde_json::to_value(&plain.root).unwrap(),
        serde_json::json!({"type": "heard_noise", "memory": 5.0})
    );
    let full = serde_json::json!({"type": "heard_noise", "tag": "glass", "memory": 0.0,
        "store": "at"});
    let parsed = tree(full.clone());
    parsed.validate().unwrap();
    assert_eq!(serde_json::to_value(&parsed.root).unwrap(), full);
    assert!(parsed.root.is_condition());
    for (field, value, reason) in [
        (
            "tag",
            serde_json::json!(" glass"),
            "Tags use 1 to 128 bytes",
        ),
        ("memory", serde_json::json!(-1.0), "nonnegative"),
        ("store", serde_json::json!("who"), "use a vector key"),
        ("store", serde_json::json!("gone"), "not declared"),
    ] {
        let mut node = full.clone();
        node[field] = value;
        let error = tree(node).validate().unwrap_err().to_string();
        assert!(
            error.contains("root: ") && error.contains(reason),
            "{error}"
        );
    }
}

#[test]
fn find_spot_round_trips_and_is_checked() {
    let tree = |node: serde_json::Value| -> BehaviorTree {
        serde_json::from_value(serde_json::json!({
            "blackboard": [{"name": "at", "type": "vector"}, {"name": "who", "type": "object"}],
            "root": node
        }))
        .unwrap()
    };
    let short = tree(serde_json::json!({"type": "find_spot", "store": "at",
        "rules": [{"type": "agent_distance"}, {"type": "hidden_from", "tag": "guard"}]}));
    short.validate().unwrap();
    assert!(!short.root.is_condition());
    assert_eq!(
        serde_json::to_value(&short.root).unwrap(),
        serde_json::json!({"type": "find_spot", "store": "at", "radius": 10.0, "count": 64,
            "interval": 1.0, "rules": [{"type": "agent_distance", "prefer": "near"},
                {"type": "hidden_from", "tag": "guard"}]})
    );
    let full = serde_json::json!({"type": "find_spot", "store": "at", "radius": 6.5,
    "count": 256, "interval": 0.1, "rules": [
        {"type": "agent_distance", "prefer": "far", "weight": 0.5},
        {"type": "tag_distance", "tag": "guard", "prefer": "near", "weight": 2.0},
        {"type": "hidden_from", "tag": "guard", "weight": 3.0, "required": false},
        {"type": "visible_to", "tag": "door", "required": false}
    ]});
    let parsed = tree(full.clone());
    parsed.validate().unwrap();
    assert_eq!(serde_json::to_value(&parsed.root).unwrap(), full);
    let rule = |rule: serde_json::Value| serde_json::json!([rule]);
    for (field, value, reason) in [
        ("store", serde_json::json!("who"), "use a vector key"),
        ("radius", serde_json::json!(0.0), "Radius must be above 0"),
        ("radius", serde_json::json!(100.5), "Radius must be above 0"),
        (
            "count",
            serde_json::json!(4),
            "Points must be from 5 to 256",
        ),
        (
            "count",
            serde_json::json!(257),
            "Points must be from 5 to 256",
        ),
        ("interval", serde_json::json!(0.05), "at least 0.1 seconds"),
        ("rules", serde_json::json!([]), "Use 1 to 8 rules"),
        (
            "rules",
            serde_json::json!(vec![serde_json::json!({"type": "agent_distance"}); 9]),
            "Use 1 to 8 rules",
        ),
        (
            "rules",
            rule(serde_json::json!({"type": "agent_distance", "weight": -1.0})),
            "Weights must be from 0 to 1000",
        ),
        (
            "rules",
            rule(serde_json::json!({"type": "visible_to", "tag": ""})),
            "Tags use 1 to 128 bytes",
        ),
    ] {
        let mut node = full.clone();
        node[field] = value;
        let error = tree(node).validate().unwrap_err().to_string();
        assert!(
            error.contains("root: ") && error.contains(reason),
            "{error}"
        );
    }
}
