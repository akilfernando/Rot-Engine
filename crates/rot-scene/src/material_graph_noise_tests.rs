//! Gradient Noise and Voronoi: what they emit, what they refuse and how
//! they save.
use super::*;
use serde_json::json;

/// A graph whose Output Roughness is the node `node`, with the sources `u`
/// (UV U), `half` (0.5) and `tint` (a Color).
fn roughness_from(kind: serde_json::Value) -> MaterialGraph {
    serde_json::from_value(json!({"nodes": [
        {"id":"u","position":[0,0],"kind":{"type":"uv_u"}},
        {"id":"half","position":[0,80],"kind":{"type":"float","value":0.5}},
        {"id":"tint","position":[0,160],"kind":{"type":"color","value":[0.2,0.6,1.0]}},
        {"id":"white","position":[0,240],"kind":{"type":"color","value":[1.0,1.0,1.0]}},
        {"id":"node","position":[200,0],"kind":kind},
        {"id":"out","position":[600,0],"kind":{"type":"output","color":"white","roughness":"node"}}
    ]}))
    .unwrap()
}

/// The `let` lines of `function` in `source`, without `let `.
fn lets(source: &str, function: &str) -> Vec<String> {
    let start = source
        .find(&format!("fn {function}("))
        .unwrap_or_else(|| panic!("no {function} in {source}"));
    let end = source[start..].find("\n}\n").unwrap() + start;
    source[start..end]
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("let "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn material_graph_noise_nodes_emit_the_builtins_at_the_mesh_uv_or_their_inputs() {
    for (kind, expected) in [
        (
            json!({"type":"gradient_noise","scale":8.0}),
            vec![
                "graph_node_0: f32 = gradient_noise(uv * 8.0);",
                "graph_node_1: f32 = graph_node_0;",
            ],
        ),
        (
            json!({"type":"voronoi","scale":2.5}),
            vec![
                "graph_node_0: f32 = cell_noise(uv * 2.5);",
                "graph_node_1: f32 = graph_node_0;",
            ],
        ),
        // A connected U keeps the mesh V, and the other way round.
        (
            json!({"type":"gradient_noise","u":"half","scale":4.0}),
            vec![
                "graph_node_0: f32 = 0.5;",
                "graph_node_1: f32 = gradient_noise(vec2<f32>(graph_node_0, uv.y) * 4.0);",
                "graph_node_2: f32 = graph_node_1;",
            ],
        ),
        (
            json!({"type":"voronoi","v":"u","scale":-3.0}),
            vec![
                "graph_node_0: f32 = uv.x;",
                "graph_node_1: f32 = cell_noise(vec2<f32>(uv.x, graph_node_0) * -3.0);",
                "graph_node_2: f32 = graph_node_1;",
            ],
        ),
    ] {
        let source = roughness_from(kind.clone())
            .emit_wgsl()
            .unwrap_or_else(|error| panic!("{kind}: {error}"));
        assert_eq!(lets(&source, "roughness"), expected, "{kind}");
    }
}

#[test]
fn material_graph_noise_nodes_check_scale_types_and_parameter_names() {
    // Scale must be finite, named by node.
    for scale in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        for kind in [
            MaterialNodeKind::GradientNoise {
                u: None,
                v: None,
                scale,
            },
            MaterialNodeKind::Voronoi {
                u: None,
                v: None,
                scale,
            },
        ] {
            let mut graph = roughness_from(json!({"type":"voronoi"}));
            graph.nodes[4].kind = kind;
            let error = graph.emit_wgsl().unwrap_err();
            assert_eq!(error.node.as_deref(), Some("node"), "{scale}");
            assert_eq!(error.message, "Scale must be finite.");
        }
    }
    // U and V take a Float; the output is a Float.
    let error = roughness_from(json!({"type":"gradient_noise","v":"tint"}))
        .emit_wgsl()
        .unwrap_err();
    assert_eq!(error.port, Some(MaterialPort::V));
    assert!(error.message.contains("needs a Float"), "{error}");
    let mut colour = roughness_from(json!({"type":"voronoi"}));
    colour.nodes[5]
        .kind
        .set_input(MaterialPort::Color, Some("node".into()));
    assert!(colour.emit_wgsl().is_err());
    // A parameter cannot shadow the noise builtins.
    for name in ["gradient_noise", "cell_noise"] {
        let graph = roughness_from(json!({"type":"float","value":1.0,"parameter":name}));
        assert!(graph.emit_wgsl().is_err(), "{name}");
    }
}

#[test]
fn material_graph_noise_runs_in_vertex_offset_and_round_trips() {
    // Noise is arithmetic on the point, so Vertex Offset may use it.
    let graph: MaterialGraph = serde_json::from_value(json!({"nodes": [
        {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
        {"id":"hills","position":[0,100],"kind":{"type":"gradient_noise"}},
        {"id":"still","position":[0,200],"kind":{"type":"color","value":[0.0,0.0,0.0]}},
        {"id":"up","position":[0,300],"kind":{"type":"color","value":[0.0,0.1,0.0]}},
        {"id":"lift","position":[200,200],"kind":{"type":"mix","a":"still","b":"up","weight":"hills"}},
        {"id":"out","position":[400,0],"kind":{"type":"output","color":"base","vertex_offset":"lift"}}
    ]}))
    .unwrap();
    let source = graph.emit_wgsl().unwrap();
    assert!(
        lets(&source, "vertex_offset")
            .iter()
            .any(|line| line.ends_with(": f32 = gradient_noise(uv * 8.0);")),
        "{source}"
    );
    // Scale defaults to 8 when a file leaves it out, and saves as written.
    assert_eq!(
        graph.nodes[1].kind,
        MaterialNodeKind::GradientNoise {
            u: None,
            v: None,
            scale: DEFAULT_NOISE_SCALE
        }
    );
    let saved = serde_json::to_value(&graph).unwrap();
    assert_eq!(
        saved["nodes"][1]["kind"],
        json!({"type":"gradient_noise","scale":8.0})
    );
    let wired = json!({"type":"voronoi","u":"a","v":"b","scale":3.0});
    let kind: MaterialNodeKind = serde_json::from_value(wired.clone()).unwrap();
    assert_eq!(serde_json::to_value(&kind).unwrap(), wired);
    assert_eq!(kind.input(MaterialPort::U), Some("a"));
    assert!(kind.input_is_optional(MaterialPort::U) && kind.input_is_optional(MaterialPort::V));
    assert!(serde_json::from_value::<MaterialNodeKind>(
        json!({"type":"voronoi","scale":3.0,"seed":1})
    )
    .is_err());
}
