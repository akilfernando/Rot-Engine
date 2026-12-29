//! The built-in decal shader passes the creator shader contract, reads the
//! opaque scene's depth and its own texture, and composes into a module
//! Naga accepts for single-sample and multisampled targets.
use rot_scene::decal::{Decal, DECAL_SHADER};

use crate::material_shader::{surface_shader_builtins, surface_shader_texture_uses};
use crate::{surface_shader_parameters, validate_surface_shader, ShaderParameterKind};

#[test]
fn the_decal_shader_passes_the_material_shader_contract() {
    validate_surface_shader(DECAL_SHADER).unwrap();
    let declared: Vec<_> = surface_shader_parameters(DECAL_SHADER)
        .unwrap()
        .into_iter()
        .map(|parameter| (parameter.name, parameter.kind))
        .collect();
    assert_eq!(declared, [("decal".to_owned(), ShaderParameterKind::Vec4)]);
    // Every value the material sets is one the shader declares.
    let material = Decal::default().material();
    assert!(material
        .shader_parameters
        .keys()
        .all(|name| declared.iter().any(|(declared, _)| declared == name)));
    // It reads the opaque scene, so a frame with a decal splits its pass,
    // and it reads its texture as texture_a, so the material binds it.
    assert!(crate::material_shader::surface_shader_reads_depth(
        DECAL_SHADER
    ));
    assert_eq!(
        surface_shader_builtins(DECAL_SHADER).unwrap(),
        ["scene_position", "object_position", "texture_a_grad"]
    );
    assert_eq!(
        surface_shader_texture_uses(Some(DECAL_SHADER)),
        [true, false]
    );
    // Its position function makes its box a volume: back faces, untested.
    assert!(crate::material_shader::surface_shader_moves_position(
        DECAL_SHADER
    ));
}

#[test]
fn the_position_function_moves_the_point_lit_before_any_other() {
    let shader = crate::material_shader::composed_for_tests(DECAL_SHADER).unwrap();
    let position = shader
        .find("v.world_position = rot_material_position(v.world_position, v.uv, v.world_position);")
        .expect("the position call");
    let alpha = shader
        .find("rot_material_alpha(out_alpha, v.uv, v.world_position, material_parameters[0])")
        .expect("the alpha call");
    let sampled = shader.find("let sampled_rgba").unwrap();
    assert!(position < sampled && sampled < alpha);
    for samples in [1, 4] {
        let source = crate::scene_pipeline::with_depth_declaration(&shader, samples);
        let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{samples}x: {}", error.emit_to_string(&source)));
    }
}

#[test]
fn a_shader_without_a_position_function_lights_the_drawn_point() {
    let plain = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }";
    let shader = crate::material_shader::composed_for_tests(plain).unwrap();
    assert!(!shader.contains("rot_material_position("));
    assert!(!crate::material_shader::surface_shader_moves_position(
        plain
    ));
    assert!(!crate::material_shader::surface_shader_reads_depth(plain));
    // The builtins check their argument types like any call.
    for (source, expected) in [
        (
            "fn position(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return scene_position(world, 1.0); }",
            "scene_position",
        ),
        (
            "fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return texture_a_grad(uv, uv).a; }",
            "texture_a_grad",
        ),
        (
            "fn position(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec2<f32> { return uv; }",
            "fn position(base: vec3<f32>",
        ),
    ] {
        let error = validate_surface_shader(source).expect_err(source);
        assert!(error.contains(expected), "expected {expected:?}: {error}");
    }
}

/// A decal with a Normal Map reads it as `texture_b` with the gradients
/// `texture_a` uses, takes the Normal Strength in the `decal` parameter's
/// z, and composes for both target kinds. Shadow passes, which see every
/// shader with an alpha function, define the new builtin too.
#[test]
fn the_normal_map_shader_reads_texture_b_and_composes() {
    let source = rot_scene::decal::decal_normal_shader();
    validate_surface_shader(source).unwrap();
    let declared: Vec<_> = surface_shader_parameters(source)
        .unwrap()
        .into_iter()
        .map(|parameter| (parameter.name, parameter.kind))
        .collect();
    assert_eq!(declared, [("decal".to_owned(), ShaderParameterKind::Vec4)]);
    assert_eq!(
        surface_shader_builtins(source).unwrap(),
        [
            "scene_position",
            "object_position",
            "texture_a_grad",
            "texture_b_grad"
        ]
    );
    assert_eq!(surface_shader_texture_uses(Some(source)), [true, true]);
    assert!(crate::material_shader::surface_shader_reads_depth(source));
    assert!(crate::material_shader::surface_shader_moves_position(
        source
    ));
    let shader = crate::material_shader::composed_for_tests(source).unwrap();
    assert!(
        shader.contains("rot_material_normal(n, v.uv, v.world_position, material_parameters[0])")
    );
    assert!(shader.contains("fn rot_texture_b_grad("));
    for samples in [1, 4] {
        let composed = crate::scene_pipeline::with_depth_declaration(&shader, samples);
        let module = wgpu::naga::front::wgsl::parse_str(&composed).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|error| panic!("{samples}x: {}", error.emit_to_string(&composed)));
    }
    let shadow = crate::material_shader::shadow_mask_shader(source).expect("an alpha function");
    assert!(shadow.contains("fn rot_texture_b_grad("));
    let module = wgpu::naga::front::wgsl::parse_str(&shadow).unwrap();
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("shadow: {}", error.emit_to_string(&shadow)));
    // A creator's own shader may call it too; a source that does not
    // mention it checks as before.
    let own = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_b_grad(uv, vec2<f32>(0.01, 0.0), vec2<f32>(0.0, 0.01)).rgb; }";
    assert_eq!(surface_shader_texture_uses(Some(own)), [false, true]);
    let wrong = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return texture_b_grad(uv, uv).rgb; }";
    let error = validate_surface_shader(wrong).expect_err(wrong);
    assert!(error.contains("texture_b_grad"), "{error}");
}
