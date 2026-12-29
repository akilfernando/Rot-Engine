//! The Output's Normal input: what it emits, what its chain refuses and
//! how it saves.
use super::*;
use serde_json::json;

/// A graph whose Output Color is Base Color and whose Normal is `normal`,
/// with the sources `tilt` (a Color), `base` (Base Color), `half` (0.5) and
/// whatever `more` adds.
fn with_normal(normal: &str, more: serde_json::Value) -> MaterialGraph {
    let mut nodes = vec![
        json!({"id":"base","position":[0,0],"kind":{"type":"base_color"}}),
        json!({"id":"tilt","position":[0,100],"kind":{"type":"color","value":[0.7,0.5,0.9]}}),
        json!({"id":"half","position":[0,200],"kind":{"type":"float","value":0.5}}),
    ];
    nodes.extend(more.as_array().unwrap().iter().cloned());
    nodes.push(json!({"id":"out","position":[600,0],"kind":{"type":"output","color":"base","normal":normal}}));
    serde_json::from_value(json!({ "nodes": nodes })).unwrap()
}

fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no {name} in {source}"));
    let end = source[start..].find("\n}\n").unwrap() + start + 3;
    &source[start..end]
}

#[test]
fn material_graph_normal_emits_the_normal_function_through_the_tangent_frame() {
    let graph = with_normal("tilt", json!([]));
    let source = graph.emit_wgsl().unwrap();
    assert_eq!(
        function(&source, "normal"),
        "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {\n    let graph_node_0: vec3<f32> = vec3<f32>(0.7, 0.5, 0.9);\n    let graph_node_1: vec3<f32> = tangent_to_world(base, graph_node_0 * 2.0 - vec3<f32>(1.0));\n    return graph_node_1;\n}\n"
    );
    // After the surface, Emission, Roughness and Metallic, before alpha.
    let mut graph = graph;
    let out = graph.nodes.last_mut().unwrap();
    out.kind
        .set_input(MaterialPort::Metallic, Some("half".into()));
    out.kind
        .set_input(MaterialPort::Opacity, Some("half".into()));
    let source = graph.emit_wgsl().unwrap();
    let at = |name: &str| source.find(&format!("fn {name}(")).unwrap();
    assert!(at("surface") < at("metallic") && at("metallic") < at("normal"));
    assert!(at("normal") < at("alpha"));
    // The input is optional, a Color, and listed between Metallic and Opacity.
    let kind = &graph.nodes.last().unwrap().kind;
    assert!(kind.input_is_optional(MaterialPort::Normal));
    let ports: Vec<_> = kind.ports().iter().map(|&(port, _)| port).collect();
    assert_eq!(
        ports,
        [
            MaterialPort::Color,
            MaterialPort::Emission,
            MaterialPort::Roughness,
            MaterialPort::Metallic,
            MaterialPort::Normal,
            MaterialPort::Opacity,
            MaterialPort::VertexOffset,
            MaterialPort::Coat,
        ]
    );
    assert_eq!(MaterialPort::Normal.label(), "Normal");
}

#[test]
fn material_graph_normal_refuses_base_color_and_a_float() {
    // Base Color reads the surface's normal there: refused, by node.
    let graph = with_normal(
        "lean",
        json!([{"id":"lean","position":[200,0],"kind":{"type":"mix","a":"tilt","b":"base","weight":"half"}}]),
    );
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("base"), "{error}");
    assert_eq!(
        error.to_string(),
        "Node \"base\": Normal cannot use a Base Color node: there it reads the surface's normal."
    );
    assert!(error.message.chars().count() <= 80);
    // The same node may feed Color.
    with_normal("tilt", json!([])).emit_wgsl().unwrap();
    // A Float is the wrong type.
    let error = with_normal("half", json!([])).emit_wgsl().unwrap_err();
    assert_eq!(error.port, Some(MaterialPort::Normal));
    assert!(
        error
            .to_string()
            .contains("Normal: This input needs a Color"),
        "{error}"
    );
    // A parameter cannot shadow the frame builtin.
    let graph = with_normal(
        "tilt",
        json!([{"id":"p","position":[0,300],"kind":{"type":"float","value":1.0,"parameter":"tangent_to_world"}},
               {"id":"use","position":[200,300],"kind":{"type":"mix","a":"tilt","b":"tilt","weight":"p"}}]),
    );
    let mut graph = graph;
    graph
        .nodes
        .last_mut()
        .unwrap()
        .kind
        .set_input(MaterialPort::Normal, Some("use".into()));
    assert!(graph.emit_wgsl().is_err());
}

#[test]
fn material_graph_normal_round_trips_and_old_graphs_resave_unchanged() {
    let graph = with_normal("tilt", json!([]));
    let saved = serde_json::to_value(&graph).unwrap();
    assert_eq!(
        saved["nodes"][3]["kind"],
        json!({"type":"output","color":"base","normal":"tilt"})
    );
    let reread: MaterialGraph = serde_json::from_value(saved).unwrap();
    assert_eq!(reread, graph);
    let bytes = br#"{"nodes":[{"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},{"id":"output","position":[250.0,0.0],"kind":{"type":"output","color":"base","metallic":"base","opacity":"base"}}]}"#;
    let old: MaterialGraph = serde_json::from_slice(bytes).unwrap();
    assert_eq!(serde_json::to_vec(&old).unwrap(), bytes);
}
