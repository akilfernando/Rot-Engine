use super::*;
use crate::component_scene::ComponentScene;
use crate::{MaterialSource, Scene, Session};
use serde_json::json;

fn node(id: &str, kind: MaterialNodeKind) -> MaterialNode {
    MaterialNode {
        id: id.into(),
        position: [0.0; 2],
        kind,
    }
}

fn stripes() -> MaterialGraph {
    serde_json::from_value(json!({"nodes": [
        {"id":"u","position":[0,0],"kind":{"type":"uv_u"}},
        {"id":"time","position":[0,80],"kind":{"type":"time"}},
        {"id":"bands","position":[0,160],"kind":{"type":"float","value":4.0}},
        {"id":"speed","position":[0,240],"kind":{"type":"float","value":1.25,"parameter":"speed"}},
        {"id":"u-bands","position":[180,0],"kind":{"type":"multiply","a":"u","b":"bands"}},
        {"id":"t-speed","position":[180,80],"kind":{"type":"multiply","a":"time","b":"speed"}},
        {"id":"phase","position":[360,0],"kind":{"type":"add","a":"u-bands","b":"t-speed"}},
        {"id":"cycle","position":[540,0],"kind":{"type":"fract","value":"phase"}},
        {"id":"threshold","position":[540,110],"kind":{"type":"float","value":0.5}},
        {"id":"band","position":[720,0],"kind":{"type":"step","edge":"threshold","value":"cycle"}},
        {"id":"dark","position":[720,100],"kind":{"type":"base_color"}},
        {"id":"amber","position":[720,200],"kind":{"type":"color","value":[1.0,0.55,0.02]}},
        {"id":"paint","position":[900,0],"kind":{"type":"mix","a":"dark","b":"amber","weight":"band"}},
        {"id":"out","position":[1080,0],"kind":{"type":"output","color":"paint"}}
    ]})).unwrap()
}

#[test]
fn material_graph_emission_is_deterministic_and_shared_fanout_is_emitted_once() {
    let mut graph = stripes();
    let paint = graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "paint")
        .unwrap();
    // This node reaches Base Color through both ports, and the original
    // Color literal becomes an incomplete-free disconnected canvas node.
    assert!(paint.kind.set_input(MaterialPort::B, Some("dark".into())));
    graph
        .nodes
        .push(node("unfinished", MaterialNodeKind::Fract { value: None }));
    let first = graph.emit_wgsl().unwrap();
    assert!(first.contains("time: f32, speed: f32"));
    assert!(first.contains("= fract(") && first.contains("= mix("));
    assert_eq!(first.matches("= base;").count(), 1);
    assert_eq!(
        first
            .lines()
            .filter(|line| line.trim_start().starts_with("let "))
            .count(),
        13
    );
    graph.nodes.reverse();
    for node in &mut graph.nodes {
        node.position[0] += 500.0;
        node.position[1] -= 32.0;
    }
    assert_eq!(graph.emit_wgsl().unwrap(), first);
}

#[test]
fn material_graph_reports_port_errors_and_rejects_disconnected_cycles() {
    let mut graph = MaterialGraph::default();
    graph.nodes[0].kind = MaterialNodeKind::UvU;
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("output"));
    assert_eq!(error.port, Some(MaterialPort::Color));
    assert!(error.message.contains("needs a Color"));

    let mut graph = MaterialGraph::default();
    assert!(graph.nodes[1].kind.set_input(MaterialPort::Color, None));
    assert_eq!(
        graph.emit_wgsl().unwrap_err().port,
        Some(MaterialPort::Color)
    );

    let mut graph = MaterialGraph::default();
    graph.nodes.extend([
        node(
            "first",
            MaterialNodeKind::Fract {
                value: Some("second".into()),
            },
        ),
        node(
            "second",
            MaterialNodeKind::Fract {
                value: Some("first".into()),
            },
        ),
    ]);
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("second"));
    assert_eq!(error.port, Some(MaterialPort::Value));
    assert!(error.message.contains("makes a cycle"));

    let mut graph = stripes();
    assert!(graph.nodes[7]
        .kind
        .set_input(MaterialPort::Value, Some("missing".into())));
    assert!(graph.emit_wgsl().unwrap_err().message.contains("missing"));
    graph.nodes[7].id = "bands".into();
    assert!(graph.emit_wgsl().unwrap_err().message.contains("unique"));
    assert!(serde_json::from_value::<MaterialGraph>(json!({"nodes":[{
        "id":"bad","position":[0,0],"kind":{"type":"uv_u","value":1.0}
    }]}))
    .is_err());
}

#[test]
fn material_graph_validates_node_literals_parameter_names_and_code_budget() {
    let mut graph = stripes();
    graph.nodes[0].position[1] = f32::INFINITY;
    assert_eq!(graph.emit_wgsl().unwrap_err().node.as_deref(), Some("u"));
    let mut graph = stripes();
    for invalid in ["fn", "uv", "base_texture", "__lane", "graph_node_0", "a, b"] {
        graph.nodes[3].kind = MaterialNodeKind::Float {
            value: 1.0,
            parameter: Some(invalid.into()),
        };
        assert!(graph
            .emit_wgsl()
            .unwrap_err()
            .message
            .contains("WGSL identifier"));
    }
    graph.nodes[3].kind = MaterialNodeKind::Float {
        value: f32::NAN,
        parameter: None,
    };
    assert!(graph.emit_wgsl().unwrap_err().message.contains("finite"));

    let mut graph = MaterialGraph::default();
    graph.nodes.push(node(
        "weight",
        MaterialNodeKind::Float {
            value: 0.5,
            parameter: None,
        },
    ));
    let mut previous = "base".to_owned();
    for i in 0..(MAX_MATERIAL_GRAPH_NODES - 3) {
        let id = format!("mix-{i}");
        graph.nodes.push(node(
            &id,
            MaterialNodeKind::Mix {
                a: Some("base".into()),
                b: Some(previous),
                weight: Some("weight".into()),
            },
        ));
        previous = id;
    }
    assert!(graph.nodes[1]
        .kind
        .set_input(MaterialPort::Color, Some(previous)));
    assert!(graph.emit_wgsl().unwrap_err().message.contains("8 KiB"));
    graph.nodes.push(node("too-many", MaterialNodeKind::Time));
    assert!(graph.emit_wgsl().unwrap_err().message.contains("128 nodes"));
}

#[test]
fn material_graph_reuses_source_for_layout_and_uniforms_and_preserves_last_good_on_error() {
    let mut material = OpaqueMaterial::default();
    material.set_material_graph(stripes()).unwrap();
    assert_eq!(material.shader_parameters["speed"], [1.25, 0.0, 0.0, 0.0]);
    let clone = material.clone();
    assert!(Arc::ptr_eq(
        material.material_graph.as_ref().unwrap(),
        clone.material_graph.as_ref().unwrap()
    ));
    let original_source = clone.surface_shader.as_ref().unwrap();
    let mut moved = stripes();
    moved.nodes[2].position = [29.0, -800.0];
    material.set_material_graph(moved).unwrap();
    material
        .shader_parameters
        .insert("speed".into(), [-1.0, 0., 0., 0.]);
    material.restore_graph_parameter_defaults().unwrap();
    material.validate().unwrap();
    assert_eq!(material.shader_parameters["speed"][0], -1.0);
    assert!(Arc::ptr_eq(
        material.surface_shader.as_ref().unwrap(),
        original_source
    ));

    let before = material.clone();
    let mut incomplete = stripes();
    assert!(incomplete
        .nodes
        .last_mut()
        .unwrap()
        .kind
        .set_input(MaterialPort::Color, None));
    assert!(material.set_material_graph(incomplete).is_err());
    assert_eq!(material, before);

    let raw = Arc::from(
        "fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }",
    );
    material.set_surface_shader(Some(raw)).unwrap();
    assert!(material.material_graph.is_none());
    let json = serde_json::to_value(&material).unwrap();
    let reopened: OpaqueMaterial = serde_json::from_value(json).unwrap();
    assert_eq!(reopened, material);
}

#[test]
fn material_graph_scene_and_asset_load_regenerate_stale_source_and_seed_defaults() {
    let expected = stripes().emit_wgsl().unwrap();
    let mut material = OpaqueMaterial::default();
    material.set_material_graph(stripes()).unwrap();
    material
        .shader_parameters
        .insert("speed".into(), [-1.0, 0., 0., 0.]);
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("graph")).unwrap()).unwrap();
    scene.materials.insert("belt".into(), material.clone());
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let mut scene_json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(scene_json["scene"]["materials"]["belt"]
        .get("surface_shader")
        .is_none());
    scene_json["scene"]["materials"]["belt"]["surface_shader"] = json!("stale WGSL");
    let stale_scene = serde_json::to_vec(&scene_json).unwrap();
    let reopened = ComponentScene::read_json(stale_scene.as_slice()).unwrap();
    assert_eq!(reopened.materials["belt"], material);

    let asset = MaterialSource::new(material.clone()).unwrap();
    let mut saved: serde_json::Value =
        serde_json::from_slice(&asset.write_json().unwrap()).unwrap();
    assert!(saved["material"].get("surface_shader").is_none());
    saved["material"]["surface_shader"] = json!("x".repeat(MAX_SURFACE_SHADER_BYTES + 1));
    saved["material"]
        .as_object_mut()
        .unwrap()
        .remove("shader_parameters");
    let reopened = MaterialSource::read_json(&serde_json::to_vec(&saved).unwrap()).unwrap();
    let loaded = reopened.material();
    assert_eq!(loaded.surface_shader.as_deref(), Some(expected.as_str()));
    assert_eq!(loaded.material_graph, material.material_graph);
    assert_eq!(loaded.shader_parameters["speed"][0], 1.25);
}

fn scrolling_arrows(channel: &str, u_input: bool) -> MaterialGraph {
    let mut sample = json!({"type":"sample_texture","slot":"a","channel":channel,"v":"scroll"});
    if u_input {
        sample["u"] = json!("u");
    }
    serde_json::from_value(json!({"nodes": [
        {"id":"u","position":[0,0],"kind":{"type":"uv_u"}},
        {"id":"v","position":[0,80],"kind":{"type":"uv_v"}},
        {"id":"time","position":[0,160],"kind":{"type":"time"}},
        {"id":"scroll","position":[180,80],"kind":{"type":"add","a":"v","b":"time"}},
        {"id":"arrow","position":[360,0],"kind":sample},
        {"id":"base","position":[360,160],"kind":{"type":"base_color"}},
        {"id":"out","position":[540,0],"kind":{"type":"output","color":"arrow"}}
    ]}))
    .unwrap()
}

#[test]
fn material_graph_sample_texture_emits_slot_swizzle_and_mesh_uv_defaults() {
    let source = scrolling_arrows("color", true).emit_wgsl().unwrap();
    assert!(
        source.contains("= uv.x;") && source.contains("= uv.y;"),
        "{source}"
    );
    assert!(
        source.contains(
            "let graph_node_4: vec3<f32> = texture_a(vec2<f32>(graph_node_0, graph_node_3)).rgb;"
        ),
        "{source}"
    );
    let source = scrolling_arrows("color", false).emit_wgsl().unwrap();
    assert!(
        source.contains("texture_a(vec2<f32>(uv.x, graph_node_2)).rgb"),
        "{source}"
    );

    let mut graph = MaterialGraph::default();
    graph.nodes.extend([
        node(
            "mask",
            MaterialNodeKind::SampleTexture {
                slot: MaterialTextureSlot::B,
                channel: MaterialTextureChannel::G,
                u: None,
                v: None,
            },
        ),
        node(
            "tint",
            MaterialNodeKind::Color {
                value: [1.0, 0.0, 0.0],
            },
        ),
        node(
            "paint",
            MaterialNodeKind::Mix {
                a: Some("base".into()),
                b: Some("tint".into()),
                weight: Some("mask".into()),
            },
        ),
    ]);
    assert!(graph.nodes[1]
        .kind
        .set_input(MaterialPort::Color, Some("paint".into())));
    let source = graph.emit_wgsl().unwrap();
    assert!(source.contains(": f32 = texture_b(uv).g;"), "{source}");
    let mut material = OpaqueMaterial::default();
    material.set_material_graph(graph).unwrap();
    assert_eq!(
        material.material_graph.as_ref().unwrap().texture_uses(),
        [false, true]
    );
    // A disconnected sampler emits nothing and uses no slot.
    let mut graph = MaterialGraph::default();
    graph.nodes.push(node(
        "loose",
        MaterialNodeKind::SampleTexture {
            slot: MaterialTextureSlot::A,
            channel: MaterialTextureChannel::Color,
            u: None,
            v: None,
        },
    ));
    assert!(!graph.emit_wgsl().unwrap().contains("texture_a"));
    material.set_material_graph(graph).unwrap();
    assert_eq!(
        material.material_graph.as_ref().unwrap().texture_uses(),
        [false; 2]
    );
    for parameter in ["texture_a", "texture_b", "vec2"] {
        let mut graph = stripes();
        graph.nodes[3].kind = MaterialNodeKind::Float {
            value: 1.0,
            parameter: Some(parameter.into()),
        };
        assert!(graph.emit_wgsl().is_err(), "{parameter}");
    }
}

#[test]
fn material_graph_sample_texture_checks_channel_types_and_cycles_through_uv_inputs() {
    // An RGB sample cannot feed a Float port.
    let mut graph = scrolling_arrows("color", false);
    graph.nodes.push(node(
        "scaled",
        MaterialNodeKind::Multiply {
            a: Some("arrow".into()),
            b: Some("time".into()),
        },
    ));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("scaled"));
    assert_eq!(error.port, Some(MaterialPort::A));
    assert!(error.message.contains("needs a Float"), "{error}");
    // A single channel cannot feed the Color output.
    let error = scrolling_arrows("a", false).emit_wgsl().unwrap_err();
    assert_eq!(error.port, Some(MaterialPort::Color));
    assert!(error.message.contains("needs a Color"), "{error}");
    // A Color cannot drive a texture coordinate.
    let mut graph = scrolling_arrows("color", false);
    assert!(graph.nodes[4]
        .kind
        .set_input(MaterialPort::U, Some("base".into())));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("arrow"));
    assert_eq!(error.port, Some(MaterialPort::U));
    assert!(error.message.contains("needs a Float"), "{error}");

    // The sampled red channel feeds back into its own U coordinate.
    let mut graph = scrolling_arrows("color", false);
    graph.nodes[4].kind = MaterialNodeKind::SampleTexture {
        slot: MaterialTextureSlot::A,
        channel: MaterialTextureChannel::R,
        u: Some("scroll".into()),
        v: None,
    };
    assert!(graph.nodes[3]
        .kind
        .set_input(MaterialPort::B, Some("arrow".into())));
    graph.nodes.push(node(
        "shade",
        MaterialNodeKind::Mix {
            a: Some("base".into()),
            b: Some("base".into()),
            weight: Some("arrow".into()),
        },
    ));
    assert!(graph.nodes[6]
        .kind
        .set_input(MaterialPort::Color, Some("shade".into())));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("scroll"));
    assert_eq!(error.port, Some(MaterialPort::B));
    assert!(error.message.contains("makes a cycle"), "{error}");
    assert!(serde_json::from_value::<MaterialGraph>(json!({"nodes":[{
        "id":"bad","position":[0,0],"kind":{"type":"sample_texture","slot":"c","channel":"r"}
    }]}))
    .is_err());
    assert!(serde_json::from_value::<MaterialGraph>(json!({"nodes":[{
        "id":"bad","position":[0,0],"kind":{"type":"uv_v","value":1}
    }]}))
    .is_err());
}

#[test]
fn material_graph_sampling_material_round_trips_and_refuses_terrain_layers() {
    let mut material = OpaqueMaterial {
        shader_textures: vec![crate::ShaderTexture {
            texture: Some("arrow".into()),
            linear: false,
        }],
        ..OpaqueMaterial::default()
    };
    material
        .set_material_graph(scrolling_arrows("color", true))
        .unwrap();
    material.validate().unwrap();
    let asset = MaterialSource::new(material.clone()).unwrap();
    let bytes = asset.write_json().unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(saved["material"].get("surface_shader").is_none());
    assert_eq!(
        saved["material"]["material_graph"]["nodes"][4]["kind"],
        json!({"type":"sample_texture","slot":"a","channel":"color","u":"u","v":"scroll"})
    );
    let reopened = MaterialSource::read_json(&bytes).unwrap();
    assert_eq!(reopened.material(), &material);
    assert_eq!(reopened.write_json().unwrap(), bytes);
    assert_eq!(
        reopened
            .material()
            .material_graph
            .as_ref()
            .unwrap()
            .texture_uses(),
        [true, false]
    );

    // Terrain layers use the same bindings as the graph's texture slots.
    let mut terrain = OpaqueMaterial {
        terrain_layers: vec!["grass".into()],
        ..OpaqueMaterial::default()
    };
    terrain.set_material_graph(stripes()).unwrap();
    terrain.validate().unwrap();
    let error = terrain
        .set_material_graph(scrolling_arrows("color", false))
        .unwrap_err();
    assert!(
        error.message.contains("terrain_layers and shader_textures"),
        "{error}"
    );
    let mut layered = material.clone();
    layered.shader_textures.clear();
    layered.terrain_layers = vec!["grass".into()];
    let error = layered.validate().unwrap_err().to_string();
    assert!(
        error.contains("terrain_layers and shader_textures"),
        "{error}"
    );
    let mut saved = saved;
    saved["material"]
        .as_object_mut()
        .unwrap()
        .remove("shader_textures");
    saved["material"]["terrain_layers"] = json!(["grass"]);
    assert!(MaterialSource::read_json(&serde_json::to_vec(&saved).unwrap()).is_err());
}

/// `stripes()` with the band also driving emission, roughness, metallic
/// and opacity through their own nodes.
fn all_outputs() -> MaterialGraph {
    let mut graph = stripes();
    graph.nodes.extend([
        node(
            "glow",
            MaterialNodeKind::Color {
                value: [2.0, 1.0, 0.0],
            },
        ),
        node(
            "glow-band",
            MaterialNodeKind::Mix {
                a: Some("dark".into()),
                b: Some("glow".into()),
                weight: Some("band".into()),
            },
        ),
        node(
            "wet",
            MaterialNodeKind::Multiply {
                a: Some("band".into()),
                b: Some("threshold".into()),
            },
        ),
        node(
            "fade",
            MaterialNodeKind::Float {
                value: 0.25,
                parameter: Some("fade".into()),
            },
        ),
    ]);
    let out = graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "out")
        .unwrap();
    out.kind = MaterialNodeKind::Output {
        color: Some("paint".into()),
        emission: Some("glow-band".into()),
        roughness: Some("wet".into()),
        metallic: Some("band".into()),
        opacity: Some("fade".into()),
    };
    graph
}

fn function<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no {name} in {source}"));
    let end = source[start..].find("\n}\n").unwrap() + start + 3;
    &source[start..end]
}

const OPTIONAL_OUTPUTS: [MaterialPort; 4] = [
    MaterialPort::Emission,
    MaterialPort::Roughness,
    MaterialPort::Metallic,
    MaterialPort::Opacity,
];

#[test]
fn material_graph_outputs_emit_one_function_each_with_their_own_nodes() {
    let colour_only = stripes().emit_wgsl().unwrap();
    assert_eq!(colour_only.matches("fn ").count(), 1);
    let source = all_outputs().emit_wgsl().unwrap();
    // Base Color comes first, unchanged, so its parameter lanes stay put.
    assert!(source.starts_with(
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, fade: f32, speed: f32) -> vec3<f32> {\n"
    ));
    for (name, kind) in [
        ("emission", "vec3<f32>"),
        ("roughness", "f32"),
        ("metallic", "f32"),
        ("alpha", "f32"),
    ] {
        let body = function(&source, name);
        assert!(
            body.starts_with(&format!(
                "fn {name}(base: {kind}, uv: vec2<f32>, world: vec3<f32>, time: f32, fade: f32, speed: f32) -> {kind} {{\n"
            )),
            "{body}"
        );
    }
    // The band's nodes are shared: each function that needs them has them.
    for name in ["surface", "emission", "roughness", "metallic"] {
        assert!(function(&source, name).contains("= fract("), "{name}");
        assert!(function(&source, name).contains("= step("), "{name}");
    }
    // Opacity reads only its parameter; Metallic does not mix colours.
    assert_eq!(
        function(&source, "alpha"),
        "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, fade: f32, speed: f32) -> f32 {\n    let graph_node_0: f32 = fade;\n    let graph_node_1: f32 = graph_node_0;\n    return graph_node_1;\n}\n"
    );
    assert!(!function(&source, "metallic").contains("mix("));
    assert!(function(&source, "emission").contains("vec3<f32>(2.0, 1.0, 0.0)"));
    assert!(!function(&source, "emission").contains("1.0, 0.55, 0.02"));

    // Each output alone emits Base Color and that one function.
    for port in OPTIONAL_OUTPUTS {
        let mut graph = all_outputs();
        let out = graph
            .nodes
            .iter_mut()
            .find(|node| node.id == "out")
            .unwrap();
        let keep = out.kind.input(port).map(str::to_owned);
        for other in OPTIONAL_OUTPUTS {
            assert!(out.kind.set_input(other, None));
        }
        assert!(out.kind.set_input(port, keep));
        let alone = graph.emit_wgsl().unwrap();
        assert_eq!(alone.matches("\nfn ").count(), 1, "{alone}");
        assert!(alone.starts_with("fn surface("));
        let name = OUTPUT_FUNCTIONS
            .iter()
            .find(|(known, _)| *known == port)
            .unwrap()
            .1;
        assert!(alone.contains(&format!("fn {name}(")), "{alone}");
        OpaqueMaterial::default().set_material_graph(graph).unwrap();
    }
    let mut material = OpaqueMaterial::default();
    material.set_material_graph(all_outputs()).unwrap();
    assert_eq!(material.shader_parameters["fade"], [0.25, 0.0, 0.0, 0.0]);
    assert_eq!(
        material
            .material_graph
            .as_ref()
            .unwrap()
            .scalar_parameters()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        ["fade", "speed"]
    );
}

#[test]
fn material_graph_outputs_check_types_names_and_the_code_budget() {
    // A colour cannot drive a Float output, and the error names the input.
    let mut graph = stripes();
    let out = graph.nodes.last_mut().unwrap();
    assert!(out
        .kind
        .set_input(MaterialPort::Roughness, Some("dark".into())));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.node.as_deref(), Some("out"));
    assert_eq!(error.port, Some(MaterialPort::Roughness));
    assert!(error.message.contains("needs a Float"), "{error}");
    assert!(error.to_string().contains("Roughness"), "{error}");
    let mut graph = stripes();
    let out = graph.nodes.last_mut().unwrap();
    assert!(out
        .kind
        .set_input(MaterialPort::Emission, Some("band".into())));
    assert_eq!(
        graph.emit_wgsl().unwrap_err().port,
        Some(MaterialPort::Emission)
    );
    // Base Color stays required.
    let mut graph = all_outputs();
    let out = graph
        .nodes
        .iter_mut()
        .find(|node| node.id == "out")
        .unwrap();
    assert!(out.kind.set_input(MaterialPort::Color, None));
    let error = graph.emit_wgsl().unwrap_err();
    assert_eq!(error.port, Some(MaterialPort::Color));
    assert!(error.message.contains("Connect a Color"), "{error}");
    let mut graph = stripes();
    graph.nodes.push(node(
        "second",
        MaterialNodeKind::Output {
            color: None,
            emission: None,
            roughness: None,
            metallic: None,
            opacity: None,
        },
    ));
    assert!(graph
        .emit_wgsl()
        .unwrap_err()
        .message
        .contains("just one Output"));

    // The material function names cannot name a parameter.
    for reserved in [
        "surface",
        "emission",
        "roughness",
        "metallic",
        "alpha",
        "normal",
    ] {
        let mut graph = stripes();
        graph.nodes[3].kind = MaterialNodeKind::Float {
            value: 1.0,
            parameter: Some(reserved.into()),
        };
        assert!(graph.emit_wgsl().is_err(), "{reserved}");
    }

    // A chain that fits once exceeds the budget when two outputs share it.
    let mut graph = MaterialGraph::default();
    graph.nodes.push(node(
        "weight",
        MaterialNodeKind::Float {
            value: 0.5,
            parameter: None,
        },
    ));
    let mut previous = "base".to_owned();
    for i in 0..60 {
        let id = format!("mix-{i}");
        graph.nodes.push(node(
            &id,
            MaterialNodeKind::Mix {
                a: Some("base".into()),
                b: Some(previous),
                weight: Some("weight".into()),
            },
        ));
        previous = id;
    }
    assert!(graph.nodes[1]
        .kind
        .set_input(MaterialPort::Color, Some(previous.clone())));
    assert!(graph.emit_wgsl().unwrap().len() < MAX_SURFACE_SHADER_BYTES);
    assert!(graph.nodes[1]
        .kind
        .set_input(MaterialPort::Emission, Some(previous)));
    assert!(graph.emit_wgsl().unwrap_err().message.contains("8 KiB"));
}

#[test]
fn material_graph_outputs_round_trip_and_old_graphs_resave_unchanged() {
    // A graph saved before the new inputs existed writes the same bytes.
    let bytes = br#"{"nodes":[{"id":"base","position":[0.0,0.0],"kind":{"type":"base_color"}},{"id":"output","position":[250.0,0.0],"kind":{"type":"output","color":"base"}}]}"#;
    let graph: MaterialGraph = serde_json::from_slice(bytes).unwrap();
    assert_eq!(graph, MaterialGraph::default());
    assert_eq!(serde_json::to_vec(&graph).unwrap(), bytes);
    let saved = serde_json::to_vec(&stripes()).unwrap();
    assert!(!String::from_utf8_lossy(&saved).contains("emission"));

    let mut material = OpaqueMaterial::default();
    material.set_material_graph(all_outputs()).unwrap();
    let asset = MaterialSource::new(material.clone()).unwrap();
    let bytes = asset.write_json().unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let out = saved["material"]["material_graph"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "out")
        .unwrap();
    assert_eq!(
        out["kind"],
        json!({"type":"output","color":"paint","emission":"glow-band","roughness":"wet","metallic":"band","opacity":"fade"})
    );
    let reopened = MaterialSource::read_json(&bytes).unwrap();
    assert_eq!(reopened.material(), &material);
    assert_eq!(reopened.write_json().unwrap(), bytes);
}
