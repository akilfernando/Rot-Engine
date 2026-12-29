//! Shared Value and Switch nodes: the WGSL they emit, where the nodes of
//! each side of a Switch are written, their CPU values and refusals.
use super::*;
use crate::shader_values::{ShaderValue, ShaderValueKind, ShaderValues};
use serde_json::json;

fn graph(nodes: &[(&str, serde_json::Value)]) -> MaterialGraph {
    let nodes: Vec<_> = nodes
        .iter()
        .map(|(id, kind)| json!({"id":id,"position":[0,0],"kind":kind}))
        .collect();
    serde_json::from_value(json!({ "nodes": nodes })).unwrap()
}

fn switch(name: &str, on: &str, off: &str) -> serde_json::Value {
    json!({"type":"switch","name":name,"default":true,"on":on,"off":off})
}

fn texture(slot: &str) -> serde_json::Value {
    json!({"type":"sample_texture","slot":slot,"channel":"color"})
}

#[test]
fn a_switch_writes_what_one_side_reads_inside_that_side() {
    // `both` is read by both sides, `wet` only by On, `b` only by Off.
    let source = graph(&[
        ("both", json!({"type":"base_color"})),
        (
            "wet",
            json!({"type":"shared_value","name":"tint","value_type":"color"}),
        ),
        ("a", texture("a")),
        ("b", texture("b")),
        ("damp", json!({"type":"multiply","a":"a","b":"wet"})),
        ("on", json!({"type":"add","a":"damp","b":"both"})),
        ("off", json!({"type":"add","a":"b","b":"both"})),
        ("moss", switch("moss", "on", "off")),
        ("out", json!({"type":"output","color":"moss"})),
    ])
    .emit_wgsl()
    .unwrap();
    assert_eq!(
        source,
        "override moss: bool = true;
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    let graph_node_3: vec3<f32> = base;
    var graph_node_7: vec3<f32>;
    if moss {
    let graph_node_0: vec3<f32> = texture_a(uv).rgb;
    let graph_node_1: vec3<f32> = shared.tint;
    let graph_node_2: vec3<f32> = graph_node_0 * graph_node_1;
    let graph_node_4: vec3<f32> = graph_node_2 + graph_node_3;
    graph_node_7 = graph_node_4;
    } else {
    let graph_node_5: vec3<f32> = texture_b(uv).rgb;
    let graph_node_6: vec3<f32> = graph_node_5 + graph_node_3;
    graph_node_7 = graph_node_6;
    }
    let graph_node_8: vec3<f32> = graph_node_7;
    return graph_node_8;
}
"
    );
}

/// A Switch inside another's side stays there, and a node both read moves
/// out to where both can see it.
#[test]
fn nested_switches_keep_shared_nodes_in_view() {
    let source = graph(&[
        ("a", texture("a")),
        ("b", texture("b")),
        ("base", json!({"type":"base_color"})),
        ("mixed", json!({"type":"add","a":"a","b":"base"})),
        ("inner", switch("deep", "mixed", "a")),
        ("outer", switch("moss", "inner", "b")),
        ("out", json!({"type":"output","color":"outer"})),
    ])
    .emit_wgsl()
    .unwrap();
    let at = |text: &str| {
        source
            .find(text)
            .unwrap_or_else(|| panic!("{text}\n{source}"))
    };
    assert!(source.starts_with("override deep: bool = true;\noverride moss: bool = true;\n"));
    let order = [
        "if moss",
        "texture_a(uv)",
        "if deep",
        "= base;",
        "texture_b(uv)",
    ]
    .map(at);
    assert!(order.is_sorted(), "{source}");
    assert_eq!(source.matches("texture_a(uv)").count(), 1);
}

/// The stepped copies of a Height have the Switch too, and read what does
/// not change with the point from outside it.
#[test]
fn a_height_may_have_a_switch() {
    let source = graph(&[
        ("base", json!({"type":"base_color"})),
        ("u", json!({"type":"uv_u"})),
        ("v", json!({"type":"uv_v"})),
        ("half", json!({"type":"float","value":0.5})),
        ("low", json!({"type":"multiply","a":"u","b":"half"})),
        ("h", switch("ridges", "low", "v")),
        ("bump", json!({"type":"normal_from_height","height":"h"})),
        (
            "out",
            json!({"type":"output","color":"base","normal":"bump"}),
        ),
    ])
    .emit_wgsl()
    .unwrap();
    assert_eq!(source.matches("if ridges {").count(), 3, "{source}");
    let first = source.find("if ridges {").unwrap();
    assert!(source.find("= 0.5;").unwrap() < first, "{source}");
    for name in ["graph_node_4", "graph_node_4_u5", "graph_node_4_v5"] {
        assert!(source.contains(&format!("var {name}: f32;")), "{source}");
    }
}

#[test]
fn cpu_values_follow_the_material_and_the_project() {
    let graph = graph(&[
        (
            "wet",
            json!({"type":"shared_value","name":"wetness","value_type":"float"}),
        ),
        ("dry", json!({"type":"float","value":0.25})),
        ("which", switch("rain", "wet", "dry")),
    ]);
    let shared = ShaderValues::new(&[ShaderValue {
        name: "wetness".into(),
        kind: ShaderValueKind::Number,
        default: [0.75, 0.0, 0.0, 0.0],
    }]);
    let value = |shared: Option<&ShaderValues>, switches: &[(&str, bool)]| {
        let switches = switches
            .iter()
            .map(|(name, on)| ((*name).to_owned(), *on))
            .collect();
        let inputs = MaterialInputs {
            base: [0.5; 3],
            parameters: &BTreeMap::new(),
            switches: &switches,
            shared,
            sample: &|_, _| [1.0; 4],
        };
        graph.node_evaluator(2).unwrap().evaluate(
            &MaterialPoint::swatch(0, 0, 1, 0.0),
            &inputs,
            &mut Vec::new(),
        )
    };
    assert_eq!(value(Some(&shared), &[]), MaterialValue::Float(0.75));
    assert_eq!(
        value(Some(&shared), &[("rain", false)]),
        MaterialValue::Float(0.25)
    );
    assert_eq!(value(None, &[]), MaterialValue::Float(0.0));
}

#[test]
fn mistakes_name_the_node() {
    let base = ("base", json!({"type":"base_color"}));
    let out = |id: &str| ("out", json!({"type":"output","color":id}));
    let nodes = |kinds: Vec<(&str, serde_json::Value)>| graph(&kinds).emit_wgsl().unwrap_err();
    let mut off = switch("moss", "base", "base");
    off["default"] = json!(false);
    let same = nodes(vec![
        base.clone(),
        ("one", switch("moss", "base", "base")),
        ("two", off),
        ("sum", json!({"type":"add","a":"one","b":"two"})),
        out("sum"),
    ]);
    assert!(
        same.message.contains("Give both the same default"),
        "{same}"
    );
    let named = nodes(vec![
        (
            "paint",
            json!({"type":"color","value":[1,1,1],"parameter":"moss"}),
        ),
        ("one", switch("moss", "paint", "paint")),
        out("one"),
    ]);
    assert_eq!(named.node.as_deref(), Some("one"));
    let mut many = vec![base.clone()];
    let ids = ["s0", "s1", "s2", "s3", "s4"];
    for (index, id) in ids.into_iter().enumerate() {
        let from = if index == 0 { "base" } else { ids[index - 1] };
        many.push((id, switch(id, from, "base")));
    }
    many.push(out("s4"));
    let many = nodes(many);
    assert!(many.message.contains("at most 4 switches"), "{many}");
    for (kind, expected) in [
        (switch("two words", "base", "base"), "Name the switch"),
        (switch("surface", "base", "base"), "Name the switch"),
        (
            json!({"type":"shared_value","name":"","value_type":"color"}),
            "Choose a Shader Value",
        ),
        (
            json!({"type":"shared_value","name":"a; b","value_type":"color"}),
            "Choose a Shader Value",
        ),
        (
            json!({"type":"switch","name":"moss","default":true,"on":"base"}),
            "Connect a Float or Color input",
        ),
    ] {
        let error = nodes(vec![base.clone(), ("bad", kind), out("bad")]);
        assert_eq!(error.node.as_deref(), Some("bad"));
        assert!(error.message.contains(expected), "{error}");
    }
}
