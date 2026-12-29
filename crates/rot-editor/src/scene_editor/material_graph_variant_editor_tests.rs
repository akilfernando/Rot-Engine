//! In-process checks of the Shared Value and Switch nodes: set through MCP,
//! read back, previewed, and edited on their cards.
use super::*;
use crate::scene_editor::component_workspace::component_shader_values::ShaderValuesPage;
use rot_scene::shader_values::{ShaderValue, ShaderValueKind};

fn with_values(editor: &mut ComponentWorkspace) {
    let row = |name: &str, kind, default| ShaderValue {
        name: name.into(),
        kind,
        default,
    };
    editor.shader_values = ShaderValuesPage::new(vec![
        row("wetness", ShaderValueKind::Number, [0.25, 0.0, 0.0, 0.0]),
        row("wind", ShaderValueKind::Vector2, [0.0; 4]),
        row("rain_tint", ShaderValueKind::Color, [0.1, 0.2, 0.3, 0.0]),
    ]);
}

fn rain() -> serde_json::Value {
    json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"tint","position":[0.0,120.0],"kind":{"type":"shared_value","name":"rain_tint","value_type":"color"}},
        {"id":"rainy","position":[200.0,0.0],"kind":{"type":"switch","name":"rain","default":true,"on":"tint","off":"base"}},
        {"id":"output","position":[400.0,0.0],"kind":{"type":"output","color":"rainy"}}
    ]})
}

#[test]
fn shared_value_and_switch_nodes_set_through_mcp_follow_the_project_and_the_material() {
    let directory = project();
    let mut editor = editor(directory.path());
    // The project has no such value yet: refused by name, nothing changes.
    let refused = set_graph(&mut editor, &rain());
    assert_eq!(refused["ok"], false, "{refused}");
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("shared.rain_tint is not a Shader Value"),
        "{message}"
    );
    assert!(message.contains("tint"), "names the node: {message}");
    assert!(editor.session.scene().materials["lit"]
        .material_graph
        .is_none());

    with_values(&mut editor);
    // A value of another type is refused too.
    let mut wrong = rain();
    wrong["nodes"][1]["kind"] =
        json!({"type":"shared_value","name":"wetness","value_type":"color"});
    let refused = set_graph(&mut editor, &wrong);
    let message = refused["error"]["message"].as_str().unwrap();
    assert!(message.contains("shared.wetness is a"), "{message}");
    let reply = set_graph(&mut editor, &rain());
    assert_eq!(reply["ok"], true, "{reply}");
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap()
        .clone();
    assert_eq!(
        row["shader_switches_declared"],
        json!([{"name":"rain","default":true}])
    );
    let range = |editor: &mut ComponentWorkspace| {
        let page = editor.ai_command(
            "scene",
            "material_inspect",
            &json!({"graph_material_id":"lit","graph_node_id":"rainy","limit":"4"}),
        );
        let nodes = page["result"]["nodes"].clone();
        assert_eq!(nodes, rain()["nodes"], "nodes read back as they were set");
        page["result"]["node_range"]["max"].clone()
    };
    let on = range(&mut editor);
    let expected = json!([0.1_f32, 0.2_f32, 0.3_f32]);
    assert_eq!(on, expected, "the project's colour");
    let reply = editor.ai_command(
        "scene",
        "scene_material_set",
        &json!({
            "material_id":"lit","expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.material_asset_revision().to_string(),
            "material":{"tint":[1,1,1],"base_color_texture":null,"filter":"linear",
                "address":"repeat","shader_switches":{"rain":false}},
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(range(&mut editor), json!([1.0, 1.0, 1.0]), "the tint");
}

#[test]
fn a_shared_value_card_lists_what_a_graph_can_read_and_sets_its_type() {
    let directory = project();
    let mut editor = editor(directory.path());
    with_values(&mut editor);
    edit_lit(&mut editor);
    editor.material_draft.as_mut().unwrap().graph =
        Some(graph_editor::Draft::new(rot_scene::MaterialGraph::default()));
    let mut ui = Driver::new();
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    ui.click(&mut editor, Text::MaterialGraphSharedValue.plain());
    ui.click(&mut editor, "—");
    assert!(ui.shows("wetness") && ui.shows("rain_tint"));
    assert!(!ui.shows("wind"), "a graph has no wire for a Vector 2");
    ui.click(&mut editor, "rain_tint");
    let last = |editor: &mut ComponentWorkspace| {
        let graph = &editor.material_draft.as_ref().unwrap().graph;
        graph
            .as_ref()
            .unwrap()
            .graph
            .nodes
            .last()
            .unwrap()
            .kind
            .clone()
    };
    assert_eq!(
        last(&mut editor),
        MaterialNodeKind::SharedValue {
            name: "rain_tint".into(),
            value_type: rot_scene::MaterialValueType::Color,
        }
    );
    assert!(ui.shows("Shared Value · rain_tint"), "{:?}", ui.texts);

    ui.click(&mut editor, Text::MaterialGraphAddNode.plain());
    ui.click(&mut editor, Text::MaterialGraphSwitch.plain());
    for text in [
        "Switch Name",
        "On by Default",
        "On · Float or Color",
        "Off · Float or Color",
    ] {
        assert!(ui.shows(text), "{text}: {:?}", ui.texts);
    }
    assert!(matches!(
        last(&mut editor),
        MaterialNodeKind::Switch { default: true, .. }
    ));
}
