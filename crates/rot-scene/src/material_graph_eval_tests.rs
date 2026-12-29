use super::*;
use crate::{MaterialNode, MaterialPort};
use serde_json::json;

/// Sources every case reads: U 0.25 (`u`), V 0.75 (`v`), 0.5 (`half`),
/// -1.5 (`neg`), 0 (`zero`), a colour (`tint`), a colour with a 0 and a
/// negative channel (`dark`), Time, World X/Y/Z and Base Color.
fn sources() -> Vec<serde_json::Value> {
    vec![
        json!({"id":"u","position":[0,0],"kind":{"type":"uv_u"}}),
        json!({"id":"v","position":[0,0],"kind":{"type":"uv_v"}}),
        json!({"id":"half","position":[0,0],"kind":{"type":"float","value":0.5}}),
        json!({"id":"neg","position":[0,0],"kind":{"type":"float","value":-1.5}}),
        json!({"id":"zero","position":[0,0],"kind":{"type":"float","value":0.0}}),
        json!({"id":"tint","position":[0,0],"kind":{"type":"color","value":[0.2,0.6,1.0]}}),
        json!({"id":"dark","position":[0,0],"kind":{"type":"color","value":[0.5,0.0,-2.0]}}),
        json!({"id":"time","position":[0,0],"kind":{"type":"time"}}),
        json!({"id":"wx","position":[0,0],"kind":{"type":"world_x"}}),
        json!({"id":"wy","position":[0,0],"kind":{"type":"world_y"}}),
        json!({"id":"wz","position":[0,0],"kind":{"type":"world_z"}}),
        json!({"id":"base","position":[0,0],"kind":{"type":"base_color"}}),
    ]
}

fn graph(extra: serde_json::Value) -> MaterialGraph {
    let mut nodes = sources();
    nodes.extend(extra.as_array().unwrap().iter().cloned());
    serde_json::from_value(json!({ "nodes": nodes })).unwrap()
}

const AT: MaterialPoint = MaterialPoint {
    uv: [0.25, 0.75],
    world: [1.5, -2.0, 3.25],
    time: 0.125,
    facing: 0.6,
};

/// Reads texture A as (u, v, 0.25, 0.5) and texture B as its inverse, so a
/// wrong slot or coordinate shows.
fn sample(slot: MaterialTextureSlot, [u, v]: [f32; 2]) -> [f32; 4] {
    match slot {
        MaterialTextureSlot::A => [u, v, 0.25, 0.5],
        MaterialTextureSlot::B => [1.0 - u, 1.0 - v, 0.75, 0.5],
    }
}

fn value_of(graph: &MaterialGraph, id: &str) -> MaterialValue {
    let parameters = BTreeMap::from([("speed".to_owned(), [3.0, 0.0, 0.0, 0.0])]);
    let inputs = MaterialInputs {
        base: [0.9, 0.4, 0.1],
        parameters: &parameters,
        switches: &BTreeMap::new(),
        shared: None,
        sample: &sample,
    };
    let index = graph.nodes.iter().position(|node| node.id == id).unwrap();
    let evaluator = graph
        .node_evaluator(index)
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    evaluator.evaluate(&AT, &inputs, &mut Vec::new())
}

fn close(actual: MaterialValue, expected: MaterialValue) -> bool {
    let (a, e) = (actual.channels(), expected.channels());
    std::mem::discriminant(&actual) == std::mem::discriminant(&expected)
        && a.iter().zip(e).all(|(a, e)| (a - e).abs() <= 1e-6)
}

#[test]
fn material_graph_preview_evaluates_every_node_kind_as_its_wgsl_formula() {
    use MaterialValue::{Color, Float};
    let smooth = |x: f32, e0: f32, e1: f32| {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // (node, expected value at AT), one per node kind, with Float and
    // Color inputs for the generic maths kinds.
    let cases = [
        (json!({"type":"uv_u"}), Float(0.25)),
        (json!({"type":"uv_v"}), Float(0.75)),
        (json!({"type":"world_x"}), Float(1.5)),
        (json!({"type":"world_y"}), Float(-2.0)),
        (json!({"type":"world_z"}), Float(3.25)),
        (json!({"type":"time"}), Float(0.125)),
        // pow(1 - facing, power): the default, a wired power, and a wired
        // power at or below 0.001 read as 0.001.
        (json!({"type":"fresnel"}), Float(0.4_f32.powf(5.0))),
        (
            json!({"type":"fresnel","power":"half","default_power":2.0}),
            Float(0.4_f32.powf(0.5)),
        ),
        (
            json!({"type":"fresnel","power":"neg"}),
            Float(0.4_f32.powf(0.001)),
        ),
        (json!({"type":"float","value":2.5}), Float(2.5)),
        // An exposed Float reads the material's value for its name.
        (
            json!({"type":"float","value":2.5,"parameter":"speed"}),
            Float(3.0),
        ),
        (
            json!({"type":"float","value":2.5,"parameter":"unset"}),
            Float(2.5),
        ),
        (
            json!({"type":"color","value":[0.1,0.2,0.3]}),
            Color([0.1, 0.2, 0.3]),
        ),
        (json!({"type":"base_color"}), Color([0.9, 0.4, 0.1])),
        (json!({"type":"add","a":"u","b":"half"}), Float(0.75)),
        (
            json!({"type":"add","a":"tint","b":"dark"}),
            Color([0.7, 0.6, -1.0]),
        ),
        (json!({"type":"subtract","a":"u","b":"half"}), Float(-0.25)),
        (
            json!({"type":"subtract","a":"tint","b":"dark"}),
            Color([-0.3, 0.6, 3.0]),
        ),
        (json!({"type":"multiply","a":"u","b":"neg"}), Float(-0.375)),
        (
            json!({"type":"multiply","a":"tint","b":"dark"}),
            Color([0.1, 0.0, -2.0]),
        ),
        // Where B is 0 the result is 0, channel by channel.
        (json!({"type":"divide","a":"u","b":"half"}), Float(0.5)),
        (json!({"type":"divide","a":"u","b":"zero"}), Float(0.0)),
        (
            json!({"type":"divide","a":"tint","b":"dark"}),
            Color([0.4, 0.0, -0.5]),
        ),
        (json!({"type":"one_minus","value":"u"}), Float(0.75)),
        (
            json!({"type":"one_minus","value":"tint"}),
            Color([0.8, 0.4, 0.0]),
        ),
        // x - floor(x): fract(-1.5) is 0.5, not -0.5.
        (json!({"type":"fract","value":"neg"}), Float(0.5)),
        (
            json!({"type":"sine","value":"u"}),
            Float((0.25_f32 * 6.283_185_5).sin()),
        ),
        (
            json!({"type":"power","value":"v","exponent":2.0}),
            Float(0.5625),
        ),
        (
            json!({"type":"power","value":"neg","exponent":2.0}),
            Float(0.0),
        ),
        (
            json!({"type":"clamp","value":"v","min":0.0,"max":0.5}),
            Float(0.5),
        ),
        (
            json!({"type":"clamp","value":"dark","min":-1.0,"max":0.25}),
            Color([0.25, 0.0, -1.0]),
        ),
        // step(edge, value) is 1 where value >= edge.
        (json!({"type":"step","edge":"half","value":"u"}), Float(0.0)),
        (json!({"type":"step","edge":"half","value":"v"}), Float(1.0)),
        (
            json!({"type":"step","edge":"half","value":"half"}),
            Float(1.0),
        ),
        (
            json!({"type":"smoothstep","value":"u","edge0":0.2,"edge1":0.8}),
            Float(smooth(0.25, 0.2, 0.8)),
        ),
        // Reversed edges fade out.
        (
            json!({"type":"smoothstep","value":"u","edge0":0.8,"edge1":0.2}),
            Float(smooth(0.25, 0.8, 0.2)),
        ),
        (
            json!({"type":"mix","a":"tint","b":"dark","weight":"v"}),
            Color([0.425, 0.15, -1.25]),
        ),
        // An unconnected U or V reads the point's UV.
        (
            json!({"type":"sample_texture","slot":"a","channel":"color"}),
            Color([0.25, 0.75, 0.25]),
        ),
        (
            json!({"type":"sample_texture","slot":"b","channel":"r","u":"half"}),
            Float(0.5),
        ),
        (
            json!({"type":"sample_texture","slot":"a","channel":"g","v":"half"}),
            Float(0.5),
        ),
        (
            json!({"type":"sample_texture","slot":"b","channel":"b"}),
            Float(0.75),
        ),
        (
            json!({"type":"sample_texture","slot":"a","channel":"a"}),
            Float(0.5),
        ),
        // The engine's noise at (U, V) times Scale, the mesh UV where a
        // coordinate is unconnected.
        (
            json!({"type":"gradient_noise","scale":8.0}),
            Float(crate::material_noise::gradient_noise([2.0, 6.0])),
        ),
        (
            json!({"type":"gradient_noise","u":"neg","scale":3.0}),
            Float(crate::material_noise::gradient_noise([-4.5, 2.25])),
        ),
        (
            json!({"type":"voronoi","scale":5.0}),
            Float(crate::material_noise::cell_noise([1.25, 3.75])),
        ),
        (
            json!({"type":"voronoi","v":"half","scale":-2.0}),
            Float(crate::material_noise::cell_noise([-0.5, -1.0])),
        ),
        // The slopes of Height one step along +U and +V times Strength, as
        // a normal stored 0 to 1; on the preview square +V runs down World Y.
        (
            json!({"type":"normal_from_height","height":"u","strength":"half"}),
            Color(stored([-0.5, 0.0, 1.0])),
        ),
        (
            json!({"type":"normal_from_height","height":"wy","default_strength":2.0}),
            Color(stored([0.0, -2.0, 1.0])),
        ),
    ];
    let mut kinds = std::collections::HashSet::new();
    for (kind, expected) in cases {
        let graph = graph(json!([{"id":"node","position":[0,0],"kind":kind}]));
        let node = graph.nodes.last().unwrap();
        kinds.insert(std::mem::discriminant(&node.kind));
        let actual = value_of(&graph, "node");
        assert!(
            close(actual, expected),
            "{kind}: {actual:?}, expected {expected:?}"
        );
    }
    // Every kind but Output has a case.
    assert_eq!(kinds.len(), 26);
}

/// A tangent-space normal stored 0 to 1 per axis.
fn stored(normal: [f32; 3]) -> [f32; 3] {
    let length = normal.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
    normal.map(|axis| axis / length * 0.5 + 0.5)
}

#[test]
fn material_graph_preview_ignores_errors_outside_the_nodes_chain() {
    let mut graph = graph(json!([
        {"id":"sum","position":[0,0],"kind":{"type":"add","a":"u","b":"half"}},
        // A cycle, a type error and a node missing its input, none upstream
        // of `sum`, and no Output at all.
        {"id":"first","position":[0,0],"kind":{"type":"fract","value":"second"}},
        {"id":"second","position":[0,0],"kind":{"type":"fract","value":"first"}},
        {"id":"wrong","position":[0,0],"kind":{"type":"sine","value":"tint"}},
        {"id":"open","position":[0,0],"kind":{"type":"one_minus"}},
    ]));
    assert!(graph.emit_wgsl().is_err());
    assert!(close(value_of(&graph, "sum"), MaterialValue::Float(0.75)));
    // Once the chain reaches the cycle, it is reported where it closes.
    graph.nodes.push(MaterialNode {
        id: "late".into(),
        position: [0.0; 2],
        kind: MaterialNodeKind::OneMinus {
            value: Some("first".into()),
        },
    });
    let index = graph.nodes.len() - 1;
    let error = graph.node_evaluator(index).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("second"));
    assert_eq!(error.port, Some(MaterialPort::Value));
    assert!(error.message.contains("makes a cycle"), "{error}");
    // A type error upstream names its node and port.
    let index = graph
        .nodes
        .iter()
        .position(|node| node.id == "wrong")
        .unwrap();
    let error = graph.node_evaluator(index).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("wrong"));
    assert_eq!(error.port, Some(MaterialPort::Value));
    // A bad setting upstream is reported as Apply reports it.
    let mut bad = graph.clone();
    let half = bad.nodes.iter_mut().find(|node| node.id == "half").unwrap();
    half.kind = MaterialNodeKind::Clamp {
        value: Some("u".into()),
        min: 1.0,
        max: 0.0,
    };
    let sum = bad.nodes.iter().position(|node| node.id == "sum").unwrap();
    let error = bad.node_evaluator(sum).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("half"));
    assert_eq!(error.message, "Min must not be above Max.");
}

#[test]
fn material_graph_preview_names_a_missing_input_and_refuses_output() {
    let graph = graph(json!([
        {"id":"open","position":[0,0],"kind":{"type":"one_minus"}},
        {"id":"scaled","position":[0,0],"kind":{"type":"multiply","a":"open","b":"half"}},
        {"id":"gone","position":[0,0],"kind":{"type":"fract","value":"missing"}},
        {"id":"out","position":[0,0],"kind":{"type":"output","color":"tint"}},
    ]));
    let at = |id: &str| graph.nodes.iter().position(|node| node.id == id).unwrap();
    let error = graph.node_evaluator(at("scaled")).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("open"));
    assert_eq!(error.port, Some(MaterialPort::Value));
    assert_eq!(
        error.to_string(),
        "Node \"open\" / Value: Connect a Float or Color input."
    );
    let error = graph.node_evaluator(at("gone")).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("gone"));
    assert!(error.message.contains("\"missing\" is missing"), "{error}");
    let error = graph.node_evaluator(at("out")).err().unwrap();
    assert_eq!(error.node.as_deref(), Some("out"));
    assert_eq!(error.message, "Output has no value of its own.");
    // An optional input left open is not an error: Fresnel's Power, and
    // Sample Texture's U and V.
    for kind in [
        json!({"type":"fresnel"}),
        json!({"type":"sample_texture","slot":"a","channel":"r"}),
    ] {
        let graph = graph_with(kind);
        assert!(graph.node_evaluator(graph.nodes.len() - 1).is_ok());
    }
}

fn graph_with(kind: serde_json::Value) -> MaterialGraph {
    graph(json!([{"id":"node","position":[0,0],"kind":kind}]))
}

#[test]
fn material_graph_preview_reports_time_and_the_textures_it_reads() {
    let graph = graph(json!([
        {"id":"scroll","position":[0,0],"kind":{"type":"add","a":"u","b":"time"}},
        {"id":"a","position":[0,0],"kind":{"type":"sample_texture","slot":"a","channel":"r","u":"scroll"}},
        {"id":"b","position":[0,0],"kind":{"type":"sample_texture","slot":"b","channel":"r"}},
        {"id":"both","position":[0,0],"kind":{"type":"multiply","a":"a","b":"b"}},
        {"id":"still","position":[0,0],"kind":{"type":"multiply","a":"u","b":"half"}},
    ]));
    let report = |id: &str| {
        let index = graph.nodes.iter().position(|node| node.id == id).unwrap();
        let evaluator = graph.node_evaluator(index).unwrap();
        (evaluator.uses_time(), evaluator.textures())
    };
    assert_eq!(report("scroll"), (true, [false, false]));
    assert_eq!(report("a"), (true, [true, false]));
    assert_eq!(report("b"), (false, [false, true]));
    assert_eq!(report("both"), (true, [true, true]));
    assert_eq!(report("still"), (false, [false, false]));
}

#[test]
fn material_graph_preview_swatch_covers_uv_world_and_a_sphere_with_its_range() {
    let parameters = BTreeMap::new();
    let inputs = MaterialInputs {
        base: [1.0; 3],
        parameters: &parameters,
        switches: &BTreeMap::new(),
        shared: None,
        sample: &sample,
    };
    let swatch = |kind: serde_json::Value| {
        let graph = graph_with(kind);
        graph
            .node_evaluator(graph.nodes.len() - 1)
            .unwrap()
            .swatch(4, 0.0, &inputs)
    };
    let float = |value: MaterialValue| value.channels()[0];
    // V is 0 at the top row, as a texture's first row is on the surface.
    let v = swatch(json!({"type":"uv_v"}));
    assert_eq!(float(v.values[0]), 0.125);
    assert_eq!(float(v.values[12]), 0.875);
    assert_eq!((float(v.min), float(v.max)), (0.125, 0.875));
    let u = swatch(json!({"type":"uv_u"}));
    assert_eq!(float(u.values[3]), 0.875);
    // World Y is up: 0.5 m at the top edge, -0.5 m at the bottom.
    let y = swatch(json!({"type":"world_y"}));
    assert_eq!((float(y.values[0]), float(y.values[12])), (0.375, -0.375));
    let x = swatch(json!({"type":"world_x"}));
    assert_eq!((float(x.min), float(x.max)), (-0.375, 0.375));
    // Fresnel is low at the sphere's centre and 1 outside it.
    let fresnel = swatch(json!({"type":"fresnel"}));
    assert_eq!(float(fresnel.values[0]), 1.0);
    assert!(float(fresnel.values[5]) < 0.01, "{:?}", fresnel.values[5]);
    // A Color reports each channel's range.
    let colour = swatch(json!({"type":"sample_texture","slot":"a","channel":"color"}));
    assert_eq!(colour.value_type, MaterialValueType::Color);
    assert_eq!(colour.min, MaterialValue::Color([0.125, 0.125, 0.25]));
    assert_eq!(colour.max, MaterialValue::Color([0.875, 0.875, 0.25]));
}

/// `cargo test --release -p rot-scene -- --ignored --nocapture material_graph_preview_bench`
#[test]
#[ignore = "benchmark; run in release"]
fn material_graph_preview_bench_128_node_chain_at_64_pixels() {
    let mut nodes = vec![
        json!({"id":"n0","position":[0,0],"kind":{"type":"uv_u"}}),
        json!({"id":"n1","position":[0,0],"kind":{"type":"float","value":0.01}}),
    ];
    // Alternate the operators so no stretch folds to a constant.
    for index in 2..crate::MAX_MATERIAL_GRAPH_NODES {
        let previous = format!("n{}", index - 1);
        let kind = match index % 4 {
            0 => json!({"type":"add","a":previous,"b":"n1"}),
            1 => json!({"type":"multiply","a":previous,"b":"n0"}),
            2 => json!({"type":"fract","value":previous}),
            _ => json!({"type":"smoothstep","value":previous,"edge0":0.1,"edge1":0.9}),
        };
        nodes.push(json!({"id":format!("n{index}"),"position":[0,0],"kind":kind}));
    }
    let graph: MaterialGraph = serde_json::from_value(json!({ "nodes": nodes })).unwrap();
    assert_eq!(graph.nodes.len(), crate::MAX_MATERIAL_GRAPH_NODES);
    let parameters = BTreeMap::new();
    let inputs = MaterialInputs {
        base: [1.0; 3],
        parameters: &parameters,
        switches: &BTreeMap::new(),
        shared: None,
        sample: &sample,
    };
    let last = graph.nodes.len() - 1;
    let runs = 50;
    let mut times = Vec::with_capacity(runs);
    for _ in 0..runs {
        let started = std::time::Instant::now();
        let swatch = graph.node_evaluator(last).unwrap().swatch(64, 0.0, &inputs);
        times.push(started.elapsed());
        std::hint::black_box(swatch);
    }
    times.sort();
    eprintln!(
        "material graph preview: 128-node chain at 64x64, median {:.3} ms, max {:.3} ms over {runs} runs",
        times[runs / 2].as_secs_f64() * 1e3,
        times[runs - 1].as_secs_f64() * 1e3
    );
}
