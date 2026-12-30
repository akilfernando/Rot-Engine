//! The view builtins `view_direction` and `fresnel`, and the `alpha`
//! function in Mask mode and its shadow pass.
use super::*;

const HEAD: &str = "base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>";
const SCALAR_HEAD: &str = "base: f32, uv: vec2<f32>, world: vec3<f32>";

/// The whole module passes Naga's checks, so a builtin's definition, a
/// call or an anchored insertion with the wrong types fails here.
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

/// Text the view and noise builtins and Mask alpha add to a module.
const ADDED: [&str; 12] = [
    "rot_surface_point",
    "material_surface_normal",
    "rot_view_direction",
    "rot_fresnel",
    "material_shading_normal",
    "rot_mapped_normal",
    "masked_alpha",
    "rot_gradient_noise",
    "rot_cell_noise",
    "rot_noise_mix",
    "rot_tangent_to_world",
    "material_tangent",
];

#[test]
fn a_material_using_neither_feature_composes_the_surface_unchanged() {
    let sources = [
        include_str!("../../../examples/content/material-shader/stripes.wgsl").to_owned(),
        include_str!("../../../examples/content/material-shader/painted-stripes.wgsl").to_owned(),
        include_str!("../../../examples/content/material-shader/flow.wgsl").to_owned(),
        include_str!("../../../examples/content/material-shader/ripples.wgsl").to_owned(),
        format!(
            "fn surface({HEAD}) -> vec3<f32> {{ return base * scene_depth(world); }}\n\
             fn normal({HEAD}) -> vec3<f32> {{ return base + object_position(world); }}\n\
             fn position({HEAD}) -> vec3<f32> {{ return scene_position(world, vec2(1.0)); }}"
        ),
    ];
    for source in &sources {
        let checked = checked(source).unwrap();
        let shader = composed(source).unwrap();
        for added in ADDED {
            assert!(!shader.contains(added), "{added} in\n{source}");
        }
        // Every line of the surface shader is there, in order, except the
        // hooks the source's own functions replace: nothing is inserted.
        let body = shader
            .strip_suffix(checked.functions.as_str())
            .and_then(|body| body.strip_suffix('\n'))
            .unwrap();
        let (composed_lines, surface_lines): (Vec<_>, Vec<_>) =
            (body.lines().collect(), surface_shader().lines().collect());
        assert_eq!(composed_lines.len(), surface_lines.len(), "{source}");
        for (composed, surface) in composed_lines.iter().zip(&surface_lines) {
            if composed != surface {
                assert!(
                    HOOKS.iter().any(|(hook, _, _)| surface.trim() == *hook),
                    "{source}: changed line {surface:?} -> {composed:?}"
                );
            }
        }
        // The checked functions are emitted as before the view and noise
        // builtins existed: with them, Naga writes each removed stub's
        // blank lines.
        let every_builtin: Vec<_> = BUILTINS
            .iter()
            .chain(&NOISE_BUILTINS)
            .chain(&TANGENT_BUILTINS)
            .copied()
            .collect();
        let with_view = validated_set_with(
            source,
            LABEL,
            &CONTRACTS,
            &Extras {
                builtins: &every_builtin,
                max_parameters: MAX_SHADER_PARAMETERS,
                structured: true,
                variant: None,
            },
        )
        .unwrap();
        assert_ne!(with_view.functions, checked.functions);
        assert_eq!(with_view.functions.trim_end(), checked.functions.trim_end());
    }
    // No source and the built-in surface: untouched by this file.
    for added in ADDED {
        assert!(!surface_shader().contains(added), "{added}");
    }
}

#[test]
fn view_direction_and_fresnel_work_in_every_function() {
    let calls = "let v = view_direction(world); let f = fresnel(world, 3.0);";
    let source = format!(
        "fn surface({HEAD}) -> vec3<f32> {{ {calls} return base + v * f; }}\n\
         fn emission({HEAD}, time: f32, rim: vec3<f32>) -> vec3<f32> {{ return base + rim * fresnel(world, 2.0 + time); }}\n\
         fn roughness({SCALAR_HEAD}) -> f32 {{ {calls} return base * f + v.x; }}\n\
         fn metallic({SCALAR_HEAD}) -> f32 {{ {calls} return base * f + v.y; }}\n\
         fn normal({HEAD}) -> vec3<f32> {{ {calls} return base + v * f; }}\n\
         fn alpha({SCALAR_HEAD}, edge: f32) -> f32 {{ {calls} return step(edge, f) * v.z; }}\n\
         fn position({HEAD}) -> vec3<f32> {{ {calls} return world + v * f; }}"
    );
    assert_eq!(
        surface_shader_builtins(&source).unwrap(),
        [VIEW_DIRECTION, FRESNEL]
    );
    let shader = composed(&source).unwrap();
    assert_valid_module(&shader);
    // One engine definition of each, from the camera's eye_mode.
    assert_eq!(shader.matches("fn rot_view_direction(").count(), 1);
    assert_eq!(shader.matches("fn rot_fresnel(").count(), 1);
    assert!(shader.contains("camera.eye_mode.xyz - world * camera.eye_mode.w"));
    // The shading normal is set from the normal map and the normal function
    // before the first function that could read it, and the normal hook
    // takes it rather than calling the function again.
    let set = shader
        .find("material_shading_normal = rot_mapped_normal(v, normal, uv_dx, uv_dy);")
        .unwrap();
    let authored = shader
        .find("let authored_shading = rot_material_normal(")
        .unwrap();
    assert!(set < authored);
    for later in [
        "masked_alpha = clamp(rot_material_alpha(alpha,",
        "out_alpha = clamp(rot_material_alpha(out_alpha,",
        "albedo = clamp(rot_material_surface(",
        "n = material_shading_normal;",
    ] {
        assert!(authored < shader.find(later).unwrap(), "{later}");
    }
    assert_eq!(shader.matches("rot_material_normal(").count(), 2);
    // position runs before the normal map: its fresnel uses the mesh normal.
    let position = shader
        .find("material_shading_normal = safe_unit(normal); v.world_position = rot_material_position(")
        .unwrap();
    assert!(position < set);
    // The mapped normal is the surface's own code, word for word.
    let start = surface_shader().find(MAPPED_NORMAL_START).unwrap();
    let end = surface_shader()[start..].find(NORMAL_HOOK).unwrap();
    assert!(shader.contains(&surface_shader()[start..start + end]));

    // view_direction alone needs no normal.
    let alone = format!("fn surface({HEAD}) -> vec3<f32> {{ return view_direction(world); }}");
    let shader = composed(&alone).unwrap();
    assert_valid_module(&shader);
    assert!(shader.contains("fn rot_view_direction("));
    for absent in [
        "rot_fresnel",
        "material_shading_normal",
        "rot_mapped_normal",
    ] {
        assert!(!shader.contains(absent), "{absent}");
    }
    // The graph's Fresnel node calls the same builtin.
    let graph = rot_scene::MaterialGraph {
        nodes: vec![
            node("base", rot_scene::MaterialNodeKind::BaseColor),
            node(
                "rim",
                rot_scene::MaterialNodeKind::Fresnel {
                    power: None,
                    default_power: rot_scene::DEFAULT_FRESNEL_POWER,
                },
            ),
            node(
                "out",
                rot_scene::MaterialNodeKind::Output {
                    color: Some("base".into()),
                    emission: None,
                    roughness: None,
                    metallic: None,
                    opacity: Some("rim".into()),
                    vertex_offset: None,
                    coat: None,
                    normal: None,
                },
            ),
        ],
    };
    let source = graph.emit_wgsl().unwrap();
    assert!(source.contains("fresnel(world, 5.0)"), "{source}");
    assert_valid_module(&composed(&source).unwrap());
    assert_valid_module(&shadow_mask_shader(&source).unwrap());
}

fn node(id: &str, kind: rot_scene::MaterialNodeKind) -> rot_scene::MaterialNode {
    rot_scene::MaterialNode {
        id: id.into(),
        position: [0.0; 2],
        kind,
    }
}

#[test]
fn alpha_is_tested_against_the_cutoff_in_mask_before_the_discard() {
    let fade = format!(
        "fn alpha({SCALAR_HEAD}, time: f32, edge: f32) -> f32 {{ return base * step(edge, fract(time)) * texture_a(uv).r; }}"
    );
    let shader = composed(&fade).unwrap();
    assert_valid_module(&shader);
    let mask = shader
        .find("        masked_alpha = clamp(rot_material_alpha(alpha, v.uv, v.world_position, lighting.ambient.w, material_parameters[0].x), 0.0, 1.0);")
        .unwrap();
    let discard = shader
        .find("if v.pbr_maps.w >= 0.0 && masked_alpha < v.pbr_maps.w {")
        .unwrap();
    assert!(mask < discard);
    assert!(!shader.contains("&& alpha < v.pbr_maps.w"));
    // Only Mask calls it there (Alpha Cutoff is negative otherwise), and
    // Blend still calls it inside its own branch.
    assert!(shader[..mask].contains("if v.pbr_maps.w >= 0.0 {"));
    assert!(shader.contains("out_alpha = clamp(rot_material_alpha(out_alpha, v.uv,"));
    // The derivatives the texture reads use are taken before either.
    assert!(shader.find("material_uv_dx = uv_dx;").unwrap() < mask);
}

#[test]
fn a_mask_shadow_pass_calls_the_alpha_function_with_every_builtin() {
    let source = format!(
        "fn surface({HEAD}) -> vec3<f32> {{ return base * scene_depth(world); }}\n\
         fn alpha({SCALAR_HEAD}, time: f32, edge: f32, tint: vec3<f32>) -> f32 {{\n\
             let a = base_texture(uv).a * roughness_texture(uv).r * metallic_texture(uv).r;\n\
             let b = emissive_texture(uv).r * occlusion_texture(uv).r * normal_texture(uv).z;\n\
             let c = texture_a(uv).r * texture_b(uv).r * texture_a_grad(uv, vec2(0.0), vec2(0.0)).r;\n\
             let d = scene_depth(world) + scene_position(world, vec2(0.0)).x + object_position(world).y;\n\
             let e = fresnel(world, edge) + view_direction(world).z + fract(time) + tint.x;\n\
             return a * b * c * d * e;\n\
         }}"
    );
    let shader = shadow_mask_shader(&source).unwrap();
    assert_valid_module(&shader);
    assert!(shader.contains(
        "if v.alpha_params.y >= 0.0 && clamp(rot_material_alpha(alpha, v.uv, v.world_position, shadow_time, material_parameters[0].x, material_parameters[1].xyz), 0.0, 1.0) < v.alpha_params.y {"
    ));
    assert!(!shader.contains(SHADOW_ALPHA_HOOK));
    // Without an alpha function, or with a source that fails, the built-in
    // cutout casts the shadow.
    assert!(shadow_mask_shader(&format!(
        "fn surface({HEAD}) -> vec3<f32> {{ return base; }}"
    ))
    .is_none());
    assert!(shadow_mask_shader("fn alpha(").is_none());
    // The simplest alpha composes too.
    let plain = format!("fn alpha({SCALAR_HEAD}) -> f32 {{ return base; }}");
    assert_valid_module(&shadow_mask_shader(&plain).unwrap());
}

#[test]
fn each_misuse_of_the_view_builtins_is_refused_naming_the_call() {
    let fresnel_fix = "fresnel takes (world: vec3<f32>, power: f32)";
    let view_fix = "view_direction takes (world: vec3<f32>)";
    for (source, expected) in [
        // A power that is not a number.
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * fresnel(world, vec2(1.0)); }}"),
            fresnel_fix,
        ),
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * fresnel(world, true); }}"),
            fresnel_fix,
        ),
        // A missing power, a point that is not a vec3, too many arguments.
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * fresnel(world); }}"),
            fresnel_fix,
        ),
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * fresnel(uv, 2.0); }}"),
            fresnel_fix,
        ),
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * fresnel(world, 2.0, 1.0); }}"),
            fresnel_fix,
        ),
        // Using the result as the wrong type.
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return fresnel(world, 2.0); }}"),
            fresnel_fix,
        ),
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * view_direction(uv); }}"),
            view_fix,
        ),
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * view_direction(); }}"),
            view_fix,
        ),
        (
            format!("fn roughness({SCALAR_HEAD}) -> f32 {{ return view_direction(world); }}"),
            view_fix,
        ),
        // A function or parameter of the same name.
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base; }}\nfn fresnel(world: vec3<f32>, power: f32) -> f32 {{ return 1.0; }}"),
            "redefinition",
        ),
        (
            format!("fn surface({HEAD}, fresnel: f32) -> vec3<f32> {{ return base * fresnel; }}"),
            "fresnel is reserved and cannot name a parameter",
        ),
        (
            format!("fn surface({HEAD}, view_direction: vec3<f32>) -> vec3<f32> {{ return base; }}"),
            "view_direction is reserved",
        ),
        // The engine's own name is not callable.
        (
            format!("fn surface({HEAD}) -> vec3<f32> {{ return base * rot_fresnel(world, 2.0); }}"),
            "rot_fresnel",
        ),
    ] {
        let error = validate_surface_shader(&source).expect_err(&source);
        assert!(error.contains(expected), "expected {expected:?}: {error}");
    }
    // The screen colour shader has no view: there they are not builtins.
    let screen = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> { return rgb * fresnel(vec3(0.0), 2.0); }";
    assert!(crate::validate_screen_color(screen).is_err());
}
