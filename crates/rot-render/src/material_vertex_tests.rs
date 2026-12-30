//! The `vertex_offset` function: how it composes into the main and shadow
//! passes, what the checker refuses in it, and what a source without it
//! keeps.
use super::*;

const HEAD: &str = "base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>";

fn assert_valid_module(shader: &str) {
    let module = wgpu::naga::front::wgsl::parse_str(shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
}

/// The text of `emit_vertex`, from its signature to the next function.
fn emit_vertex(shader: &str) -> &str {
    let start = shader.find("fn emit_vertex(").expect("emit_vertex");
    let end = shader[start..].find("\nfn ").expect("a function follows");
    &shader[start..start + end]
}

#[test]
fn a_source_without_vertex_offset_composes_the_surface_unchanged_and_casts_as_before() {
    let sources = [
        include_str!("../../../examples/content/material-shader/stripes.wgsl").to_owned(),
        include_str!("../../../examples/content/material-shader/painted-stripes.wgsl").to_owned(),
        include_str!("../../../examples/content/material-shader/flow.wgsl").to_owned(),
        include_str!("../../../examples/content/material-shader/rim.wgsl").to_owned(),
        // Naming the function in a comment is not declaring it.
        format!("// no vertex_offset here\nfn surface({HEAD}) -> vec3<f32> {{ return base; }}"),
    ];
    for source in &sources {
        let shader = composed(source).unwrap();
        assert_eq!(
            emit_vertex(&shader),
            emit_vertex(surface_shader()),
            "{source}"
        );
        assert!(!shader.contains("rot_material_vertex_offset"), "{source}");
        assert!(!surface_shader_moves_vertices(source), "{source}");
        assert!(!moves_vertices(source), "{source}");
        // Without alpha or vertex_offset there is no material shadow
        // pipeline: the stock ones cast.
        assert!(shadow_mask_shader(source).is_none(), "{source}");
    }
    // A Mask alpha function keeps its shadow cutout, with no vertex call.
    let dissolve = include_str!("../../../examples/content/material-shader/dissolve.wgsl");
    let shadow = shadow_mask_shader(dissolve).unwrap();
    assert!(!shadow.contains(SHADOW_VERTEX_HOOK));
    assert!(!shadow.contains("world +="));
    assert!(shadow.contains("clamp(rot_material_alpha(alpha,"));
}

#[test]
fn vertex_offset_moves_the_vertex_after_skinning_and_wind_held_within_a_metre() {
    let sway = format!(
        "fn vertex_offset({HEAD}, time: f32, amount: f32) -> vec3<f32> {{\n    let lean = sin(time * 2.0 + world.x) * amount * base.y;\n    return vec3<f32>(lean, 0.0, 0.0);\n}}\nfn surface({HEAD}, amount: f32) -> vec3<f32> {{ return base * amount; }}"
    );
    let still =
        format!("fn vertex_offset({HEAD}) -> vec3<f32> {{ return vec3<f32>(0.0, 5.0, 0.0); }}");
    for (source, arguments) in [
        (
            sway.as_str(),
            "world_pos, lighting.ambient.w, material_parameters[0].x)",
        ),
        (still.as_str(), "world_pos)"),
    ] {
        assert!(surface_shader_moves_vertices(source));
        assert!(moves_vertices(source));
        let shader = composed(source).unwrap();
        let call = format!(
            "    world_pos += clamp(rot_material_vertex_offset(v.position, vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw, {arguments}, vec3<f32>(-1.0), vec3<f32>(1.0));\n{VERTEX_ANCHOR}"
        );
        assert!(shader.contains(&call), "{source}\n{}", emit_vertex(&shader));
        // After skinning and foliage wind have placed the vertex.
        let vertex = emit_vertex(&shader);
        assert!(vertex.find("foliage_sway(").unwrap() < vertex.find("world_pos +=").unwrap());
        assert!(vertex.find("skin_mat * vec4").unwrap() < vertex.find("world_pos +=").unwrap());
        assert_valid_module(&shader);
        // The shadow pass moves the same vertex by the same function, with
        // its own clock, and keeps the built-in cutout for Mask.
        let shadow = shadow_mask_shader(source).unwrap();
        assert!(
            shadow.contains(&format!(
                "world += clamp(rot_material_vertex_offset(v.position, vec2<f32>(v.uv.x, 1.0 - v.uv.y) * inst.uv_transform.xy + inst.uv_transform.zw, {})",
                arguments
                    .replace("world_pos", "world")
                    .replace("lighting.ambient.w", "sun_shadow.parameters.w")
                    .trim_end_matches(')')
            )),
            "{shadow}"
        );
        assert!(shadow.contains("if v.alpha_params.y >= 0.0 && alpha < v.alpha_params.y {"));
        assert!(
            shadow.find("world +=").unwrap()
                < shadow
                    .find("out.position = sun_shadow.view_projection")
                    .unwrap()
        );
        assert_valid_module(&shadow);
    }
    // Every local variant carries the anchor and stays a valid module.
    for variant in crate::LocalVariant::ALL {
        let shader = composed_with_surface(&still, crate::surface_shader_variant(variant)).unwrap();
        assert!(shader.contains("world_pos += clamp(rot_material_vertex_offset("));
        assert_valid_module(&shader);
    }
}

#[test]
fn an_engine_call_inside_vertex_offset_is_refused_by_name_and_line() {
    for (name, read) in [
        ("base_texture", "base_texture(uv).rgb"),
        ("texture_a", "texture_a(uv).rgb"),
        ("scene_depth", "vec3(scene_depth(world))"),
        ("object_position", "object_position(world)"),
        ("view_direction", "view_direction(world)"),
        ("fresnel", "vec3(fresnel(world, 2.0))"),
    ] {
        let source = format!(
            "fn surface({HEAD}) -> vec3<f32> {{ return base; }}\nfn vertex_offset({HEAD}) -> vec3<f32> {{\n    let moved = {read};\n    return moved;\n}}"
        );
        let error = validate_surface_shader(&source).expect_err(&source);
        // Line 3 holds the call; the column is where Naga places it.
        assert!(error.starts_with("surface shader at 3:"), "{error}");
        assert!(
            error.contains(&format!(": vertex_offset cannot call {name}:")),
            "{error}"
        );
        assert!(!surface_shader_moves_vertices(&source));
        assert!(!moves_vertices(&source));
    }
    // Calls are per function: another function of the same source may.
    let source = format!(
        "fn surface({HEAD}) -> vec3<f32> {{ return base_texture(uv).rgb; }}\nfn vertex_offset({HEAD}) -> vec3<f32> {{ return vec3<f32>(0.0, uv.x, 0.0); }}"
    );
    validate_surface_shader(&source).unwrap();
    assert_eq!(surface_shader_builtins(&source).unwrap(), ["base_texture"]);
    // The signature is checked like the others.
    let error = validate_surface_shader(&format!(
        "fn vertex_offset({HEAD}) -> f32 {{ return base.x; }}"
    ))
    .unwrap_err();
    assert!(
        error.contains(
            "expected fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32>"
        ),
        "{error}"
    );
}

#[test]
fn a_graph_vertex_offset_passes_the_contract_and_moves_vertices() {
    use rot_scene::{MaterialGraph, MaterialNode, MaterialNodeKind as K, MaterialPort};
    let id = |id: &str| Some(id.to_owned());
    let nodes = [
        ("base", K::BaseColor),
        ("height", K::WorldY),
        ("time", K::Time),
        ("wave", K::Sine { value: id("time") }),
        (
            "lean",
            K::Multiply {
                a: id("height"),
                b: id("wave"),
            },
        ),
        (
            "still",
            K::Color {
                value: [0.0; 3],
                parameter: None,
            },
        ),
        (
            "along-x",
            K::Color {
                value: [0.2, 0.0, 0.0],
                parameter: None,
            },
        ),
        (
            "sway",
            K::Mix {
                a: id("still"),
                b: id("along-x"),
                weight: id("lean"),
            },
        ),
        (
            "out",
            K::Output {
                color: id("base"),
                emission: None,
                roughness: None,
                metallic: None,
                opacity: None,
                vertex_offset: None,
                coat: None,
                normal: None,
            },
        ),
    ];
    let mut graph = MaterialGraph {
        nodes: nodes
            .into_iter()
            .map(|(id, kind)| MaterialNode {
                id: id.into(),
                position: [0.0; 2],
                kind,
            })
            .collect(),
    };
    let mut material = rot_scene::OpaqueMaterial::default();
    material.set_material_graph(graph.clone()).unwrap();
    assert!(!moves_vertices(material.surface_shader.as_deref().unwrap()));
    let out = graph.nodes.last_mut().unwrap();
    out.kind
        .set_input(MaterialPort::VertexOffset, Some("sway".into()));
    material.set_material_graph(graph).unwrap();
    let source = material.surface_shader.clone().unwrap();
    validate_surface_shader(&source).unwrap();
    assert!(moves_vertices(&source));
    let shader = composed(&source).unwrap();
    assert!(
        shader.contains("world_pos += clamp(rot_material_vertex_offset(v.position, "),
        "{source}"
    );
    assert_valid_module(&shader);
    assert_valid_module(&shadow_mask_shader(&source).unwrap());
}
