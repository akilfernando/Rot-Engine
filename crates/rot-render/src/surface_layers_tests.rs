use super::*;
use crate::material_shader::composed_with_surface;
use crate::shader_variant::{authored_surface_shader, resolve_material_shader, resolved_materials};
use crate::{surface_shader, surface_shader_variant, LocalVariant};
use rot_scene::MaterialResponse;
use std::collections::BTreeMap;
use std::sync::Arc;

const PAINT: &str = "
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    return base * fresnel(world, 2.0);
}
fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return tangent_to_world(base, vec3<f32>(0.0, 0.0, 1.0));
}
";
const COATED: &str = "
fn clear_coat(base: f32, uv: vec2<f32>, world: vec3<f32>, time: f32, wet: f32) -> f32 {
    return base * wet;
}
";

fn material(height: bool, coat: bool, maps: bool) -> OpaqueMaterial {
    OpaqueMaterial {
        height_texture: height.then(|| "h".into()),
        coat: if coat { 0.5 } else { 0.0 },
        coat_texture: (coat && maps).then(|| "c".into()),
        coat_roughness_texture: (coat && maps).then(|| "r".into()),
        response: MaterialResponse::dielectric(),
        ..Default::default()
    }
}

fn valid(shader: &str) -> wgpu::naga::Module {
    let module = wgpu::naga::front::wgsl::parse_str(shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    module
}

/// Every form of either feature is a valid shader, with every local
/// lighting and beside a material function, and binds nothing the surface
/// shader does not.
#[test]
fn every_form_is_valid_and_binds_nothing_new() {
    let bindings = |module: &wgpu::naga::Module| -> Vec<_> {
        module
            .global_variables
            .iter()
            .filter_map(|(_, variable)| variable.binding.as_ref())
            .map(|binding| (binding.group, binding.binding))
            .collect()
    };
    for variant in LocalVariant::ALL {
        let surface = surface_shader_variant(variant);
        let plain = bindings(&valid(surface));
        for (height, coat, maps) in [
            (true, false, false),
            (false, true, false),
            (false, true, true),
            (true, true, true),
        ] {
            for source in [None, Some(PAINT)] {
                let mut material = material(height, coat, maps);
                material.surface_shader = source.map(Into::into);
                let source = resolve_material_shader(&material, None).unwrap();
                let shader = composed_with_surface(&source, surface).unwrap();
                assert_eq!(bindings(&valid(&shader)), plain, "{variant:?}");
                assert_eq!(shader.contains("fn rot_height_shift("), height);
                assert_eq!(shader.contains("fn rot_coated_response("), coat);
                assert!(!shader.contains(COAT_HOOK) && !shader.contains("ROT_COAT_BRDF"));
            }
        }
    }
}

/// A material with neither compiles what it did: no source for one without
/// a shader and the very same source for one with.
#[test]
fn a_material_with_neither_keeps_its_source_and_its_key() {
    for terrain in [false, true] {
        let mut plain = material(false, false, false);
        plain.coat_texture = Some("kept while Coat is 0".into());
        if terrain {
            plain.terrain_layers = vec!["grass".into()];
            plain.coat = 1.0;
        }
        assert!(resolve_material_shader(&plain, None).is_none());
        assert_eq!(values(&plain), [0; 3]);
        assert_eq!(map(&plain, 0), None);
        let source: Arc<str> = PAINT.into();
        plain.surface_shader = Some(Arc::clone(&source));
        let resolved = resolve_material_shader(&plain, None).unwrap();
        assert!(Arc::ptr_eq(&source, &resolved));
        assert!(resolved_materials(&BTreeMap::from([("m".into(), plain)]), None).is_empty());
    }
    assert!(matches!(
        SurfaceLayers::default().apply(surface_shader()),
        Cow::Borrowed(text) if text == surface_shader()
    ));
}

#[test]
fn the_closing_comment_names_what_a_material_draws_with() {
    for (height, coat, maps, expected) in [
        (true, false, true, " +height"),
        (false, true, false, " +coat"),
        (
            true,
            true,
            true,
            " +height +coat +coat-map +coat-roughness-map",
        ),
    ] {
        let layers = SurfaceLayers::of(&material(height, coat, maps));
        assert_eq!(layers.comment(), expected);
        assert_eq!(SurfaceLayers::read(expected), layers);
    }
    // Two materials with the same features share one source, whatever their
    // values, and so one set of pipelines.
    let coated = material(false, true, false);
    let deeper = OpaqueMaterial {
        coat: 0.9,
        coat_roughness: 0.6,
        ..coated.clone()
    };
    let [a, b] = [&coated, &deeper].map(|m| resolve_material_shader(m, None).unwrap());
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(authored_surface_shader(&a), "");
    assert_ne!(values(&coated), values(&deeper));
}

/// Zero reaches the shader as zero, though a key's zero stands for 1.
#[test]
fn values_keep_a_zero_from_reading_as_one() {
    let mut coated = material(false, true, false);
    coated.coat_roughness = 0.0;
    let words = values(&coated);
    assert!(words.iter().all(|word| *word != 0));
    assert_eq!(words.map(f32::from_bits), [0.0, 0.5, 0.0]);
    let sunk = material(true, false, false);
    assert_eq!(
        values(&sunk).map(f32::from_bits),
        [
            rot_scene::DEFAULT_HEIGHT,
            0.0,
            rot_scene::DEFAULT_COAT_ROUGHNESS
        ]
    );
}

/// A `clear_coat` function turns the coat on by itself, reads its
/// parameters, and its result is held within 0 and 1.
#[test]
fn a_clear_coat_function_makes_a_coat() {
    let mut wet = material(false, false, false);
    wet.surface_shader = Some(COATED.into());
    assert_eq!(f32::from_bits(values(&wet)[1]), 0.0);
    let source = resolve_material_shader(&wet, None).unwrap();
    let shader = composed_with_surface(&source, surface_shader()).unwrap();
    valid(&shader);
    assert!(shader.contains(
        "coat = clamp(rot_material_coat(coat, v.uv, v.world_position, lighting.ambient.w, material_parameters[0].x), 0.0, 1.0);"
    ));
    // Checked on its own, as the editor checks a source it is given.
    crate::material_shader::validate_surface_shader(COATED).unwrap();
    let error = crate::material_shader::validate_surface_shader(
        "fn clear_coat(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> f32 { return 1.0; }",
    )
    .unwrap_err();
    assert!(error.contains("fn clear_coat(base: f32"), "{error}");
}
