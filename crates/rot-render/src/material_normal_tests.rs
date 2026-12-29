//! The `tangent_to_world` builtin and a graph's Normal output: what they
//! add to the main and shadow passes, and where they are refused.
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

const TILT: &str = "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return tangent_to_world(base, vec3<f32>(0.3, 0.0, 1.0)); }";

#[test]
fn tangent_to_world_keeps_the_vertex_tangent_before_any_function_runs() {
    assert_eq!(surface_shader_builtins(TILT).unwrap(), [TANGENT_TO_WORLD]);
    let shader = composed(TILT).unwrap();
    assert_valid_module(&shader);
    assert_eq!(shader.matches("fn rot_tangent_to_world(").count(), 1);
    assert!(shader.ends_with(TANGENT_FUNCTIONS));
    // Kept before the position hook, the first place a function runs.
    let kept = shader
        .find(&format!(
            "{TANGENT_ANCHOR}    material_tangent = v.tangent;\n"
        ))
        .expect("the tangent is kept after the instance");
    assert!(kept < shader.find("let sampled_rgba = textureSample(").unwrap());
    assert!(surface_shader().contains(&format!("{TANGENT_ANCHOR}    // Material position hook")));
    assert!(shader.contains("let authored_n = rot_material_normal(n, v.uv, v.world_position);"));
    // With fresnel, the normal function runs at the shading anchor: after
    // the tangent is kept.
    let with_fresnel = format!(
        "{TILT}\nfn emission({HEAD}) -> vec3<f32> {{ return base * fresnel(world, 2.0); }}"
    );
    let shader = composed(&with_fresnel).unwrap();
    assert_valid_module(&shader);
    assert!(
        shader.find("material_tangent = v.tangent;").unwrap()
            < shader
                .find("material_shading_normal = rot_mapped_normal(")
                .unwrap()
    );
    for variant in [
        crate::LocalVariant::default(),
        crate::LocalVariant {
            reflections: true,
            light_probes: true,
            baked_lighting: true,
            light_shapes: true,
        },
    ] {
        assert_valid_module(
            &composed_with_surface(&with_fresnel, crate::surface_shader_variant(variant)).unwrap(),
        );
    }
    // The shadow pass of a source that also moves vertices defines it
    // without a frame: it returns the normal.
    let moving =
        format!("{TILT}\nfn vertex_offset({HEAD}) -> vec3<f32> {{ return vec3<f32>(0.0); }}");
    let shadow = shadow_mask_shader(&moving).unwrap();
    assert!(shadow.ends_with(TANGENT_SHADOW_FUNCTIONS));
    assert_valid_module(&shadow);
}

#[test]
fn tangent_to_world_is_refused_in_vertex_offset_and_a_misuse_names_its_signature() {
    let source =
        format!("fn vertex_offset({HEAD}) -> vec3<f32> {{ return tangent_to_world(base, base); }}");
    let error = validate_surface_shader(&source).unwrap_err();
    assert!(
        error.contains(": vertex_offset cannot call tangent_to_world:"),
        "{error}"
    );
    let source = format!("fn normal({HEAD}) -> vec3<f32> {{ return tangent_to_world(base); }}");
    let error = validate_surface_shader(&source).unwrap_err();
    assert!(
        error.contains("tangent_to_world takes (normal: vec3<f32>, tangent_space: vec3<f32>)"),
        "{error}"
    );
    // Not named, not added.
    let plain = format!("// tangent_to_world\nfn surface({HEAD}) -> vec3<f32> {{ return base; }}");
    let shader = composed(&plain).unwrap();
    assert!(!shader.contains("material_tangent"));
}

/// A graph whose Output Normal is the Color node "tilt" of `value`, and
/// whose Emission is Fresnel when `rim`.
fn normal_graph(value: [f32; 3], rim: bool) -> rot_scene::MaterialGraph {
    use rot_scene::{MaterialNode, MaterialNodeKind as K};
    let id = |id: &str| Some(id.to_owned());
    let nodes = [
        ("base", K::BaseColor),
        (
            "tilt",
            K::Color {
                value,
                parameter: None,
            },
        ),
        (
            "rim",
            K::Fresnel {
                power: None,
                default_power: 3.0,
            },
        ),
        (
            "glow",
            K::Mix {
                a: id("base"),
                b: id("tilt"),
                weight: id("rim"),
            },
        ),
        (
            "out",
            K::Output {
                color: id("base"),
                emission: if rim { id("glow") } else { None },
                roughness: None,
                metallic: None,
                opacity: None,
                vertex_offset: None,
                coat: None,
                normal: id("tilt"),
            },
        ),
    ];
    rot_scene::MaterialGraph {
        nodes: nodes
            .into_iter()
            .map(|(id, kind)| MaterialNode {
                id: id.into(),
                position: [0.0; 2],
                kind,
            })
            .collect(),
    }
}

#[test]
fn a_graph_normal_output_compiles_to_the_normal_function_through_the_tangent_frame() {
    for rim in [false, true] {
        let mut material = rot_scene::OpaqueMaterial::default();
        material
            .set_material_graph(normal_graph([0.5, 0.5, 1.0], rim))
            .unwrap();
        let source = material.surface_shader.clone().unwrap();
        validate_surface_shader(&source).unwrap();
        assert!(
            source.contains("tangent_to_world(base, graph_node_0 * 2.0 - vec3<f32>(1.0))"),
            "{source}"
        );
        let shader = composed(&source).unwrap();
        assert_valid_module(&shader);
        assert!(shader.contains("material_tangent = v.tangent;"));
        assert!(shader.contains("rot_material_normal("));
    }
}

/// The Belt Crossing sample's puddle ripples by time-scrolled noise through
/// Normal From Height into Normal, and its cobbles by Voronoi; both compile
/// into shaders the renderer accepts in every surface variant.
#[test]
fn belt_crossing_puddle_and_cobbles_compile_with_noise_and_normal_from_height() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/belt-crossing/loading-bay.scene.json")
        .canonicalize()
        .unwrap();
    let scene = rot_scene::component_scene::ComponentScene::open(path).unwrap();
    for (id, calls) in [
        (
            "puddle",
            &[
                "fn normal(",
                "gradient_noise(",
                "surface_point(world, ",
                "time",
            ][..],
        ),
        (
            "cobbles",
            &[
                "fn normal(",
                "fn surface(",
                "cell_noise(",
                "surface_point(world, ",
            ][..],
        ),
    ] {
        let material = &scene.materials[id];
        assert!(material.material_graph.is_some(), "{id}");
        let source = material.surface_shader.as_deref().unwrap();
        for call in calls {
            assert!(source.contains(call), "{id}: {call} in {source}");
        }
        validate_surface_shader(source).unwrap();
        for variant in [
            crate::LocalVariant::default(),
            crate::LocalVariant {
                reflections: true,
                light_probes: true,
                baked_lighting: true,
                light_shapes: true,
            },
        ] {
            assert_valid_module(
                &composed_with_surface(source, crate::surface_shader_variant(variant)).unwrap(),
            );
        }
    }
}

const STEP: &str ="fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return tangent_to_world(base, surface_point(world, vec2<f32>(0.01, 0.0)) - world); }";

#[test]
fn surface_point_keeps_the_normal_with_the_tangent_and_is_refused_in_vertex_offset() {
    assert_eq!(
        surface_shader_builtins(STEP).unwrap(),
        [TANGENT_TO_WORLD, SURFACE_POINT]
    );
    let shader = composed(STEP).unwrap();
    assert_valid_module(&shader);
    assert_eq!(shader.matches("fn rot_surface_point(").count(), 1);
    assert!(shader.contains(&format!(
        "{TANGENT_ANCHOR}    material_tangent = v.tangent;\n    material_surface_normal = safe_unit(normal);\n"
    )));
    let moving =
        format!("{STEP}\nfn vertex_offset({HEAD}) -> vec3<f32> {{ return vec3<f32>(0.0); }}");
    let shadow = shadow_mask_shader(&moving).unwrap();
    assert!(shadow.ends_with(TANGENT_SHADOW_FUNCTIONS));
    assert_valid_module(&shadow);
    let source = format!(
        "fn vertex_offset({HEAD}) -> vec3<f32> {{ return surface_point(world, uv) - world; }}"
    );
    let error = validate_surface_shader(&source).unwrap_err();
    assert!(
        error.contains(": vertex_offset cannot call surface_point:"),
        "{error}"
    );
    let source = format!("fn surface({HEAD}) -> vec3<f32> {{ return surface_point(world, 0.5); }}");
    let error = validate_surface_shader(&source).unwrap_err();
    assert!(
        error.contains("surface_point takes (world: vec3<f32>, offset: vec2<f32>)"),
        "{error}"
    );
}

/// A graph whose Output Normal is Normal From Height over a scrolling
/// noise and a texture, with its Height also read by the roughness.
fn bumpy_graph() -> rot_scene::MaterialGraph {
    use rot_scene::{MaterialNode, MaterialNodeKind as K, MaterialTextureChannel as C};
    let id = |id: &str| Some(id.to_owned());
    let nodes = [
        ("base", K::BaseColor),
        ("wx", K::WorldX),
        ("time", K::Time),
        (
            "scroll",
            K::Add {
                a: id("wx"),
                b: id("time"),
            },
        ),
        (
            "ripple",
            K::GradientNoise {
                u: id("scroll"),
                v: None,
                scale: 4.0,
            },
        ),
        (
            "grain",
            K::SampleTexture {
                slot: rot_scene::MaterialTextureSlot::A,
                channel: C::R,
                u: None,
                v: None,
            },
        ),
        (
            "height",
            K::Multiply {
                a: id("ripple"),
                b: id("grain"),
            },
        ),
        (
            "bump",
            K::NormalFromHeight {
                height: id("height"),
                strength: None,
                default_strength: 0.5,
            },
        ),
        (
            "out",
            K::Output {
                color: id("base"),
                emission: None,
                roughness: id("height"),
                metallic: None,
                opacity: None,
                vertex_offset: None,
                coat: None,
                normal: id("bump"),
            },
        ),
    ];
    rot_scene::MaterialGraph {
        nodes: nodes
            .into_iter()
            .map(|(id, kind)| MaterialNode {
                id: id.into(),
                position: [0.0; 2],
                kind,
            })
            .collect(),
    }
}

#[test]
fn a_normal_from_height_graph_compiles_without_derivatives_after_its_steps() {
    let mut material = rot_scene::OpaqueMaterial::default();
    material.set_material_graph(bumpy_graph()).unwrap();
    let source = material.surface_shader.clone().unwrap();
    validate_surface_shader(&source).unwrap();
    for call in [
        "surface_point(world, ",
        "uv + vec2<f32>(",
        "gradient_noise(",
    ] {
        assert!(source.contains(call), "{call}: {source}");
    }
    assert!(!source.contains("dpdx") && !source.contains("fwidth"));
    let shader = composed(&source).unwrap();
    assert_valid_module(&shader);
    for variant in [
        crate::LocalVariant::default(),
        crate::LocalVariant {
            reflections: true,
            light_probes: true,
            baked_lighting: true,
            light_shapes: true,
        },
    ] {
        assert_valid_module(
            &composed_with_surface(&source, crate::surface_shader_variant(variant)).unwrap(),
        );
    }
}
