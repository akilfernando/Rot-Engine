//! In-process checks of a graph Color exposed as a shader parameter: set
//! and changed through MCP with Undo, and shown as a colour in the editor.
use super::*;

fn tinted() -> serde_json::Value {
    json!({"nodes":[
        {"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},
        {"id":"paint","position":[0.0,120.0],"kind":{"type":"color","value":[0.9,0.4,0.1],"parameter":"paint"}},
        {"id":"amount","position":[0.0,240.0],"kind":{"type":"float","value":0.5,"parameter":"amount"}},
        {"id":"mixed","position":[200.0,0.0],"kind":{"type":"mix","a":"base","b":"paint","weight":"amount"}},
        {"id":"output","position":[400.0,0.0],"kind":{"type":"output","color":"mixed"}}
    ]})
}

#[test]
fn graph_color_parameter_is_set_and_changed_through_mcp_with_undo() {
    let directory = project();
    let mut editor = editor(directory.path());
    let reply = set_graph(&mut editor, &tinted());
    assert_eq!(reply["ok"], true, "{reply}");
    let material = &editor.session.scene().materials["lit"];
    assert_eq!(material.shader_parameters["paint"], [0.9, 0.4, 0.1, 0.0]);
    let inspect = editor.ai_command("scene", "material_inspect", &json!({}));
    let row = inspect["result"]["materials"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["material_id"] == "lit")
        .unwrap()
        .clone();
    assert_eq!(
        row["shader_parameters_declared"],
        json!([{"name":"amount","type":"f32"},{"name":"paint","type":"vec3<f32>"}]),
        "{row}"
    );

    // An AI app changes the colour by name, as it sets any parameter.
    let before = editor.session.scene().materials["lit"].clone();
    let (position, _) = editor.session.history_position();
    let reply = editor.ai_command(
        "scene",
        "scene_material_set",
        &json!({
            "material_id":"lit","expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":editor.material_asset_revision().to_string(),
            "material":{"tint":[1,1,1],"base_color_texture":null,"filter":"linear",
                "address":"repeat","shader_parameters":{"paint":[0.1,0.2,0.9],"amount":0.5}},
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(editor.session.history_position().0, position + 1);
    let changed = &editor.session.scene().materials["lit"];
    assert_eq!(changed.shader_parameters["paint"], [0.1, 0.2, 0.9, 0.0]);
    assert_eq!(
        changed.surface_shader, before.surface_shader,
        "the shader is unchanged"
    );
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene().materials["lit"], before);
}

#[test]
fn graph_color_parameter_shows_a_name_field_on_the_node_and_a_colour_in_the_form() {
    let directory = project();
    let mut editor = editor(directory.path());
    let reply = set_graph(&mut editor, &tinted());
    assert_eq!(reply["ok"], true, "{reply}");
    let source = editor.session.scene().materials["lit"]
        .surface_shader
        .clone()
        .unwrap();
    // The form's row for a vec3 parameter is a colour picker.
    let declared = rot_render::surface_shader_parameters(&source).unwrap();
    assert!(declared.iter().any(|parameter| parameter.name == "paint"
        && parameter.kind == rot_render::ShaderParameterKind::Vec3));
    edit_lit(&mut editor);
    let mut ui = Driver::new();
    // Let the modal settle, then open Surface Shader.
    for _ in 0..40 {
        ui.frame(&mut editor, Vec::new());
    }
    ui.scroll_to(
        &mut editor,
        Text::ComponentName.plain(),
        Text::MaterialSurfaceShader.plain(),
    );
    ui.click(&mut editor, Text::MaterialSurfaceShader.plain());
    // Rows follow the names: amount, then paint.
    ui.scroll_to(&mut editor, Text::ComponentName.plain(), "paint");
    for text in ["amount", "paint"] {
        assert!(ui.shows(text), "{text}: {:?}", ui.texts);
    }

    // In the graph, a selected Color node offers its parameter name. With
    // no Output the canvas selects the first node.
    let paint = editor.session.scene().materials["lit"]
        .material_graph
        .as_ref()
        .unwrap()
        .nodes[1]
        .clone();
    assert_eq!(paint.id, "paint");
    editor.material_draft.as_mut().unwrap().graph =
        Some(graph_editor::Draft::new(rot_scene::MaterialGraph {
            nodes: vec![paint],
        }));
    ui.frame(&mut editor, Vec::new());
    ui.frame(&mut editor, Vec::new());
    assert!(
        ui.shows(Text::MaterialGraphParameter.plain()),
        "{:?}",
        ui.texts
    );
}
