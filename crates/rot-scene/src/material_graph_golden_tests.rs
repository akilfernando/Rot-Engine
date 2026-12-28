//! Graphs with only Float parameters compile to the text and values they
//! did before Color parameters existed. The expected text was taken from
//! the compiler as it stood before them (P5B-215).
use super::*;
use serde_json::json;

fn graph() -> MaterialGraph {
    serde_json::from_value(json!({"nodes": [
        {"id":"u","position":[0,0],"kind":{"type":"uv_u"}},
        {"id":"time","position":[0,80],"kind":{"type":"time"}},
        {"id":"bands","position":[0,160],"kind":{"type":"float","value":4.0,"parameter":"bands"}},
        {"id":"speed","position":[0,240],"kind":{"type":"float","value":1.25,"parameter":"speed"}},
        {"id":"u-bands","position":[180,0],"kind":{"type":"multiply","a":"u","b":"bands"}},
        {"id":"t-speed","position":[180,80],"kind":{"type":"multiply","a":"time","b":"speed"}},
        {"id":"phase","position":[360,0],"kind":{"type":"add","a":"u-bands","b":"t-speed"}},
        {"id":"cycle","position":[540,0],"kind":{"type":"fract","value":"phase"}},
        {"id":"band","position":[720,0],"kind":{"type":"step","edge":"edge","value":"cycle"}},
        {"id":"edge","position":[540,110],"kind":{"type":"float","value":0.5,"parameter":"edge"}},
        {"id":"dark","position":[720,100],"kind":{"type":"base_color"}},
        {"id":"amber","position":[720,200],"kind":{"type":"color","value":[1.0,0.55,0.02]}},
        {"id":"paint","position":[900,0],"kind":{"type":"mix","a":"dark","b":"amber","weight":"band"}},
        {"id":"rough","position":[900,200],"kind":{"type":"one_minus","value":"cycle"}},
        {"id":"out","position":[1080,0],"kind":{"type":"output","color":"paint","roughness":"rough"}}
    ]})).unwrap()
}

const EXPECTED: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32, bands: f32, edge: f32, speed: f32) -> vec3<f32> {
    let graph_node_0: vec3<f32> = base;
    let graph_node_1: vec3<f32> = vec3<f32>(1.0, 0.55, 0.02);
    let graph_node_2: f32 = edge;
    let graph_node_3: f32 = uv.x;
    let graph_node_4: f32 = bands;
    let graph_node_5: f32 = graph_node_3 * graph_node_4;
    let graph_node_6: f32 = time;
    let graph_node_7: f32 = speed;
    let graph_node_8: f32 = graph_node_6 * graph_node_7;
    let graph_node_9: f32 = graph_node_5 + graph_node_8;
    let graph_node_10: f32 = fract(graph_node_9);
    let graph_node_11: f32 = step(graph_node_2, graph_node_10);
    let graph_node_12: vec3<f32> = mix(graph_node_0, graph_node_1, graph_node_11);
    let graph_node_13: vec3<f32> = graph_node_12;
    return graph_node_13;
}
fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, bands: f32, edge: f32, speed: f32) -> f32 {
    let graph_node_0: f32 = uv.x;
    let graph_node_1: f32 = bands;
    let graph_node_2: f32 = graph_node_0 * graph_node_1;
    let graph_node_3: f32 = time;
    let graph_node_4: f32 = speed;
    let graph_node_5: f32 = graph_node_3 * graph_node_4;
    let graph_node_6: f32 = graph_node_2 + graph_node_5;
    let graph_node_7: f32 = fract(graph_node_6);
    let graph_node_8: f32 = 1.0 - graph_node_7;
    let graph_node_9: f32 = graph_node_8;
    return graph_node_9;
}
";

#[test]
fn float_parameter_graph_emits_the_same_text_and_values_as_before() {
    let graph = graph();
    let emitted = graph.emit_wgsl().unwrap();
    assert_eq!(emitted, EXPECTED, "{emitted}");
    let mut material = OpaqueMaterial::default();
    material.set_material_graph(graph).unwrap();
    assert_eq!(
        material.shader_parameters,
        BTreeMap::from([
            ("bands".to_owned(), [4.0, 0.0, 0.0, 0.0]),
            ("edge".to_owned(), [0.5, 0.0, 0.0, 0.0]),
            ("speed".to_owned(), [1.25, 0.0, 0.0, 0.0]),
        ])
    );
}
