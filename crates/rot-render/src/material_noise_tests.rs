//! The noise builtins `gradient_noise` and `cell_noise`: which functions may
//! call them, what they add to the main and shadow passes, and how a misuse
//! is refused.
use super::*;

const HEAD: &str = "base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>";
const SCALAR_HEAD: &str = "base: f32, uv: vec2<f32>, world: vec3<f32>";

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

#[test]
fn noise_works_in_every_function_and_vertex_offset() {
    let calls = "let g = gradient_noise(uv * 4.0); let c = cell_noise(world.xz);";
    let source = format!(
        "fn surface({HEAD}) -> vec3<f32> {{ {calls} return base * g + vec3(c); }}\n\
         fn emission({HEAD}, time: f32) -> vec3<f32> {{ return base * gradient_noise(uv + vec2(time)); }}\n\
         fn roughness({SCALAR_HEAD}) -> f32 {{ {calls} return base * g * c; }}\n\
         fn metallic({SCALAR_HEAD}) -> f32 {{ return cell_noise(uv * 3.0); }}\n\
         fn normal({HEAD}) -> vec3<f32> {{ {calls} return base + vec3(g, c, 0.0); }}\n\
         fn alpha({SCALAR_HEAD}) -> f32 {{ return step(0.5, gradient_noise(uv * 2.0)); }}\n\
         fn position({HEAD}) -> vec3<f32> {{ {calls} return world + vec3(g); }}\n\
         fn vertex_offset({HEAD}, time: f32) -> vec3<f32> {{ return vec3<f32>(0.0, gradient_noise(world.xz + vec2(time)) * 0.1 + cell_noise(uv) * 0.0, 0.0); }}"
    );
    assert_eq!(
        surface_shader_builtins(&source).unwrap(),
        [GRADIENT_NOISE, CELL_NOISE]
    );
    assert!(moves_vertices(&source));
    let shader = composed(&source).unwrap();
    assert_valid_module(&shader);
    // One engine definition of each, after the authored functions.
    assert_eq!(shader.matches("fn rot_gradient_noise(").count(), 1);
    assert_eq!(shader.matches("fn rot_cell_noise(").count(), 1);
    assert!(shader.ends_with(NOISE_FUNCTIONS));
    assert!(shader.contains("world_pos += clamp(rot_material_vertex_offset("));
    // The shadow pass moves vertices by the same noise, so it defines it.
    let shadow = shadow_mask_shader(&source).unwrap();
    assert!(shadow.contains("world += clamp(rot_material_vertex_offset("));
    assert!(shadow.ends_with(NOISE_FUNCTIONS));
    assert_valid_module(&shadow);
    // Every local variant composes with it.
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

#[test]
fn noise_is_added_only_where_a_function_calls_it() {
    // Named only in a comment, or not at all: nothing is added, and the
    // shadow pass of a vertex function without noise has none.
    for source in [
        format!(
            "// gradient_noise and cell_noise\nfn surface({HEAD}) -> vec3<f32> {{ return base; }}"
        ),
        format!("fn vertex_offset({HEAD}) -> vec3<f32> {{ return vec3<f32>(0.0, uv.x, 0.0); }}"),
    ] {
        assert!(surface_shader_builtins(&source).unwrap().is_empty());
        let shader = composed(&source).unwrap();
        assert!(!shader.contains("rot_gradient_noise"), "{source}");
        assert!(!shader.contains("rot_noise_mix"), "{source}");
        if let Some(shadow) = shadow_mask_shader(&source) {
            assert!(!shadow.contains("rot_noise_mix"), "{source}");
        }
    }
    // Noise in `surface` only: the shadow pass for its vertex function does
    // not call the surface, but every checked function goes there, so the
    // noise is defined for it.
    let source = format!(
        "fn surface({HEAD}) -> vec3<f32> {{ return base * cell_noise(uv); }}\n\
         fn vertex_offset({HEAD}) -> vec3<f32> {{ return vec3<f32>(0.0, uv.x, 0.0); }}"
    );
    let shadow = shadow_mask_shader(&source).unwrap();
    assert!(shadow.ends_with(NOISE_FUNCTIONS));
    assert_valid_module(&shadow);
}

#[test]
fn each_misuse_of_the_noise_builtins_is_refused_with_its_signature() {
    for (call, name) in [
        ("gradient_noise(uv.x)", "gradient_noise"),
        ("cell_noise(world)", "cell_noise"),
        ("gradient_noise(uv, 2.0)", "gradient_noise"),
    ] {
        let source = format!("fn surface({HEAD}) -> vec3<f32> {{ return base * {call}; }}");
        let error = validate_surface_shader(&source).expect_err(&source);
        assert!(
            error.contains(&format!("{name} takes (p: vec2<f32>) and returns f32")),
            "{error}"
        );
    }
    // A parameter may not take a builtin's name.
    let source =
        format!("fn surface({HEAD}, cell_noise: f32) -> vec3<f32> {{ return base * cell_noise; }}");
    let error = validate_surface_shader(&source).expect_err(&source);
    assert!(error.contains("cell_noise"), "{error}");
}

/// The WGSL noise and rot-scene's CPU noise share these constants; the GPU
/// probe compares the values the two give.
#[test]
fn the_wgsl_noise_uses_the_cpu_noise_constants() {
    for constant in [
        "0x9e3779b9u",
        "0x85ebca6bu",
        "0x7feb352du",
        "0x846ca68bu",
        "65536.0",
        "1000000.0",
    ] {
        assert!(NOISE_FUNCTIONS.contains(constant), "{constant}");
    }
    assert_eq!(rot_scene::material_noise::NOISE_LIMIT, 1_000_000.0);
}
