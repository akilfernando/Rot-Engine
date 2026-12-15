//! Functions inside functions: a function file may place other function
//! files, up to three levels from a material, never reaching itself.
use super::*;
use serde_json::json;

/// U times 4 plus time times `Speed`: the Belt Scroll function.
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

/// A Function node placing `body`, the file `file`.
fn place(id: &str, file: &str, body: &MaterialFunction, inputs: &[(&str, &str)]) -> MaterialNode {
    let read = loaded(body);
    MaterialNode {
        id: id.into(),
        position: [0.0; 2],
        kind: MaterialNodeKind::Function {
            function: file.into(),
            inputs: inputs
                .iter()
                .map(|&(name, source)| (name.to_owned(), source.to_owned()))
                .collect(),
            digest: read.digest,
            body: read.body,
        },
    }
}

/// The stripe mask from a speed: Belt Scroll placed inside, then Fract and
/// Step at 0.5.
fn mask() -> MaterialFunction {
    let mut function: MaterialFunction = serde_json::from_value(json!({
        "inputs": [{"name": "Speed", "type": "float"}],
        "nodes": [
            {"id":"speed","position":[0,0],"kind":{"type":"function_input","name":"Speed","value_type":"float"}},
            {"id":"wrap","position":[420,0],"kind":{"type":"fract","value":"phase"}},
            {"id":"edge","position":[420,100],"kind":{"type":"float","value":0.5}},
            {"id":"mask","position":[630,0],"kind":{"type":"step","edge":"edge","value":"wrap"}}
        ],
        "output": {"type":"float","source":"mask"}
    }))
    .unwrap();
    function.nodes.insert(
        1,
        place("phase", "matfn-scroll", &scroll(), &[("Speed", "speed")]),
    );
    function
}

fn after_mask(mask: &str) -> Vec<serde_json::Value> {
    vec![
        json!({"id":"dark","position":[840,220],"kind":{"type":"color","value":[0.03,0.05,0.055]}}),
        json!({"id":"amber","position":[840,320],"kind":{"type":"color","value":[0.92,0.43,0.045]}}),
        json!({"id":"stripes","position":[1060,160],"kind":{"type":"mix","a":"dark","b":"amber","weight":mask}}),
        json!({"id":"surface","position":[1280,160],"kind":{"type":"output","color":"stripes"}}),
    ]
}

/// The belt with every node placed by hand.
fn by_hand() -> MaterialGraph {
    let mut nodes = vec![
        json!({"id":"speed","position":[0,340],"kind":{"type":"float","value":1.0,"parameter":"speed"}}),
        json!({"id":"uv","position":[0,0],"kind":{"type":"uv_u"}}),
        json!({"id":"bands","position":[0,100],"kind":{"type":"float","value":4.0}}),
        json!({"id":"clock","position":[0,240],"kind":{"type":"time"}}),
        json!({"id":"repeat","position":[210,0],"kind":{"type":"multiply","a":"uv","b":"bands"}}),
        json!({"id":"scroll","position":[210,240],"kind":{"type":"multiply","a":"clock","b":"speed"}}),
        json!({"id":"phase","position":[420,110],"kind":{"type":"add","a":"repeat","b":"scroll"}}),
        json!({"id":"wrap","position":[630,110],"kind":{"type":"fract","value":"phase"}}),
        json!({"id":"edge","position":[630,0],"kind":{"type":"float","value":0.5}}),
        json!({"id":"mask","position":[840,70],"kind":{"type":"step","edge":"edge","value":"wrap"}}),
    ];
    nodes.extend(after_mask("mask"));
    serde_json::from_value(json!({ "nodes": nodes })).unwrap()
}

/// The belt with Stripe Mask placed, which places Belt Scroll.
fn nested() -> MaterialGraph {
    let mut graph: MaterialGraph = serde_json::from_value(json!({"nodes": [
        {"id":"speed","position":[0,340],"kind":{"type":"float","value":1.0,"parameter":"speed"}}
    ]}))
    .unwrap();
    graph
        .nodes
        .push(place("belt", "matfn-mask", &mask(), &[("Speed", "speed")]));
    let after: MaterialGraph =
        serde_json::from_value(json!({ "nodes": after_mask("belt") })).unwrap();
    graph.nodes.extend(after.nodes);
    graph
}

#[test]
fn a_two_level_function_compiles_to_the_nodes_placed_by_hand() {
    let mask = mask();
    mask.validate().unwrap();
    // The file keeps its inner Function node and its copy, and reads back.
    let read = MaterialFunction::read_json(mask.to_json().as_bytes()).unwrap();
    assert_eq!(read, mask);

    let by_hand = by_hand().emit_wgsl().unwrap();
    let graph = nested();
    assert_eq!(graph.emit_wgsl().unwrap(), by_hand);
    let expanded = graph.expanded().unwrap();
    let ids: Vec<_> = expanded
        .graph
        .nodes
        .iter()
        .map(|node| node.id.as_str())
        .collect();
    assert!(ids.contains(&"belt.phase.repeat"), "{ids:?}");
    assert!(ids.contains(&"belt.wrap"), "{ids:?}");
    assert!(graph.reaches_function("matfn-scroll"));
    assert!(graph.reaches_function("matfn-mask"));
    assert!(!graph.reaches_function("matfn-other"));

    // A material saves the copies at both levels and compiles without the
    // project.
    let mut material = OpaqueMaterial::default();
    material.set_material_graph(graph).unwrap();
    let text = serde_json::to_string(material.material_graph.as_ref().unwrap()).unwrap();
    let again: MaterialGraph = serde_json::from_str(&text).unwrap();
    assert_eq!(again.emit_wgsl().unwrap(), by_hand);
}

#[test]
fn functions_nest_three_deep_and_the_fourth_is_refused_naming_the_files() {
    // d places nothing; c places d; b places c; a places b.
    let leaf: MaterialFunction = serde_json::from_value(json!({
        "inputs": [],
        "nodes": [{"id":"one","position":[0,0],"kind":{"type":"float","value":1.0}}],
        "output": {"type":"float","source":"one"}
    }))
    .unwrap();
    let wrap = |inner: &MaterialFunction, file: &str| MaterialFunction {
        inputs: Vec::new(),
        nodes: vec![place("inner", file, inner, &[])],
        output: MaterialFunctionOutput {
            value_type: MaterialValueType::Float,
            source: Some("inner".into()),
        },
    };
    let c = wrap(&leaf, "d");
    let b = wrap(&c, "c");
    let a = wrap(&b, "b");
    let material = |top: &MaterialFunction, file: &str| -> MaterialGraph {
        let mut graph: MaterialGraph = serde_json::from_value(json!({"nodes": [
            {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
            {"id":"out","position":[0,0],"kind":{"type":"output","color":"base","roughness":"top"}}
        ]}))
        .unwrap();
        graph.nodes.push(place("top", file, top, &[]));
        graph
    };
    // Three levels: b → c → d.
    material(&b, "b").emit_wgsl().unwrap();
    // Four: a → b → c → d.
    let error = material(&a, "a").emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("top"));
    assert!(
        error
            .message
            .contains("Functions nest at most 3 deep: \"a\" → \"b\" → \"c\" → \"d\"."),
        "{error}"
    );
    // Saving a file that would reach four levels is refused the same way.
    let library = MaterialFunctionLibrary::from([
        ("b".to_owned(), loaded(&b)),
        ("c".to_owned(), loaded(&c)),
        ("d".to_owned(), loaded(&leaf)),
    ]);
    let mut edited = a.clone();
    let error = edited.link(&library, Some("a")).unwrap_err();
    assert_eq!(error.node.as_deref(), Some("inner"));
    assert!(
        error.message.contains("\"a\" → \"b\" → \"c\" → \"d\""),
        "{error}"
    );
    let mut fine = b.clone();
    fine.link(&library, Some("b")).unwrap();
}

#[test]
fn a_function_that_reaches_itself_is_refused_naming_the_files() {
    let leaf: MaterialFunction = serde_json::from_value(json!({
        "inputs": [],
        "nodes": [{"id":"one","position":[0,0],"kind":{"type":"float","value":1.0}}],
        "output": {"type":"float","source":"one"}
    }))
    .unwrap();
    let wrap = |inner: &MaterialFunction, file: &str| MaterialFunction {
        inputs: Vec::new(),
        nodes: vec![place("inner", file, inner, &[])],
        output: MaterialFunctionOutput {
            value_type: MaterialValueType::Float,
            source: Some("inner".into()),
        },
    };
    // On disk, b places a; a is being edited to place b.
    let b = wrap(&leaf, "a");
    let library = MaterialFunctionLibrary::from([
        ("a".to_owned(), loaded(&leaf)),
        ("b".to_owned(), loaded(&b)),
    ]);
    let mut a = wrap(&b, "b");
    let error = a.link(&library, Some("a")).unwrap_err();
    assert_eq!(error.node.as_deref(), Some("inner"));
    assert_eq!(
        error.message,
        "Function \"a\" uses itself: \"a\" → \"b\" → \"a\"."
    );
    // A file placing itself directly.
    let mut direct = wrap(&leaf, "a");
    let error = direct.link(&library, Some("a")).unwrap_err();
    assert_eq!(error.message, "Function \"a\" uses itself: \"a\" → \"a\".");
    // Copies that loop (a stale saved copy) are refused on compile too.
    let looped = wrap(&wrap(&leaf, "x"), "x");
    let mut graph: MaterialGraph = serde_json::from_value(json!({"nodes": [
        {"id":"base","position":[0,0],"kind":{"type":"base_color"}},
        {"id":"out","position":[0,0],"kind":{"type":"output","color":"base","roughness":"top"}}
    ]}))
    .unwrap();
    graph.nodes.push(place("top", "x", &looped, &[]));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("top"));
    assert!(error.message.contains("uses itself"), "{error}");
}

#[test]
fn an_inner_function_edit_reaches_the_material_and_the_outer_file() {
    let mut graph = nested();
    let before = graph.emit_wgsl().unwrap();
    // Belt Scroll edited: 8 bands instead of 4.
    let mut edited = scroll();
    edited.nodes[1].kind = MaterialNodeKind::Float {
        value: 8.0,
        parameter: None,
    };
    let edited = loaded(&edited);
    assert!(graph.refresh_function("matfn-scroll", &edited));
    let after = graph.emit_wgsl().unwrap();
    assert_ne!(after, before);
    assert!(after.contains("8.0"), "{after}");
    assert!(
        !graph.refresh_function("matfn-scroll", &edited),
        "a second refresh changes nothing"
    );

    // The library gives the outer file the edited inner copy, so a
    // material refreshed from the library compiles the same.
    let mut library = MaterialFunctionLibrary::from([
        ("matfn-mask".to_owned(), loaded(&mask())),
        ("matfn-scroll".to_owned(), edited),
    ]);
    link_material_functions(&mut library);
    let mut fresh = nested();
    assert!(fresh.refresh_functions(&library));
    assert_eq!(fresh.emit_wgsl().unwrap(), after);
    // An AI app's graph names the file; filling gives both levels.
    let mut sent = nested();
    if let MaterialNodeKind::Function { body, digest, .. } = &mut sent.nodes[1].kind {
        *body = Arc::default();
        digest.clear();
    }
    sent.fill_functions(&library).unwrap();
    assert_eq!(sent.emit_wgsl().unwrap(), after);
}

#[test]
fn a_nested_function_over_the_limits_is_named() {
    // 120 plain nodes inside the inner file: with the rest, over 128.
    let mut big = scroll();
    for number in 0..120 {
        big.nodes.push(MaterialNode {
            id: format!("pad{number}"),
            position: [0.0; 2],
            kind: MaterialNodeKind::Float {
                value: 1.0,
                parameter: None,
            },
        });
    }
    let mut outer = mask();
    outer.nodes[1] = place("phase", "matfn-scroll", &big, &[("Speed", "speed")]);
    let mut graph = nested();
    graph.nodes[1] = place("belt", "matfn-mask", &outer, &[("Speed", "speed")]);
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("belt"));
    assert!(error.message.contains("at most 128"), "{error}");
    // The inner file is the one that adds the most.
    assert!(error.message.contains("\"matfn-scroll\""), "{error}");

    // A long chain inside the inner file, read by two outputs, passes the
    // node limit but not 8 KiB of WGSL: the refusal names the Function.
    let mut chain = scroll();
    let mut last = "phase".to_owned();
    for number in 0..100 {
        let id = format!("sum{number}");
        chain.nodes.push(MaterialNode {
            id: id.clone(),
            position: [0.0; 2],
            kind: MaterialNodeKind::Add {
                a: Some(last.clone()),
                b: Some("bands".into()),
            },
        });
        last = id;
    }
    chain.output.source = Some(last);
    let mut outer = mask();
    outer.nodes[1] = place("phase", "matfn-scroll", &chain, &[("Speed", "speed")]);
    let mut graph = nested();
    graph.nodes[1] = place("belt", "matfn-mask", &outer, &[("Speed", "speed")]);
    let out = graph.nodes.last_mut().unwrap();
    assert!(out
        .kind
        .set_input(MaterialPort::Roughness, Some("belt".into())));
    assert!(out
        .kind
        .set_input(MaterialPort::Metallic, Some("belt".into())));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("belt"), "{error}");
    assert!(error.message.contains("8 KiB"), "{error}");
}
