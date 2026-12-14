use super::*;
use crate::component_scene::ComponentScene;
use serde_json::json;

/// The scrolling phase both Belt Crossing belts compute: U times 4 plus
/// time times the `Speed` input.
fn scroll() -> MaterialFunction {
    serde_json::from_value(json!({
        "inputs": [{"name": "Speed", "type": "float"}],
        "nodes": [
            {"id":"uv","position":[0,0],"kind":{"type":"uv_u"}},
            {"id":"bands","position":[0,100],"kind":{"type":"float","value":4.0}},
            {"id":"clock","position":[0,240],"kind":{"type":"time"}},
            {"id":"speed","position":[0,340],"kind":{"type":"function_input","name":"Speed","value_type":"float"}},
            {"id":"repeat","position":[210,0],"kind":{"type":"multiply","a":"uv","b":"bands"}},
            {"id":"scroll","position":[210,240],"kind":{"type":"multiply","a":"clock","b":"speed"}},
            {"id":"phase","position":[420,110],"kind":{"type":"add","a":"repeat","b":"scroll"}}
        ],
        "output": {"type":"float","source":"phase"}
    }))
    .unwrap()
}

fn loaded(function: &MaterialFunction) -> LoadedMaterialFunction {
    LoadedMaterialFunction::read(function.to_json().as_bytes()).unwrap()
}

fn function_node(id: &str, body: &MaterialFunction, inputs: &[(&str, &str)]) -> MaterialNode {
    let file = loaded(body);
    MaterialNode {
        id: id.into(),
        position: [210.0, 120.0],
        kind: MaterialNodeKind::Function {
            function: "matfn-scroll".into(),
            inputs: inputs
                .iter()
                .map(|&(name, source)| (name.to_owned(), source.to_owned()))
                .collect(),
            digest: file.digest,
            body: file.body,
        },
    }
}

/// Hazard stripes from a phase: the westbound belt's nodes after `phase`.
fn stripes_after(phase: &str) -> Vec<serde_json::Value> {
    vec![
        json!({"id":"wrap","position":[630,110],"kind":{"type":"fract","value":phase}}),
        json!({"id":"edge","position":[630,0],"kind":{"type":"float","value":0.5}}),
        json!({"id":"mask","position":[840,70],"kind":{"type":"step","edge":"edge","value":"wrap"}}),
        json!({"id":"dark","position":[840,220],"kind":{"type":"color","value":[0.03,0.05,0.055]}}),
        json!({"id":"amber","position":[840,320],"kind":{"type":"color","value":[0.92,0.43,0.045]}}),
        json!({"id":"stripes","position":[1060,160],"kind":{"type":"mix","a":"dark","b":"amber","weight":"mask"}}),
        json!({"id":"surface","position":[1280,160],"kind":{"type":"output","color":"stripes"}}),
    ]
}

fn inline_stripes() -> MaterialGraph {
    let mut nodes = vec![
        json!({"id":"uv","position":[0,0],"kind":{"type":"uv_u"}}),
        json!({"id":"bands","position":[0,100],"kind":{"type":"float","value":4.0}}),
        json!({"id":"clock","position":[0,240],"kind":{"type":"time"}}),
        json!({"id":"speed","position":[0,340],"kind":{"type":"float","value":1.0,"parameter":"speed"}}),
        json!({"id":"repeat","position":[210,0],"kind":{"type":"multiply","a":"uv","b":"bands"}}),
        json!({"id":"scroll","position":[210,240],"kind":{"type":"multiply","a":"clock","b":"speed"}}),
        json!({"id":"phase","position":[420,110],"kind":{"type":"add","a":"repeat","b":"scroll"}}),
    ];
    nodes.extend(stripes_after("phase"));
    serde_json::from_value(json!({ "nodes": nodes })).unwrap()
}

fn function_stripes() -> MaterialGraph {
    let mut graph: MaterialGraph = serde_json::from_value(json!({ "nodes": [
        {"id":"speed","position":[0,340],"kind":{"type":"float","value":1.0,"parameter":"speed"}}
    ]}))
    .unwrap();
    graph
        .nodes
        .push(function_node("belt", &scroll(), &[("Speed", "speed")]));
    let after: MaterialGraph =
        serde_json::from_value(json!({ "nodes": stripes_after("belt") })).unwrap();
    graph.nodes.extend(after.nodes);
    graph
}

fn set(graph: &mut MaterialGraph, id: &str, port: MaterialPort, source: Option<&str>) {
    let node = graph.nodes.iter_mut().find(|node| node.id == id).unwrap();
    assert!(node.kind.set_input(port, source.map(str::to_owned)));
}

/// Edit the stored copy in the graph's one Function node.
fn with_body(graph: &mut MaterialGraph, edit: impl FnOnce(&mut MaterialFunction)) {
    let body = graph
        .nodes
        .iter_mut()
        .find_map(|node| match &mut node.kind {
            MaterialNodeKind::Function { body, .. } => Some(body),
            _ => None,
        })
        .unwrap();
    edit(Arc::make_mut(body));
}

#[test]
fn material_function_file_round_trips_and_an_empty_one_reads() {
    let function = scroll();
    let text = function.to_json();
    assert!(text.starts_with("{\n  \"format\": \"rot-material-function\",\n  \"version\": 1,"));
    assert!(text.ends_with("}\n"));
    assert_eq!(
        MaterialFunction::read_json(text.as_bytes()).unwrap(),
        function
    );
    assert_eq!(
        loaded(&function).digest,
        material_function_digest(text.as_bytes())
    );

    // A new function file has no nodes and no output yet: it reads, and
    // placing it says what is missing.
    let empty = MaterialFunction::default().to_json();
    let empty = MaterialFunction::read_json(empty.as_bytes()).unwrap();
    assert_eq!(
        empty.validate().unwrap_err().to_string(),
        "Connect the function's output."
    );

    let wrong = text.replace("rot-material-function", "rot-material");
    assert!(MaterialFunction::read_json(wrong.as_bytes()).is_err());
    let unknown = text.replace("\"version\": 1,", "\"version\": 1, \"extra\": 1,");
    assert!(MaterialFunction::read_json(unknown.as_bytes()).is_err());
}

#[test]
fn material_function_file_may_not_hold_an_output_a_parameter_or_a_function() {
    let held = |kind: serde_json::Value| {
        let mut file: serde_json::Value = serde_json::from_str(&scroll().to_json()).unwrap();
        file["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"extra","position":[0,0],"kind":kind}));
        MaterialFunction::read_json(file.to_string().as_bytes())
            .unwrap_err()
            .to_string()
    };
    let output = held(json!({"type":"output","color":"phase"}));
    assert!(output.contains("cannot hold an Output"), "{output}");
    let parameter = held(json!({"type":"float","value":1.0,"parameter":"rate"}));
    assert!(
        parameter.contains("cannot expose a parameter"),
        "{parameter}"
    );
    let nested = held(json!({"type":"function","function":"matfn-other"}));
    assert!(nested.contains("cannot hold another function"), "{nested}");
    let stray = held(json!({"type":"function_input","name":"Rate","value_type":"float"}));
    assert!(stray.contains("no input named \"Rate\""), "{stray}");
    let typed = held(json!({"type":"function_input","name":"Speed","value_type":"color"}));
    assert!(typed.contains("takes a Float"), "{typed}");
}

#[test]
fn function_node_compiles_to_the_same_wgsl_as_its_nodes_placed_inline() {
    let inline = inline_stripes().emit_wgsl().unwrap();
    let function = function_stripes();
    assert_eq!(function.emit_wgsl().unwrap().as_bytes(), inline.as_bytes());

    // The node lists its inputs by name, and they connect as any port.
    let placed = &function.nodes[1].kind;
    assert_eq!(
        placed.ports().as_ref(),
        [(MaterialPort::Input(0), MaterialValueType::Float)]
    );
    assert_eq!(placed.port_label(MaterialPort::Input(0)), "Speed");
    assert_eq!(placed.input(MaterialPort::Input(0)), Some("speed"));
    assert_eq!(placed.output_type(), Some(MaterialValueType::Float));

    // The stored copy is saved with the material and read back whole.
    let text = serde_json::to_string(&function).unwrap();
    let read: MaterialGraph = serde_json::from_str(&text).unwrap();
    assert_eq!(read, function);
    assert_eq!(read.emit_wgsl().unwrap(), inline);

    // Expansion names each inner node under its Function node.
    let expanded = function.expanded().unwrap();
    let ids: Vec<_> = expanded
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert_eq!(
        &ids[..7],
        [
            "speed",
            "belt.uv",
            "belt.bands",
            "belt.clock",
            "belt.repeat",
            "belt.scroll",
            "belt.phase"
        ]
    );
    assert_eq!(
        expanded.graph.nodes[5].kind.input(MaterialPort::B),
        Some("speed")
    );
    assert_eq!(
        expanded.graph.nodes[7].kind.input(MaterialPort::Value),
        Some("belt.phase")
    );
}

#[test]
fn belt_crossing_belts_share_one_function_and_their_wgsl_is_unchanged() {
    // The sample is read at run time. These digests are the WGSL each belt
    // compiled to with its scrolling nodes inline, before they moved into
    // `Belt Scroll.matfn.json`.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/belt-crossing");
    let scene = ComponentScene::open(root.join("loading-bay.scene.json")).unwrap();
    let file = std::fs::read(root.join("Assets/Belt Scroll.matfn.json")).unwrap();
    let file = LoadedMaterialFunction::read(&file).unwrap();
    for (id, digest, length) in [
        (
            "belt-west",
            "ba4b3d22340192bd0895d3cfce48e692b97a96d02ed885da4373e7c412ced693",
            842,
        ),
        (
            "belt-east",
            "e59419d718d2de347dbda6e18cae79a38cb7bbdafa9da4165aec92fb72d0f295",
            1665,
        ),
    ] {
        let material = &scene.materials[id];
        let source = material.surface_shader.as_deref().unwrap();
        assert_eq!(source.len(), length, "{id}");
        assert_eq!(material_function_digest(source.as_bytes()), digest, "{id}");
        let graph = material.material_graph.as_ref().unwrap().authored();
        let placed: Vec<_> = graph
            .nodes
            .iter()
            .filter_map(|node| match &node.kind {
                MaterialNodeKind::Function {
                    function,
                    digest,
                    body,
                    ..
                } => Some((function.as_str(), digest, body)),
                _ => None,
            })
            .collect();
        assert_eq!(placed.len(), 1, "{id}");
        assert_eq!(placed[0].0, "matfn-belt-crossing-belt-scroll", "{id}");
        assert_eq!(
            *placed[0].1, file.digest,
            "{id}: the stored copy is current"
        );
        assert_eq!(**placed[0].2, *file.body, "{id}");
    }
}

#[test]
fn function_errors_name_the_function_node() {
    // Cycle: the function's input reads a node that reads the function.
    let mut graph = function_stripes();
    set(&mut graph, "belt", MaterialPort::Input(0), Some("wrap"));
    let error = graph.emit_wgsl().unwrap_err();
    assert!(error.to_string().contains("\"belt\""), "{error}");
    assert!(error.message.contains("cycle"), "{error}");
    assert!(!error.to_string().contains("belt."), "{error}");

    // Wrong input type.
    let mut graph = function_stripes();
    set(&mut graph, "belt", MaterialPort::Input(0), Some("amber"));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("belt"));
    assert_eq!(error.port, Some(MaterialPort::Input(0)));
    assert_eq!(
        error.to_string(),
        "Node \"belt\" / Speed: This input needs a Float; \"amber\" has Color."
    );

    // An input the function reads, left unconnected.
    let mut graph = function_stripes();
    set(&mut graph, "belt", MaterialPort::Input(0), None);
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(
        error.to_string(),
        "Node \"belt\" / Speed: Connect a Float input."
    );

    // Fresnel inside the function, reaching Vertex Offset.
    let rim_lift: MaterialFunction = serde_json::from_value(json!({
        "nodes": [
            {"id":"rim","position":[0,0],"kind":{"type":"fresnel"}},
            {"id":"flat","position":[0,0],"kind":{"type":"color","value":[0.0,0.0,0.0]}},
            {"id":"up","position":[0,0],"kind":{"type":"color","value":[0.0,0.1,0.0]}},
            {"id":"lift","position":[0,0],"kind":{"type":"mix","a":"flat","b":"up","weight":"rim"}}
        ],
        "output": {"type":"color","source":"lift"}
    }))
    .unwrap();
    rim_lift.validate().unwrap();
    let mut graph = function_stripes();
    graph.nodes.push(function_node("rise", &rim_lift, &[]));
    set(
        &mut graph,
        "surface",
        MaterialPort::VertexOffset,
        Some("rise"),
    );
    let error = graph.emit_wgsl().unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("Node \"rise\": Vertex Offset cannot use a Fresnel node"),
        "{error}"
    );

    // A stored copy holding an Output or a parameter is refused on the node.
    for kind in [
        json!({"type":"output","color":"phase"}),
        json!({"type":"float","value":1.0,"parameter":"rate"}),
    ] {
        let mut graph = function_stripes();
        let node: MaterialNode =
            serde_json::from_value(json!({"id":"extra","position":[0,0],"kind":kind})).unwrap();
        with_body(&mut graph, |body| body.nodes.push(node));
        let error = graph.emit_wgsl().unwrap_err();
        assert_eq!(error.node.as_deref(), Some("belt"), "{error}");
        assert!(
            error.message.starts_with("Its function cannot be used:"),
            "{error}"
        );
    }

    // A Function Input outside a function.
    let mut graph = inline_stripes();
    graph.nodes.push(MaterialNode {
        id: "loose".into(),
        position: [0.0; 2],
        kind: MaterialNodeKind::FunctionInput {
            name: "Speed".into(),
            value_type: MaterialValueType::Float,
        },
    });
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("loose"));
}

#[test]
fn function_node_limit_counts_the_expanded_nodes_and_names_the_function() {
    let mut big = scroll();
    // 7 nodes in the function, one of them its input; grow to 125.
    for number in 0..119 {
        big.nodes.push(MaterialNode {
            id: format!("pad{number}"),
            position: [0.0; 2],
            kind: MaterialNodeKind::Float {
                value: 1.0,
                parameter: None,
            },
        });
    }
    assert_eq!(big.nodes.len(), 126);
    big.validate().unwrap();
    let mut graph = function_stripes();
    graph.nodes[1] = function_node("belt", &big, &[("Speed", "speed")]);
    // 125 inner nodes + speed + 7 after = 133.
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("belt"));
    assert_eq!(
        error.message,
        "With its functions the graph has 133 nodes; a material graph supports at most 128."
    );
}

#[test]
fn function_node_preview_reads_what_the_inline_node_reads() {
    let parameters = BTreeMap::from([("speed".to_owned(), [-1.0, 0.0, 0.0, 0.0])]);
    let white = |_: MaterialTextureSlot, _: [f32; 2]| [1.0_f32; 4];
    let inputs = MaterialInputs {
        base: [0.9, 0.4, 0.1],
        parameters: &parameters,
        sample: &white,
    };
    let inline = inline_stripes();
    let function = function_stripes();
    let expanded = function.expanded().unwrap();
    // The Function node shows its output; nodes after it read through it.
    for (inline_id, function_id) in [("phase", "belt"), ("mask", "mask"), ("stripes", "stripes")] {
        let position = |graph: &MaterialGraph, id: &str| {
            graph.nodes.iter().position(|node| node.id == id).unwrap()
        };
        let a = inline.node_evaluator(position(&inline, inline_id)).unwrap();
        let b = expanded
            .node_evaluator(position(&function, function_id))
            .unwrap();
        for y in 0..8 {
            for x in 0..8 {
                let at = MaterialPoint::swatch(x, y, 8, 0.37);
                assert_eq!(
                    a.evaluate(&at, &inputs, &mut Vec::new()),
                    b.evaluate(&at, &inputs, &mut Vec::new()),
                    "{function_id} at {x},{y}"
                );
            }
        }
    }
    // An unconnected input stops the preview with the compile message.
    let mut graph = function_stripes();
    set(&mut graph, "belt", MaterialPort::Input(0), None);
    let expanded = graph.expanded().unwrap();
    let Err(error) = expanded.node_evaluator(1) else {
        panic!("an unconnected input previews");
    };
    assert_eq!(
        error.to_string(),
        "Node \"belt\" / Speed: Connect a Float input."
    );
    // The plain evaluator asks for the expansion.
    assert!(function.node_evaluator(1).is_err());
}

#[test]
fn function_that_passes_an_input_through_reads_its_source() {
    let through: MaterialFunction = serde_json::from_value(json!({
        "inputs": [{"name": "Value", "type": "float"}],
        "nodes": [
            {"id":"in","position":[0,0],"kind":{"type":"function_input","name":"Value","value_type":"float"}}
        ],
        "output": {"type":"float","source":"in"}
    }))
    .unwrap();
    let mut graph = inline_stripes();
    graph
        .nodes
        .push(function_node("same", &through, &[("Value", "phase")]));
    set(&mut graph, "wrap", MaterialPort::Value, Some("same"));
    assert_eq!(
        graph.emit_wgsl().unwrap(),
        inline_stripes().emit_wgsl().unwrap()
    );
    // Two pass-through nodes feeding each other make a cycle.
    graph
        .nodes
        .push(function_node("other", &through, &[("Value", "same")]));
    set(&mut graph, "same", MaterialPort::Input(0), Some("other"));
    let error = graph.emit_wgsl().unwrap_err();
    assert!(error.message.contains("cycle"), "{error}");
    // Unconnected, the reader is told which input to connect.
    let mut graph = inline_stripes();
    graph.nodes.push(function_node("same", &through, &[]));
    set(&mut graph, "wrap", MaterialPort::Value, Some("same"));
    assert_eq!(
        graph.emit_wgsl().unwrap_err().to_string(),
        "Node \"same\" / Value: Connect a Float input."
    );
}

#[test]
fn function_copies_refresh_by_digest_and_fill_from_the_library() {
    let mut graph = function_stripes();
    let mut faster = scroll();
    faster.nodes[1].kind = MaterialNodeKind::Float {
        value: 8.0,
        parameter: None,
    };
    let library = MaterialFunctionLibrary::from([("matfn-scroll".to_owned(), loaded(&faster))]);
    let before = graph.emit_wgsl().unwrap();
    assert!(graph.refresh_functions(&library));
    assert!(!graph.refresh_functions(&library), "a current copy stays");
    let after = graph.emit_wgsl().unwrap();
    assert_ne!(before, after);
    assert!(after.contains("8.0") || after.contains("8f"), "{after}");

    // A file that is not loaded keeps the stored copy; a node with no copy
    // and no file is refused.
    let mut graph = function_stripes();
    graph
        .fill_functions(&MaterialFunctionLibrary::new())
        .unwrap();
    assert_eq!(graph.emit_wgsl().unwrap(), before);
    let mut sent: MaterialGraph = serde_json::from_value(json!({"nodes": [
        {"id":"speed","position":[0,0],"kind":{"type":"float","value":1.0,"parameter":"speed"}},
        {"id":"belt","position":[0,0],"kind":{"type":"function","function":"matfn-scroll","inputs":{"Speed":"speed"}}}
    ]}))
    .unwrap();
    assert!(sent
        .fill_functions(&MaterialFunctionLibrary::new())
        .is_err());
    sent.fill_functions(&library).unwrap();
    assert!(matches!(
        &sent.nodes[1].kind,
        MaterialNodeKind::Function { digest, .. } if *digest == library["matfn-scroll"].digest
    ));
    // An input the function does not declare is refused.
    let mut graph = function_stripes();
    let MaterialNodeKind::Function { inputs, .. } = &mut graph.nodes[1].kind else {
        unreachable!()
    };
    inputs.insert("Rate".into(), "speed".into());
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(
        error.to_string(),
        "Node \"belt\": Its function has no input named \"Rate\"."
    );
}
