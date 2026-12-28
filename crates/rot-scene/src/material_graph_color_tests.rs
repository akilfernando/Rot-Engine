//! Color nodes exposed as parameters: one slot each beside the Floats,
//! ordered by name, set per material and per Material Instance.
use super::*;
use crate::MaterialOverrides;
use serde_json::json;

/// Stripes between two exposed Colors, scrolled by an exposed Float.
fn tinted() -> MaterialGraph {
    serde_json::from_value(json!({"nodes": [
        {"id":"u","position":[0,0],"kind":{"type":"uv_u"}},
        {"id":"speed","position":[0,80],"kind":{"type":"float","value":1.5,"parameter":"speed"}},
        {"id":"time","position":[0,160],"kind":{"type":"time"}},
        {"id":"scroll","position":[180,80],"kind":{"type":"multiply","a":"time","b":"speed"}},
        {"id":"phase","position":[360,0],"kind":{"type":"add","a":"u","b":"scroll"}},
        {"id":"cycle","position":[540,0],"kind":{"type":"fract","value":"phase"}},
        {"id":"half","position":[540,100],"kind":{"type":"float","value":0.5}},
        {"id":"band","position":[720,0],"kind":{"type":"step","edge":"half","value":"cycle"}},
        {"id":"stripe","position":[720,100],"kind":{"type":"color","value":[0.9,0.4,0.1],"parameter":"stripe"}},
        {"id":"ground","position":[720,200],"kind":{"type":"color","value":[0.1,0.1,0.12],"parameter":"accent"}},
        {"id":"paint","position":[900,0],"kind":{"type":"mix","a":"ground","b":"stripe","weight":"band"}},
        {"id":"out","position":[1080,0],"kind":{"type":"output","color":"paint"}}
    ]}))
    .unwrap()
}

#[test]
fn color_parameter_takes_a_slot_by_name_and_seeds_its_value() {
    let graph = tinted();
    let source = graph.emit_wgsl().unwrap();
    // Every exposed name in sorted order, each with its own type.
    assert!(
        source.starts_with("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, accent: vec3<f32>, speed: f32, stripe: vec3<f32>) -> vec3<f32> {"),
        "{source}"
    );
    assert!(source.contains("= stripe;") && source.contains("= accent;"));
    assert!(
        !source.contains("vec3<f32>(0.9"),
        "an exposed Color is no constant"
    );

    let mut material = OpaqueMaterial::default();
    material.set_material_graph(graph.clone()).unwrap();
    assert_eq!(material.shader_parameters["stripe"], [0.9, 0.4, 0.1, 0.0]);
    assert_eq!(material.shader_parameters["accent"], [0.1, 0.1, 0.12, 0.0]);
    assert_eq!(material.shader_parameters["speed"], [1.5, 0.0, 0.0, 0.0]);
    let published = material.material_graph.as_ref().unwrap();
    let order: Vec<_> = published
        .parameters()
        .map(|(name, parameter)| (name, parameter.value_type, parameter.lanes()))
        .collect();
    assert_eq!(
        order,
        [
            ("accent", MaterialValueType::Color, 3),
            ("speed", MaterialValueType::Float, 1),
            ("stripe", MaterialValueType::Color, 3),
        ]
    );

    // The node reads back as written, and a set value is kept on re-publish.
    let text = serde_json::to_value(&graph).unwrap();
    assert_eq!(
        text["nodes"][8]["kind"],
        json!({"type":"color","value":[0.9_f32,0.4_f32,0.1_f32],"parameter":"stripe"})
    );
    let read: MaterialGraph = serde_json::from_value(text).unwrap();
    assert_eq!(read, graph);
    material
        .shader_parameters
        .insert("stripe".into(), [0.0, 0.5, 1.0, 0.0]);
    material.set_material_graph(read).unwrap();
    assert_eq!(material.shader_parameters["stripe"], [0.0, 0.5, 1.0, 0.0]);
    material.validate_graph_cache().unwrap();
}

#[test]
fn a_fifth_parameter_is_refused_naming_its_node_and_names_stay_unique() {
    let mut graph = tinted();
    graph.nodes.push(MaterialNode {
        id: "glow".into(),
        position: [0.0, 300.0],
        kind: MaterialNodeKind::Color {
            value: [1.0, 1.0, 0.0],
            parameter: Some("glow".into()),
        },
    });
    graph.nodes.push(MaterialNode {
        id: "fade".into(),
        position: [0.0, 400.0],
        kind: MaterialNodeKind::Float {
            value: 0.5,
            parameter: Some("fade".into()),
        },
    });
    // glow and fade reach the Output through a second mix.
    graph.nodes.push(MaterialNode {
        id: "lit".into(),
        position: [1000.0, 0.0],
        kind: MaterialNodeKind::Mix {
            a: Some("paint".into()),
            b: Some("glow".into()),
            weight: Some("fade".into()),
        },
    });
    let out = graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "out")
        .unwrap();
    assert!(out.kind.set_input(MaterialPort::Color, Some("lit".into())));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("fade"), "{error}");
    assert!(
        error.message.contains("at most 4 parameters"),
        "{}",
        error.message
    );
    assert!(error.message.contains("\"fade\""), "{}", error.message);

    // A name exposed by a Float and a Color is refused.
    let mut graph = tinted();
    let ground = graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "ground")
        .unwrap();
    ground.kind = MaterialNodeKind::Color {
        value: [0.0; 3],
        parameter: Some("speed".into()),
    };
    let error = graph.emit_wgsl().unwrap_err();
    assert!(error.message.contains("already exposed"), "{error}");

    // An invalid name is refused on the node.
    let mut graph = tinted();
    graph.nodes[8].kind = MaterialNodeKind::Color {
        value: [0.0; 3],
        parameter: Some("2nd".into()),
    };
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("stripe"));
    assert!(error.message.contains("Color parameter"), "{error}");
}

#[test]
fn an_instance_overrides_a_color_parameter_by_name() {
    let mut parent = OpaqueMaterial::default();
    parent.set_material_graph(tinted()).unwrap();
    let overrides: MaterialOverrides = serde_json::from_value(json!({
        "shader_parameters": {"stripe": [0.1, 0.8, 0.2, 0.0]}
    }))
    .unwrap();
    let mut instance = parent.clone();
    overrides.apply(&mut instance);
    assert_eq!(instance.shader_parameters["stripe"], [0.1, 0.8, 0.2, 0.0]);
    assert_eq!(
        instance.shader_parameters["accent"],
        parent.shader_parameters["accent"]
    );
    instance.validate_graph_cache().unwrap();
    assert!(Arc::ptr_eq(
        instance.surface_shader.as_ref().unwrap(),
        parent.surface_shader.as_ref().unwrap()
    ));
}

#[test]
fn a_function_cannot_expose_a_color_parameter() {
    let function: MaterialFunction = serde_json::from_value(json!({
        "inputs": [],
        "nodes": [{"id":"tint","position":[0,0],"kind":{"type":"color","value":[1,0,0],"parameter":"tint"}}],
        "output": {"type":"color","source":"tint"}
    }))
    .unwrap();
    let error = function.validate().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("tint"));
    assert!(
        error.message.contains("cannot expose a parameter"),
        "{error}"
    );
}
