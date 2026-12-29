//! Normal From Height: the stepped copies it emits, its CPU value against
//! the analytic normal of a ramp, and where it is refused.
use super::*;
use serde_json::json;

/// A graph whose Output Normal is Normal From Height "bump" over the Float
/// node "h", with the sources `u` (UV U), `v` (UV V), `wx` and `wy` (World
/// X and Y), `time`, `half` (0.5) and `two` (2).
fn bumps(height: serde_json::Value, bump: serde_json::Value) -> MaterialGraph {
    let mut nodes = vec![
        json!({"id":"base","position":[0,0],"kind":{"type":"base_color"}}),
        json!({"id":"u","position":[0,0],"kind":{"type":"uv_u"}}),
        json!({"id":"v","position":[0,0],"kind":{"type":"uv_v"}}),
        json!({"id":"wx","position":[0,0],"kind":{"type":"world_x"}}),
        json!({"id":"wy","position":[0,0],"kind":{"type":"world_y"}}),
        json!({"id":"time","position":[0,0],"kind":{"type":"time"}}),
        json!({"id":"half","position":[0,0],"kind":{"type":"float","value":0.5}}),
        json!({"id":"two","position":[0,0],"kind":{"type":"float","value":2.0}}),
    ];
    nodes.push(json!({"id":"h","position":[200,0],"kind":height}));
    nodes.push(json!({"id":"bump","position":[400,0],"kind":bump}));
    nodes.push(json!({"id":"out","position":[600,0],"kind":{"type":"output","color":"base","normal":"bump"}}));
    serde_json::from_value(json!({ "nodes": nodes })).unwrap()
}

fn bump() -> serde_json::Value {
    json!({"type":"normal_from_height","height":"h"})
}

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
fn normal_from_height_emits_the_height_again_one_step_along_u_and_v() {
    let graph = bumps(json!({"type":"multiply","a":"u","b":"half"}), bump());
    let source = graph.emit_wgsl().unwrap();
    assert_eq!(
        lets(&source, "normal"),
        [
            "graph_node_0: f32 = uv.x;",
            "graph_node_1: f32 = 0.5;",
            "graph_node_2: f32 = graph_node_0 * graph_node_1;",
            "graph_node_3_u_uv: vec2<f32> = uv + vec2<f32>(0.0009765625, 0.0);",
            "graph_node_0_u3: f32 = graph_node_3_u_uv.x;",
            "graph_node_2_u3: f32 = graph_node_0_u3 * graph_node_1;",
            "graph_node_3_v_uv: vec2<f32> = uv + vec2<f32>(0.0, 0.0009765625);",
            "graph_node_0_v3: f32 = graph_node_3_v_uv.x;",
            "graph_node_2_v3: f32 = graph_node_0_v3 * graph_node_1;",
            "graph_node_3: vec3<f32> = normalize(vec3<f32>((graph_node_2 - graph_node_2_u3) * 1.0 * 1024.0, (graph_node_2_v3 - graph_node_2) * 1.0 * 1024.0, 1.0)) * 0.5 + vec3<f32>(0.5);",
            "graph_node_4: vec3<f32> = tangent_to_world(base, graph_node_3 * 2.0 - vec3<f32>(1.0));",
        ]
    );
    // World moves along the surface; Time and constants are read once; a
    // wired Strength is read at the point.
    let graph = bumps(
        json!({"type":"gradient_noise","u":"wx","v":"time","scale":3.0}),
        json!({"type":"normal_from_height","height":"h","strength":"two"}),
    );
    let source = graph.emit_wgsl().unwrap();
    assert_eq!(
        lets(&source, "normal"),
        [
            "graph_node_0: f32 = world.x;",
            "graph_node_1: f32 = time;",
            "graph_node_2: f32 = gradient_noise(vec2<f32>(graph_node_0, graph_node_1) * 3.0);",
            "graph_node_3: f32 = 2.0;",
            "graph_node_4_u_world: vec3<f32> = surface_point(world, vec2<f32>(0.0009765625, 0.0));",
            "graph_node_0_u4: f32 = graph_node_4_u_world.x;",
            "graph_node_2_u4: f32 = gradient_noise(vec2<f32>(graph_node_0_u4, graph_node_1) * 3.0);",
            "graph_node_4_v_world: vec3<f32> = surface_point(world, vec2<f32>(0.0, 0.0009765625));",
            "graph_node_0_v4: f32 = graph_node_4_v_world.x;",
            "graph_node_2_v4: f32 = gradient_noise(vec2<f32>(graph_node_0_v4, graph_node_1) * 3.0);",
            "graph_node_4: vec3<f32> = normalize(vec3<f32>((graph_node_2 - graph_node_2_u4) * graph_node_3 * 1024.0, (graph_node_2_v4 - graph_node_2) * graph_node_3 * 1024.0, 1.0)) * 0.5 + vec3<f32>(0.5);",
            "graph_node_5: vec3<f32> = tangent_to_world(base, graph_node_4 * 2.0 - vec3<f32>(1.0));",
        ]
    );
    // A Height that does not change with the point has no copies: flat.
    let source = bumps(json!({"type":"sine","value":"time"}), bump())
        .emit_wgsl()
        .unwrap();
    assert!(
        lets(&source, "normal").contains(&"graph_node_2: vec3<f32> = normalize(vec3<f32>((graph_node_1 - graph_node_1) * 1.0 * 1024.0, (graph_node_1 - graph_node_1) * 1.0 * 1024.0, 1.0)) * 0.5 + vec3<f32>(0.5);".to_owned()),
        "{source}"
    );
    // Its output is a Color, so it may also show as the surface's colour.
    let mut graph = bumps(json!({"type":"multiply","a":"v","b":"half"}), bump());
    graph
        .nodes
        .last_mut()
        .unwrap()
        .kind
        .set_input(MaterialPort::Color, Some("bump".into()));
    let source = graph.emit_wgsl().unwrap();
    assert!(lets(&source, "surface")
        .iter()
        .any(|line| line.contains("normalize(")));
}

/// Node "bump"'s value at `at`.
fn value_at(graph: &MaterialGraph, at: MaterialPoint) -> [f32; 3] {
    let parameters = BTreeMap::new();
    let sample = |_: MaterialTextureSlot, _: [f32; 2]| [1.0; 4];
    let inputs = MaterialInputs {
        base: [0.5; 3],
        parameters: &parameters,
        switches: &BTreeMap::new(),
        shared: None,
        sample: &sample,
    };
    let index = graph
        .nodes
        .iter()
        .position(|node| node.id == "bump")
        .unwrap();
    let evaluator = graph.node_evaluator(index).unwrap();
    let MaterialValue::Color(color) = evaluator.evaluate(&at, &inputs, &mut Vec::new()) else {
        panic!("Normal From Height gives a Color");
    };
    color
}

/// A tangent-space normal stored 0 to 1 per axis.
fn stored(normal: [f32; 3]) -> [f32; 3] {
    let length = normal.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
    normal.map(|axis| axis / length * 0.5 + 0.5)
}

#[test]
fn normal_from_height_of_a_ramp_is_the_ramps_analytic_normal() {
    let at = MaterialPoint {
        uv: [0.3, 0.6],
        world: [-0.2, 0.15, 0.0],
        time: 0.5,
        facing: 1.0,
    };
    // Height = a * U leans the normal toward -U by a; Height rising with V
    // (down the texture) leans it toward the texture's top, +Y; on the
    // preview square World X runs with U and World Y against V.
    for (height, bump, normal) in [
        (
            json!({"type":"multiply","a":"u","b":"half"}),
            bump(),
            [-0.5, 0.0, 1.0],
        ),
        (
            json!({"type":"multiply","a":"v","b":"half"}),
            bump(),
            [0.0, 0.5, 1.0],
        ),
        (
            json!({"type":"multiply","a":"wx","b":"two"}),
            bump(),
            [-2.0, 0.0, 1.0],
        ),
        (
            json!({"type":"multiply","a":"wy","b":"half"}),
            bump(),
            [0.0, -0.5, 1.0],
        ),
        // Strength scales the slopes, wired or not; 0 is flat.
        (
            json!({"type":"multiply","a":"u","b":"half"}),
            json!({"type":"normal_from_height","height":"h","default_strength":2.0}),
            [-1.0, 0.0, 1.0],
        ),
        (
            json!({"type":"add","a":"u","b":"v"}),
            json!({"type":"normal_from_height","height":"h","strength":"half"}),
            [-0.5, 0.5, 1.0],
        ),
        (
            json!({"type":"multiply","a":"u","b":"two"}),
            json!({"type":"normal_from_height","height":"h","default_strength":0.0}),
            [0.0, 0.0, 1.0],
        ),
        // Read once at the point: no slope.
        (
            json!({"type":"sine","value":"time"}),
            bump(),
            [0.0, 0.0, 1.0],
        ),
    ] {
        let graph = bumps(height.clone(), bump.clone());
        graph.emit_wgsl().unwrap();
        let actual = value_at(&graph, at);
        let expected = stored(normal);
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, e)| (a - e).abs() <= 1e-4),
            "{height} {bump}: {actual:?}, expected {expected:?}"
        );
    }
    // A curve: Height = U² has slope 2U, read one step ahead.
    let graph = bumps(json!({"type":"multiply","a":"u","b":"u"}), bump());
    let actual = value_at(&graph, at);
    let slope = 2.0 * at.uv[0] + HEIGHT_STEP;
    let expected = stored([-slope, 0.0, 1.0]);
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() <= 1e-4),
        "{actual:?} {expected:?}"
    );
}

#[test]
fn normal_from_height_is_refused_in_vertex_offset_and_inside_another() {
    // Vertex Offset runs on vertices, with no surface to step along.
    let mut graph = bumps(json!({"type":"multiply","a":"u","b":"half"}), bump());
    graph
        .nodes
        .last_mut()
        .unwrap()
        .kind
        .set_input(MaterialPort::VertexOffset, Some("bump".into()));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("bump"));
    assert!(
        error
            .message
            .starts_with("Vertex Offset cannot use a Normal From Height node"),
        "{error}"
    );
    // Another Normal From Height in its Height: named, before the types.
    let mut graph = bumps(json!({"type":"multiply","a":"u","b":"half"}), bump());
    graph.nodes.push(MaterialNode {
        id: "outer".into(),
        position: [0.0; 2],
        kind: MaterialNodeKind::NormalFromHeight {
            height: Some("bump".into()),
            strength: None,
            default_strength: 1.0,
        },
    });
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("outer"));
    assert_eq!(error.port, Some(MaterialPort::Height));
    assert_eq!(
        error.to_string(),
        "Node \"outer\" / Height: Height cannot use another Normal From Height (\"bump\")."
    );
    // Node Preview refuses it the same way.
    let outer = graph.nodes.len() - 1;
    let error = graph.node_evaluator(outer).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("outer"));
    // Through a node between them too.
    let mut graph = bumps(json!({"type":"multiply","a":"u","b":"half"}), bump());
    let more: Vec<MaterialNode> = serde_json::from_value(json!([
        {"id":"between","position":[0,0],"kind":{"type":"one_minus","value":"bump"}},
        {"id":"outer","position":[0,0],"kind":{"type":"normal_from_height","height":"between"}}
    ]))
    .unwrap();
    graph.nodes.extend(more);
    assert_eq!(
        graph.emit_wgsl().unwrap_err().node.as_deref(),
        Some("outer")
    );
    // Height is required; Default Strength must be finite.
    let error = bumps(
        json!({"type":"multiply","a":"u","b":"half"}),
        json!({"type":"normal_from_height"}),
    )
    .emit_wgsl()
    .unwrap_err();
    assert_eq!(error.port, Some(MaterialPort::Height));
    assert!(error.message.contains("Connect a Float"), "{error}");
    for strength in [f32::NAN, f32::INFINITY] {
        let mut graph = bumps(json!({"type":"multiply","a":"u","b":"half"}), bump());
        let index = graph.nodes.len() - 2;
        graph.nodes[index].kind = MaterialNodeKind::NormalFromHeight {
            height: Some("h".into()),
            strength: None,
            default_strength: strength,
        };
        assert_eq!(
            graph.emit_wgsl().unwrap_err().message,
            "Default Strength must be finite."
        );
    }
    // A parameter cannot shadow what the node emits.
    for name in ["surface_point", "normalize"] {
        let mut graph = bumps(json!({"type":"multiply","a":"u","b":"p"}), bump());
        graph.nodes.push(MaterialNode {
            id: "p".into(),
            position: [0.0; 2],
            kind: MaterialNodeKind::Float {
                value: 1.0,
                parameter: Some(name.into()),
            },
        });
        assert!(graph.emit_wgsl().is_err(), "{name}");
    }
}

#[test]
fn normal_from_height_in_a_function_steps_the_nodes_feeding_its_input() {
    let body: crate::MaterialFunction = serde_json::from_value(json!({
        "inputs": [{"name": "Height", "type": "float"}],
        "nodes": [
            {"id":"h","position":[0,0],"kind":{"type":"function_input","name":"Height","value_type":"float"}},
            {"id":"bump","position":[200,0],"kind":{"type":"normal_from_height","height":"h","default_strength":2.0}}
        ],
        "output": {"type":"color","source":"bump"}
    }))
    .unwrap();
    let file = crate::LoadedMaterialFunction::read(body.to_json().as_bytes()).unwrap();
    let mut graph = bumps(json!({"type":"multiply","a":"u","b":"half"}), bump());
    let index = graph.nodes.len() - 2;
    graph.nodes[index] = MaterialNode {
        id: "bump".into(),
        position: [400.0, 0.0],
        kind: MaterialNodeKind::Function {
            function: "matfn-bump".into(),
            inputs: [("Height".to_owned(), "h".to_owned())].into(),
            digest: file.digest,
            body: file.body,
        },
    };
    let source = graph.emit_wgsl().unwrap();
    assert!(source.contains("_u_uv: vec2<f32> = uv + "), "{source}");
    let at = MaterialPoint {
        uv: [0.3, 0.6],
        world: [0.0; 3],
        time: 0.0,
        facing: 1.0,
    };
    // Node Preview of the Function node reads the expanded graph.
    let parameters = BTreeMap::new();
    let sample = |_: MaterialTextureSlot, _: [f32; 2]| [1.0; 4];
    let inputs = MaterialInputs {
        base: [0.5; 3],
        parameters: &parameters,
        switches: &BTreeMap::new(),
        shared: None,
        sample: &sample,
    };
    let expanded = graph.expanded().unwrap();
    let evaluator = expanded.node_evaluator(index).unwrap();
    let MaterialValue::Color(actual) = evaluator.evaluate(&at, &inputs, &mut Vec::new()) else {
        panic!("the function gives a Color");
    };
    let expected = stored([-1.0, 0.0, 1.0]);
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() <= 1e-4),
        "{actual:?} {expected:?}"
    );
}

#[test]
fn normal_from_height_round_trips() {
    let kind =
        json!({"type":"normal_from_height","height":"h","strength":"s","default_strength":1.5});
    let read: MaterialNodeKind = serde_json::from_value(kind.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), kind);
    assert_eq!(read.input(MaterialPort::Height), Some("h"));
    assert!(read.input_is_optional(MaterialPort::Strength));
    assert!(!read.input_is_optional(MaterialPort::Height));
    assert_eq!(read.output_type(), Some(MaterialValueType::Color));
    let bare: MaterialNodeKind =
        serde_json::from_value(json!({"type":"normal_from_height"})).unwrap();
    assert_eq!(
        bare,
        MaterialNodeKind::NormalFromHeight {
            height: None,
            strength: None,
            default_strength: DEFAULT_NORMAL_STRENGTH
        }
    );
}
