//! Material Function files in the editor, on a copy of Belt Crossing whose
//! two belts place `Assets/Belt Scroll.matfn.json`.
use super::*;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use rot_scene::component_scene::ComponentSession;
use std::path::Path;
use std::time::{Duration, Instant};

const FUNCTION: &str = "Assets/Belt Scroll.matfn.json";
const BELTS: [&str; 2] = ["belt-east", "belt-west"];

/// Copy Belt Crossing into `root`, without its function file when
/// `function` is false, and open it with its Assets read.
fn belt_crossing(root: &Path, function: bool) -> ComponentWorkspace {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/belt-crossing");
    std::fs::create_dir(root.join("Assets")).unwrap();
    let mut files = vec![
        "loading-bay.scene.json".to_owned(),
        ".rot-project.json".to_owned(),
        "Assets/Arrow.png".to_owned(),
        "Assets/Arrow.png.rotmeta".to_owned(),
        "Assets/courier.lua".to_owned(),
        "Assets/courier.lua.rotmeta".to_owned(),
    ];
    if function {
        // The crates' Stripe Mask, which places Belt Scroll, and their paint.
        for file in [
            FUNCTION,
            "Assets/Stripe Mask.matfn.json",
            "Assets/Crate Paint.material.json",
            "Assets/Red Crate.material.json",
            "Assets/Teal Crate.material.json",
        ] {
            files.push(file.to_owned());
            files.push(format!("{file}.rotmeta"));
        }
    }
    for file in files {
        std::fs::copy(sample.join(&file), root.join(&file)).unwrap();
    }
    open(root)
}

fn open(root: &Path) -> ComponentWorkspace {
    let path = root.join("loading-bay.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while editor.assets.is_none()
        || (root.join(FUNCTION).exists() && editor.material_function_files.is_empty())
    {
        assert!(Instant::now() < deadline, "Assets were never read");
        editor.poll_assets(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    editor.reconcile_opened();
    editor
}

fn graph_of(editor: &ComponentWorkspace, id: &str) -> MaterialGraph {
    editor.session.scene().materials[id]
        .material_graph
        .as_ref()
        .unwrap()
        .authored()
        .clone()
}

/// The digest each belt's Function node carries.
fn digests(editor: &ComponentWorkspace) -> Vec<String> {
    BELTS
        .iter()
        .map(|id| {
            graph_of(editor, id)
                .nodes
                .iter()
                .find_map(|node| match &node.kind {
                    MaterialNodeKind::Function { digest, .. } => Some(digest.clone()),
                    _ => None,
                })
                .unwrap()
        })
        .collect()
}

/// The westbound belt's graph with its function open in the canvas.
fn open_function(editor: &ComponentWorkspace) -> graph_editor::Draft {
    let graph = graph_of(editor, "belt-west");
    let index = graph
        .nodes
        .iter()
        .position(|node| matches!(node.kind, MaterialNodeKind::Function { .. }))
        .unwrap();
    let draft = editor.open_material_function(graph_editor::Draft::new(graph), index);
    assert!(draft.function_mode().is_some(), "{:?}", draft.error);
    draft
}

fn set_bands(draft: &mut graph_editor::Draft, value: f32) {
    let bands = draft
        .graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "bands")
        .unwrap();
    bands.kind = MaterialNodeKind::Float {
        value,
        parameter: None,
    };
}

#[test]
fn one_function_edit_updates_both_belts_and_one_undo_restores_file_and_materials() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut editor = belt_crossing(root, true);
    let original = std::fs::read(root.join(FUNCTION)).unwrap();
    let materials = editor.session.scene().materials.clone();
    let history = editor.session.history_position().0;
    let digest = rot_scene::material_function_digest(&original);
    assert_eq!(digests(&editor), [digest.clone(), digest]);

    let mut draft = open_function(&editor);
    assert_eq!(draft.function_mode().unwrap().name, "Belt Scroll");
    set_bands(&mut draft, 6.0);
    let written = editor
        .apply_material_function(&draft, "Westbound Hazard Stripes")
        .unwrap();
    let after = std::fs::read(root.join(FUNCTION)).unwrap();
    assert_eq!(after, written.body.to_json().as_bytes());
    assert_eq!(
        digests(&editor),
        [written.digest.clone(), written.digest.clone()]
    );
    for id in BELTS {
        assert_ne!(
            editor.session.scene().materials[id].surface_shader,
            materials[id].surface_shader,
            "{id} draws the edited function"
        );
    }
    assert_eq!(editor.session.history_position().0, history + 1, "one step");
    assert_eq!(editor.session.history_label(true), Some("Edit Function"));
    // The canvas returns to the material, which places the file as written.
    let mut material = draft.close_function();
    material.refresh_function("matfn-belt-crossing-belt-scroll", &written);
    assert_eq!(material.graph, graph_of(&editor, "belt-west"));

    editor.command(Action::Undo);
    assert_eq!(std::fs::read(root.join(FUNCTION)).unwrap(), original);
    for id in BELTS {
        assert_eq!(editor.session.scene().materials[id], materials[id], "{id}");
    }
    assert_eq!(
        editor.material_functions["matfn-belt-crossing-belt-scroll"].digest,
        rot_scene::material_function_digest(&original)
    );
    editor.command(Action::Redo);
    assert_eq!(std::fs::read(root.join(FUNCTION)).unwrap(), after);
    assert_eq!(digests(&editor), [written.digest.clone(), written.digest]);
}

#[test]
fn function_edit_is_refused_over_a_changed_file_a_renamed_input_or_a_broken_material() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut editor = belt_crossing(root, true);
    let materials = editor.session.scene().materials.clone();
    let history = editor.session.history_position();

    // Renaming an input both belts connect names a material that uses it.
    let mut draft = open_function(&editor);
    let mode = draft.function_mode_mut().unwrap();
    mode.inputs[0].name = "Rate".into();
    for node in &mut draft.graph.nodes {
        if let MaterialNodeKind::FunctionInput { name, .. } = &mut node.kind {
            *name = "Rate".into();
        }
    }
    let error = editor
        .apply_material_function(&draft, "Westbound Hazard Stripes")
        .unwrap_err();
    assert_eq!(
        error,
        "Input \"Speed\" is connected in material \"Eastbound Arrows\". Disconnect it there first."
    );

    // Removing it is refused the same way.
    let mut draft = open_function(&editor);
    draft.function_mode_mut().unwrap().inputs.clear();
    for node in &mut draft.graph.nodes {
        if node.id == "speed" {
            node.kind = MaterialNodeKind::Float {
                value: 1.0,
                parameter: None,
            };
        }
    }
    assert_eq!(
        editor
            .apply_material_function(&draft, "Westbound Hazard Stripes")
            .unwrap_err(),
        "Input \"Speed\" is connected in material \"Eastbound Arrows\". Disconnect it there first."
    );

    // A new input the function reads, which no material connects yet.
    let mut draft = open_function(&editor);
    let mode = draft.function_mode_mut().unwrap();
    mode.inputs.push(rot_scene::MaterialFunctionInput {
        name: "Offset".into(),
        value_type: rot_scene::MaterialValueType::Float,
    });
    mode.output.source = Some("shifted".into());
    let added: MaterialGraph = serde_json::from_value(serde_json::json!({"nodes": [
        {"id":"offset","position":[0,0],"kind":{"type":"function_input","name":"Offset","value_type":"float"}},
        {"id":"shifted","position":[0,0],"kind":{"type":"add","a":"phase","b":"offset"}}
    ]}))
    .unwrap();
    draft.graph.nodes.extend(added.nodes);
    let error = editor
        .apply_material_function(&draft, "Westbound Hazard Stripes")
        .unwrap_err();
    assert_eq!(
        error,
        "Material \"Eastbound Arrows\": Node \"phase\" / Offset: Connect a Float input."
    );

    // The file changed on disk after it was opened.
    let mut draft = open_function(&editor);
    set_bands(&mut draft, 6.0);
    let elsewhere = std::fs::read_to_string(root.join(FUNCTION))
        .unwrap()
        .replace("\"value\": 4.0", "\"value\": 5.0");
    std::fs::write(root.join(FUNCTION), &elsewhere).unwrap();
    assert!(editor
        .apply_material_function(&draft, "Westbound Hazard Stripes")
        .is_err());
    assert_eq!(
        std::fs::read_to_string(root.join(FUNCTION)).unwrap(),
        elsewhere
    );
    assert_eq!(editor.session.scene().materials, materials);
    assert_eq!(editor.session.history_position(), history);
    // Once Assets has read it, the open function says so before writing.
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while editor.material_function_files["matfn-belt-crossing-belt-scroll"].bytes[..]
        != *elsewhere.as_bytes()
    {
        assert!(Instant::now() < deadline, "the change was never read");
        editor.poll_assets(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        editor
            .apply_material_function(&draft, "Westbound Hazard Stripes")
            .unwrap_err(),
        "The function file changed on disk. Cancel and open it again."
    );
}

#[test]
fn a_missing_function_file_keeps_the_stored_copy_and_warns_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/belt-crossing/loading-bay.scene.json");
    let saved = rot_scene::component_scene::ComponentScene::open(sample).unwrap();
    let mut editor = belt_crossing(root, false);
    for id in BELTS {
        assert_eq!(
            editor.session.scene().materials[id].surface_shader,
            saved.materials[id].surface_shader,
            "{id} renders its stored copy"
        );
    }
    editor.material_refresh_pending = true;
    editor.reconcile_materials();
    let warnings: Vec<_> = editor
        .console
        .entries()
        .filter(|entry| entry.level == crate::console::Level::Warning)
        .map(|entry| entry.text.clone())
        .collect();
    assert_eq!(
        warnings,
        [
            "Function file \"matfn-belt-crossing-belt-scroll\" is missing. Stored copies render \
          in: \"Eastbound Arrows\", \"Westbound Hazard Stripes\"",
            "Function file \"matfn-belt-crossing-stripe-mask\" is missing. Stored copies render \
          in: \"Red Crate\", \"Teal Crate\""
        ],
        "one warning, told once"
    );
    assert!(!editor.session.is_dirty());
}

#[test]
fn a_scene_opened_after_its_function_changed_refreshes_its_copies_by_digest() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let editor = belt_crossing(root, true);
    let before = editor.session.scene().materials.clone();
    drop(editor);
    let changed = std::fs::read_to_string(root.join(FUNCTION))
        .unwrap()
        .replace("\"value\": 4.0", "\"value\": 6.0");
    std::fs::write(root.join(FUNCTION), &changed).unwrap();
    let editor = open(root);
    let digest = rot_scene::material_function_digest(changed.as_bytes());
    assert_eq!(digests(&editor), [digest.clone(), digest]);
    for id in BELTS {
        assert_ne!(
            editor.session.scene().materials[id].surface_shader,
            before[id].surface_shader
        );
    }
    assert!(!editor.session.is_dirty(), "a refresh on open is no edit");
}

#[test]
fn function_node_preview_reads_what_the_inline_nodes_read() {
    let dir = tempfile::tempdir().unwrap();
    let editor = belt_crossing(dir.path(), true);
    let material = &editor.session.scene().materials["belt-west"];
    let graph = graph_of(&editor, "belt-west");
    let index = graph
        .nodes
        .iter()
        .position(|node| node.id == "phase")
        .unwrap();
    // The same scroll with its nodes inline, as the belt was written before.
    let inline: MaterialGraph = serde_json::from_value(serde_json::json!({"nodes": [
        {"id":"uv","position":[0,0],"kind":{"type":"uv_u"}},
        {"id":"bands","position":[0,0],"kind":{"type":"float","value":4.0}},
        {"id":"clock","position":[0,0],"kind":{"type":"time"}},
        {"id":"speed","position":[0,0],"kind":{"type":"float","value":1.0,"parameter":"speed"}},
        {"id":"repeat","position":[0,0],"kind":{"type":"multiply","a":"uv","b":"bands"}},
        {"id":"scroll","position":[0,0],"kind":{"type":"multiply","a":"clock","b":"speed"}},
        {"id":"phase","position":[0,0],"kind":{"type":"add","a":"repeat","b":"scroll"}}
    ]}))
    .unwrap();
    let range = |graph: &MaterialGraph, index| {
        let mut json = graph_editor::node_preview::node_range_json(
            graph,
            index,
            material,
            &Default::default(),
            None,
        );
        json.as_object_mut().unwrap().remove("node_id");
        json
    };
    let placed = range(&graph, index);
    assert!(placed.get("min").is_some(), "{placed}");
    assert_eq!(placed, range(&inline, 6));
}

fn call(editor: &mut ComponentWorkspace, op: &str, args: serde_json::Value) -> serde_json::Value {
    editor.ai_command("session", op, &args)
}

#[test]
fn material_function_tools_edit_both_belts_in_one_undo_step_and_refuse_a_stale_digest() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut editor = belt_crossing(root, true);
    let original = std::fs::read(root.join(FUNCTION)).unwrap();
    let materials = editor.session.scene().materials.clone();
    let listed = call(&mut editor, mcp::INSPECT, json!({}));
    assert_eq!(listed["ok"], true, "{listed}");
    let file = &listed["result"]["functions"][0];
    assert_eq!(file["function_id"], "matfn-belt-crossing-belt-scroll");
    assert_eq!(file["name"], "Belt Scroll");
    assert_eq!(file["inputs"], json!([{"name": "Speed", "type": "float"}]));
    assert_eq!(file["output_type"], "float");
    let read = call(
        &mut editor,
        mcp::INSPECT,
        json!({"function_id": "matfn-belt-crossing-belt-scroll"}),
    );
    let read = &read["result"];
    // The crates reach it through Stripe Mask.
    assert_eq!(
        read["scene_materials"],
        json!([
            "belt-east",
            "belt-west",
            "material-belt-crossing-red-crate",
            "material-belt-crossing-teal-crate"
        ])
    );
    let digest = read["digest"].as_str().unwrap().to_owned();
    assert_eq!(digest, rot_scene::material_function_digest(&original));
    let mut function = read["function"].clone();
    let bands = function["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|node| node["id"] == "bands")
        .unwrap();
    bands["kind"]["value"] = json!(6.0);
    let edit = |digest: &str, revision: &serde_json::Value| {
        json!({
            "expected_session_token": "session",
            "expected_revision": revision,
            "function_id": "matfn-belt-crossing-belt-scroll",
            "expected_digest": digest,
            "function": function,
        })
    };
    let history = editor.session.history_position().0;
    let stale = call(
        &mut editor,
        mcp::EDIT,
        edit(&"0".repeat(64), &read["guards"]["revision"]),
    );
    assert_eq!(stale["error"]["code"], "stale_function", "{stale}");
    assert_eq!(std::fs::read(root.join(FUNCTION)).unwrap(), original);

    let edited = call(
        &mut editor,
        mcp::EDIT,
        edit(&digest, &read["guards"]["revision"]),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    let written = std::fs::read(root.join(FUNCTION)).unwrap();
    let digest = rot_scene::material_function_digest(&written);
    assert_eq!(edited["result"]["digest"], digest.as_str());
    assert_eq!(digests(&editor), [digest.clone(), digest]);
    assert_eq!(editor.session.history_position().0, history + 1, "one step");
    editor.command(Action::Undo);
    assert_eq!(std::fs::read(root.join(FUNCTION)).unwrap(), original);
    assert_eq!(editor.session.scene().materials, materials);

    // A material places a file by ID; the editor fills in its stored copy.
    let revision = editor.session.revision().to_string();
    let created = call(
        &mut editor,
        mcp::CREATE,
        json!({
            "expected_session_token": "session",
            "expected_revision": revision,
            "name": "Doubled",
            "function": {
                "inputs": [{"name": "Value", "type": "float"}],
                "nodes": [
                    {"id":"in","position":[0,0],"kind":{"type":"function_input","name":"Value","value_type":"float"}},
                    {"id":"sum","position":[0,0],"kind":{"type":"add","a":"in","b":"in"}}
                ],
                "output": {"type": "float", "source": "sum"}
            }
        }),
    );
    assert_eq!(created["ok"], true, "{created}");
    assert_eq!(created["result"]["path"], "Assets/Doubled.matfn.json");
    let created_id = created["result"]["function_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(root.join("Assets/Doubled.matfn.json.rotmeta").is_file());
    let revision = editor.session.revision().to_string();
    let assets = editor.material_asset_revision().to_string();
    let set = call(
        &mut editor,
        "scene_material_set",
        json!({
            "expected_session_token": "session",
            "expected_revision": revision,
            "expected_asset_revision": assets,
            "material_id": "doubled-roughness",
            "material": {
                "tint": [1.0, 1.0, 1.0], "base_color_texture": null,
                "filter": "linear", "address": "repeat",
                "material_graph": {"nodes": [
                    {"id":"half","position":[0,0],"kind":{"type":"float","value":0.25}},
                    {"id":"twice","position":[0,0],"kind":{"type":"function","function":created_id,"inputs":{"Value":"half"}}},
                    {"id":"amber","position":[0,0],"kind":{"type":"color","value":[1.0,0.5,0.0]}},
                    {"id":"out","position":[0,0],"kind":{"type":"output","color":"amber","roughness":"twice"}}
                ]}
            },
        }),
    );
    assert_eq!(set["ok"], true, "{set}");
    let graph = graph_of(&editor, "doubled-roughness");
    let MaterialNodeKind::Function { digest, body, .. } = &graph.nodes[1].kind else {
        panic!("a Function node")
    };
    assert_eq!(*digest, created["result"]["digest"].as_str().unwrap());
    assert_eq!(body.inputs.len(), 1);
    // An ID no file has is refused.
    let revision = editor.session.revision().to_string();
    let assets = editor.material_asset_revision().to_string();
    let missing = call(
        &mut editor,
        "scene_material_set",
        json!({
            "expected_session_token": "session",
            "expected_revision": revision,
            "expected_asset_revision": assets,
            "material_id": "doubled-roughness",
            "material": {
                "tint": [1.0, 1.0, 1.0], "base_color_texture": null,
                "filter": "linear", "address": "repeat",
                "material_graph": {"nodes": [
                    {"id":"twice","position":[0,0],"kind":{"type":"function","function":"matfn-none"}},
                    {"id":"amber","position":[0,0],"kind":{"type":"color","value":[1.0,0.5,0.0]}},
                    {"id":"out","position":[0,0],"kind":{"type":"output","color":"amber","roughness":"twice"}}
                ]}
            },
        }),
    );
    assert_eq!(missing["error"]["code"], "invalid_graph", "{missing}");
}
