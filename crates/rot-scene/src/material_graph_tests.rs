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
