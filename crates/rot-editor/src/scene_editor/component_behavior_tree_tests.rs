//! The Behavior Tree card, Play Values and MCP through the real editor paths.
use super::*;
use rot_scene::behavior_tree::{BehaviorTree, BtNode};
use rot_scene::component_scene::{ComponentInstance, ComponentScene, ComponentSession};
use serde_json::json;

struct Card {
    _dir: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
}

fn scratch(prefix: &str) -> tempfile::TempDir {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap()
}

/// A scene whose first object is a guard with a Nav Agent and `tree`.
fn guard_scene(tree: Option<BehaviorTree>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    let guard = &mut scene.objects[0];
    guard.components.clear();
    if let Some(tree) = tree {
        guard.components.extend([
            ComponentInstance {
                id: "guard-nav".into(),
                enabled: true,
                kind: Component::NavAgent(Default::default()),
            },
            ComponentInstance {
                id: "guard-tree".into(),
                enabled: true,
                kind: Component::BehaviorTree(tree),
            },
        ]);
    }
    scene
}

impl Card {
    fn new(scene: ComponentScene) -> Self {
        let dir = scratch("behavior-tree-card-");
        let path = dir.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        let mut card = Self {
            _dir: dir,
            editor,
            ctx,
            time: 0.0,
        };
        let guard = card.editor.session.scene().objects[0].id.clone();
        card.editor.select(Some(guard));
        card.editor.show_pane(Pane::Inspector, false);
        card.frame(vec![]);
        card.frame(vec![]);
        card
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 2400.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                self.editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    /// Click the `nth` (from 0) text shape reading exactly `label`.
    fn click(&mut self, label: Text, nth: usize) {
        let shapes = self.frame(vec![]);
        let position = shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label.plain() => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
            .nth(nth)
            .unwrap_or_else(|| panic!("no {:?} number {nth}", label.plain()));
        self.frame(vec![egui::Event::PointerMoved(position)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    fn tree(&self) -> BehaviorTree {
        self.editor.session.scene().objects[0]
            .components
            .iter()
            .find_map(|part| match &part.kind {
                Component::BehaviorTree(tree) => Some(tree.clone()),
                _ => None,
            })
            .unwrap()
    }
}

fn wait(seconds: f64) -> BtNode {
    BtNode::Wait { seconds }
}

#[test]
fn behavior_tree_add_component_adds_a_nav_agent_in_one_step() {
    let mut card = Card::new(guard_scene(None));
    card.editor
        .add_component(component_inspector::AddComponent::BehaviorTree);
    assert_eq!(card.editor.session.history_position(), (1, 1));
    assert_eq!(
        card.editor.session.history_label(true),
        Some(Text::BehaviorTree.plain())
    );
    assert_eq!(card.tree(), BehaviorTree::default());
    assert!(card.editor.session.scene().objects[0]
        .components
        .iter()
        .any(|part| matches!(part.kind, Component::NavAgent(_))));
}

#[test]
fn behavior_tree_each_node_edit_is_one_undo_step() {
    let start = BehaviorTree {
        blackboard: Vec::new(),
        root: BtNode::Sequence {
            children: vec![wait(1.0), wait(2.0)],
        },
    };
    let mut card = Card::new(guard_scene(Some(start.clone())));
    let mut steps = vec![start.clone()];
    let mut expect = |card: &mut Card, root: BtNode, label: Text| {
        let tree = card.tree();
        assert_eq!(tree.root, root);
        let position = card.editor.session.history_position();
        assert_eq!(position.0, steps.len(), "{position:?}");
        assert_eq!(card.editor.session.history_label(true), Some(label.plain()));
        steps.push(tree);
    };

    card.click(Text::BtAddNode, 0);
    expect(
        &mut card,
        BtNode::Sequence {
            children: vec![wait(1.0), wait(2.0), wait(1.0)],
        },
        Text::BtAddNode,
    );
    // The second child moves above the first.
    card.click(Text::ComponentMoveUp, 1);
    expect(
        &mut card,
        BtNode::Sequence {
            children: vec![wait(2.0), wait(1.0), wait(1.0)],
        },
        Text::BtNode,
    );
    card.click(Text::BtRemoveNode, 2);
    expect(
        &mut card,
        BtNode::Sequence {
            children: vec![wait(2.0), wait(1.0)],
        },
        Text::BtNode,
    );
    card.click(Text::BtAddKey, 0);
    assert_eq!(card.tree().blackboard.len(), 1);
    assert_eq!(card.editor.session.history_position().0, 4);

    assert!(card.editor.save());
    let reopened = ComponentSession::open(&card.editor.path).unwrap();
    assert_eq!(reopened.scene(), card.editor.session.scene());
    // Each Undo takes back exactly one edit.
    for expected in steps.iter().rev() {
        card.editor.command(Action::Undo);
        assert_eq!(&card.tree(), expected);
    }
}

#[test]
fn behavior_tree_mcp_adds_and_replaces_a_tree_and_refuses_a_bad_one_by_path() {
    let mut card = Card::new(guard_scene(None));
    let object = card.editor.session.scene().objects[0].id.clone();
    let object = object.as_str();
    let tree = json!({
        "id":"guard-tree", "enabled":true, "type":"behavior_tree",
        "blackboard":[{"name":"target","type":"object"}],
        "root":{"type":"selector","children":[
            {"type":"sequence","children":[
                {"type":"can_see","tag":"visitor","distance":8.0,"store":"target"},
                {"type":"move_to","key":"target"}
            ]},
            {"type":"move_to_tag","tag":"post"}
        ]}
    });
    let edit = |revision: &str, edits: serde_json::Value| json!({"expected_session_token":"scene","expected_revision":revision,"edits":edits});
    let add = json!({"operation":"add","object_id":object,"component":tree});
    let reply = card
        .editor
        .ai_command("scene", "scene_components_edit", &edit("0", json!([add])));
    assert_eq!(reply["ok"], false, "a tree needs a Nav Agent: {reply}");
    let agent = json!({"operation":"add","object_id":object,
        "component":{"id":"guard-nav","enabled":true,"type":"nav_agent"}});
    let reply = card.editor.ai_command(
        "scene",
        "scene_components_edit",
        &edit("0", json!([add, agent])),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let target = json!({"object_id":object,"component_id":"guard-tree"});
    let inspected = card
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(inspected["result"]["component"], tree);

    let mut bad = tree.clone();
    bad["root"]["children"][0]["children"][1] = json!({"type":"move_to","key":"missing"});
    let replace = json!([{"operation":"replace","object_id":object,"component":bad}]);
    let reply = card
        .editor
        .ai_command("scene", "scene_components_edit", &edit("1", replace));
    assert_eq!(reply["ok"], false, "{reply}");
    let message = reply.to_string();
    assert!(
        message.contains("root.children[0].children[1]") && message.contains("missing"),
        "{message}"
    );
    assert_eq!(card.editor.session.revision(), 1);

    let mut changed = tree.clone();
    changed["root"]["children"][1] = json!({"type":"wait","seconds":2.0});
    let replace = json!([{"operation":"replace","object_id":object,"component":changed}]);
    let reply = card
        .editor
        .ai_command("scene", "scene_components_edit", &edit("1", replace));
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = card
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(inspected["result"]["component"], changed);
    card.editor.command(Action::Undo);
    let undone = card
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(undone["result"]["component"], tree);
    assert!(card.editor.save());
    let reopened = ComponentSession::open(&card.editor.path).unwrap();
    assert_eq!(reopened.scene(), card.editor.session.scene());
}

#[test]
fn behavior_tree_play_values_and_mcp_show_the_running_node() {
    let tree: BehaviorTree = serde_json::from_value(json!({
        "blackboard":[{"name":"alert","type":"boolean","value":false}],
        "root":{"type":"sequence","children":[
            {"type":"set_blackboard","key":"alert","value":true},
            {"type":"wait","seconds":600.0}
        ]}
    }))
    .unwrap();
    let mut card = Card::new(guard_scene(Some(tree)));
    card.editor.command(Action::Play);
    card.frame(vec![]);
    card.editor.show_pane(Pane::Game, false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        card.frame(vec![]);
        let running = card
            .editor
            .live_inspector_frame()
            .and_then(|frame| frame.behavior_tree_state("guard-tree"))
            .and_then(|state| state.running.clone());
        if running.is_some() {
            assert_eq!(running.as_deref(), Some("root.children[1]"));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            card.editor.runtime.status
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(card.editor.runtime.in_play_mode());
    let object = card.editor.session.scene().objects[0].id.clone();
    let target = json!({"object_id":object,"component_id":"guard-tree"});
    let inspected = card
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    let play = &inspected["result"]["play"];
    assert_eq!(play["running"], "root.children[1]", "{inspected}");
    assert_eq!(
        play["blackboard"],
        json!([{"name":"alert","type":"boolean","value":true}])
    );
    // Play Values in the Inspector name the running node and the key.
    card.editor.show_pane(Pane::Inspector, false);
    let shown = format!("{} (root.children[1])", Text::AiWait.plain());
    let texts = |shapes: &[egui::epaint::ClippedShape]| -> Vec<String> {
        shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    };
    let mut seen = Vec::new();
    for _ in 0..20 {
        seen = texts(&card.frame(vec![]));
        if seen.contains(&shown) {
            break;
        }
    }
    assert!(seen.contains(&shown), "{seen:?}");
    assert!(seen.contains(&Text::BtRunningNode.plain().to_owned()));
    assert!(seen.contains(&"alert".to_owned()) && seen.contains(&"true".to_owned()));
    card.editor.command(Action::Play);
    card.frame(vec![]);
}

#[test]
fn behavior_tree_mcp_adds_and_reads_script_tasks_and_checks() {
    let mut card = Card::new(guard_scene(None));
    let object = card.editor.session.scene().objects[0].id.clone();
    let tree = json!({
        "id":"guard-tree", "enabled":true, "type":"behavior_tree",
        "root":{"type":"sequence","children":[
            {"type":"script_check","function":"has_ammo"},
            {"type":"script_task","function":"aim"}
        ]}
    });
    let edits = json!([
        {"operation":"add","object_id":object,
         "component":{"id":"guard-nav","enabled":true,"type":"nav_agent"}},
        {"operation":"add","object_id":object,"component":tree}
    ]);
    let request = json!({"expected_session_token":"scene","expected_revision":"0","edits":edits});
    let reply = card
        .editor
        .ai_command("scene", "scene_components_edit", &request);
    assert_eq!(reply["ok"], true, "{reply}");
    let target = json!({"object_id":object,"component_id":"guard-tree"});
    let inspected = card
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(inspected["result"]["component"], tree);
    // A bad function name is refused by the node's path.
    let mut bad = tree.clone();
    bad["root"]["children"][1]["function"] = json!("take aim");
    let replace = json!({"expected_session_token":"scene","expected_revision":"1",
        "edits":[{"operation":"replace","object_id":object,"component":bad}]});
    let reply = card
        .editor
        .ai_command("scene", "scene_components_edit", &replace);
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(reply.to_string().contains("root.children[1]"), "{reply}");
    // The Inspector names both kinds.
    let root = match &card.editor.session.scene().objects[0].components[1].kind {
        Component::BehaviorTree(tree) => tree.root.clone(),
        other => panic!("{other:?}"),
    };
    let kinds: Vec<_> = root
        .children()
        .unwrap()
        .iter()
        .map(crate::scene_editor::component_behavior_tree::node_label)
        .collect();
    assert_eq!(kinds, [Text::BtScriptCheck, Text::BtScriptTask]);
    assert!(matches!(
        root.children().unwrap()[1],
        BtNode::ScriptTask { .. }
    ));
}

#[test]
fn behavior_tree_mcp_adds_and_reads_sense_nodes_and_the_spot_in_play() {
    let mut scene = guard_scene(None);
    scene.objects[0].transform = Default::default();
    // Ground under the guard, for Find Spot.
    let mut ground = scene.objects[0].clone();
    ground.id = "sense-ground".into();
    ground.name = "Ground".into();
    ground.components = vec![serde_json::from_value(json!({
        "id":"sense-ground-collider","enabled":true,"type":"collider","role":"blocker",
        "offset":[0.0,-0.5,0.0],"shape":{"type":"box","half_extents":[20.0,0.5,20.0]}
    }))
    .unwrap()];
    scene.objects.push(ground);
    let mut card = Card::new(scene);
    let object = card.editor.session.scene().objects[0].id.clone();
    let tree = json!({
        "id":"guard-tree", "enabled":true, "type":"behavior_tree",
        "blackboard":[{"name":"seen","type":"object"},{"name":"at","type":"vector"}],
        "root":{"type":"selector","children":[
            {"type":"sequence","children":[
                {"type":"can_see","tag":"visitor","distance":8.0,"angle":90.0,
                 "eye_height":1.5,"target_height":0.5,"blocking_layers":5,"store":"seen"},
                {"type":"wait","seconds":1.0}
            ]},
            {"type":"sequence","children":[
                {"type":"heard_noise","tag":"glass","memory":3.0,"store":"at"},
                {"type":"move_to","key":"at"}
            ]},
            {"type":"sequence","children":[
                {"type":"find_spot","store":"at","radius":4.0,"count":25,"interval":2.0,
                 "rules":[
                    {"type":"agent_distance","prefer":"far"},
                    {"type":"tag_distance","tag":"visitor","prefer":"near","weight":0.5},
                    {"type":"hidden_from","tag":"visitor"},
                    {"type":"visible_to","tag":"visitor","required":false}
                 ]},
                {"type":"wait","seconds":600.0}
            ]}
        ]}
    });
    let edit = |revision: &str, edits: serde_json::Value| json!({"expected_session_token":"scene","expected_revision":revision,"edits":edits});
    let reply = card.editor.ai_command(
        "scene",
        "scene_components_edit",
        &edit(
            "0",
            json!([
                {"operation":"add","object_id":object,
                 "component":{"id":"guard-nav","enabled":true,"type":"nav_agent"}},
                {"operation":"add","object_id":object,"component":tree}
            ]),
        ),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    let target = json!({"object_id":object,"component_id":"guard-tree"});
    let inspected = card
        .editor
        .ai_command("scene", "scene_components_inspect", &target);
    assert_eq!(inspected["result"]["component"], tree);
    // A refusal names the node.
    for (node, field, value) in [
        ("root.children[0].children[0]", "angle", json!(0.0)),
        ("root.children[1].children[0]", "memory", json!(-1.0)),
        ("root.children[2].children[0]", "rules", json!([])),
    ] {
        let mut bad = tree.clone();
        let branch = &mut bad["root"]["children"][node[14..15].parse::<usize>().unwrap()];
        branch["children"][0][field] = value;
        let reply = card.editor.ai_command(
            "scene",
            "scene_components_edit",
            &edit(
                "1",
                json!([{"operation":"replace","object_id":object,"component":bad}]),
            ),
        );
        assert_eq!(reply["ok"], false, "{reply}");
        assert!(reply.to_string().contains(node), "{node}: {reply}");
    }
    assert_eq!(card.editor.session.revision(), 1);

    card.editor.command(Action::Play);
    card.editor.show_pane(Pane::Game, false);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let play = loop {
        card.frame(vec![]);
        let inspected = card
            .editor
            .ai_command("scene", "scene_components_inspect", &target);
        let play = inspected["result"]["play"].clone();
        if !play["spots"].is_null() {
            break play;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} {inspected}",
            card.editor.runtime.status
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    // No visitor is in the scene, so every place counts as hidden.
    let spots = &play["spots"][0];
    assert_eq!(spots["node"], "root.children[2].children[0]", "{play}");
    assert_eq!(
        (&spots["points"], &spots["passed"]),
        (&json!(25), &json!(25))
    );
    assert_eq!(spots["best"]["position"], play["blackboard"][1]["value"]);
    card.editor.command(Action::Play);
    card.frame(vec![]);
}
