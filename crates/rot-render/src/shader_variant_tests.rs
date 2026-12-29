//! Shader Values and switches in the checked and emitted text.
use super::*;
use crate::shader_variant::resolve_surface_shader;
use rot_scene::shader_values::{ShaderValue, ShaderValueKind, ShaderValues};

fn shared() -> ShaderValues {
    let value = |name: &str, kind, default| ShaderValue {
        name: name.into(),
        kind,
        default,
    };
    ShaderValues::new(&[
        value("wetness", ShaderValueKind::Number, [0.25, 0.0, 0.0, 0.0]),
        value("wind_at", ShaderValueKind::Vector2, [1.0, 2.0, 0.0, 0.0]),
        value("sway", ShaderValueKind::Vector3, [1.0, 2.0, 3.0, 0.0]),
        value("mask", ShaderValueKind::Vector4, [1.0, 2.0, 3.0, 4.0]),
        value("sun_tint", ShaderValueKind::Color, [1.0, 0.5, 0.2, 0.0]),
    ])
}

fn resolved(source: &str, switches: &[(&str, bool)]) -> Arc<str> {
    let switches = switches
        .iter()
        .map(|&(name, value)| (name.to_owned(), value))
        .collect();
    resolve_surface_shader(&source.into(), &switches, Some(&shared()))
}

fn surface(body: &str) -> String {
    format!(
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{ {body} }}"
    )
}

/// The authored part of a composed shader.
fn emitted(source: &str) -> String {
    checked(source).unwrap().functions
}

#[test]
fn a_shared_value_reads_its_uniform_row_in_every_function() {
    let source = "// shared.nothing in a comment is not read
fn wet(amount: f32) -> f32 { return amount * shared.wetness; }
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return base * shared.sun_tint * wet(shared.mask.w) + vec3(shared.wind_at.y);
}
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 { return base * shared.wetness; }
fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return shared.sway * shared.wetness;
}";
    let source = resolved(source, &[]);
    let text = emitted(&source);
    for read in [
        "rot_shared[0].x",
        "rot_shared[1].xy.y",
        "rot_shared[2].xyz",
        "rot_shared[3].xyzw.w",
        "rot_shared[4].xyz",
    ] {
        assert!(text.contains(read), "{read} in {text}");
    }
    assert!(!text.contains("var<private>"), "{text}");
    let composed = composed(&source).unwrap();
    assert_eq!(
        composed
            .matches("@group(2) @binding(15) var<uniform> rot_shared: array<vec4<f32>, 8>;")
            .count(),
        1
    );
    let shadow = shadow_mask_shader(&source).unwrap();
    assert!(shadow.contains("@group(0) @binding(1) var<uniform> rot_shared: array<vec4<f32>, 8>;"));
    for module in [&composed, &shadow] {
        let module = wgpu::naga::front::wgsl::parse_str(module).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
    }
}

/// The layout check: where each row and lane lies in the uniform WGSL
/// declares is where the packed rows put it.
#[test]
fn the_uniform_the_shader_reads_is_the_rows_the_renderer_packs() {
    let source = resolved(&surface("return shared.sway;"), &[]);
    let module = wgpu::naga::front::wgsl::parse_str(&composed(&source).unwrap()).unwrap();
    let (_, uniform) = module
        .global_variables
        .iter()
        .find(|(_, variable)| variable.name.as_deref() == Some("rot_shared"))
        .unwrap();
    let mut layouter = wgpu::naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).unwrap();
    assert_eq!(
        u64::from(layouter[uniform.ty].size),
        crate::lighting_gpu::SHARED_BYTES
    );
    let wgpu::naga::TypeInner::Array { stride, .. } = module.types[uniform.ty].inner else {
        panic!("an array of rows");
    };
    let values = shared();
    let bytes: &[u8] = bytemuck::bytes_of(values.rows());
    for index in 0..values.declared().len() {
        for (lane, number) in values.get(index).iter().enumerate() {
            let at = index * stride as usize + lane * 4;
            assert_eq!(bytes[at..at + 4], number.to_le_bytes());
        }
    }
}

#[test]
fn a_source_with_neither_is_checked_and_keyed_as_before() {
    let source: Arc<str> = surface("return base * 0.5;").into();
    let same = resolve_surface_shader(&source, &BTreeMap::new(), Some(&shared()));
    assert!(Arc::ptr_eq(&source, &same));
    let composed = composed(&source).unwrap();
    assert!(!composed.contains("rot_shared"));
    // The words in a comment or another name change nothing either.
    let worded: Arc<str> = format!("// overrides a shared look\n{source}").into();
    let same = resolve_surface_shader(&worded, &BTreeMap::new(), Some(&shared()));
    assert!(Arc::ptr_eq(&worded, &same));
    assert_eq!(super::composed(&worded).unwrap(), composed);
}

#[test]
fn mistakes_with_shared_values_are_named_where_they_are() {
    for (body, expected) in [
        (
            "return base * shared.wetnes;",
            "1:91: shared.wetnes is not a Shader Value of this project; add it in Project Settings",
        ),
        (
            "return base * shared.var;",
            "shared.var is not a Shader Value",
        ),
        ("return base * shared . wetness;", "read as shared.name"),
        ("return base * shared;", "read as shared.name"),
        (
            "shared.wetness = 1.0; return base;",
            "a script sets it with host.shader.set",
        ),
        (
            "shared.wind_at.x = 1.0; return base;",
            "a script sets it with host.shader.set",
        ),
        (
            "let shared_wetness = 1.0; return base * shared.wetness;",
            "shared_wetness cannot be a name beside shared.wetness",
        ),
        ("return shared.wetness;", "shared.wetness"),
    ] {
        let source = resolved(&surface(body), &[]);
        let error = validate_surface_shader(&source).expect_err(body);
        assert!(error.contains(expected), "{body}: {error}");
        assert!(!error.contains("return shared_"), "{error}");
    }
    let unresolved = surface("return base * shared.wetness;");
    let error = validate_surface_shader(&unresolved).unwrap_err();
    assert!(
        error.contains("shared.wetness is not a Shader Value"),
        "{error}"
    );
}

const MOSSY: &str = "override moss: bool = true;
override deep: bool = false; // a second switch
fn mossy(base: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    return base * texture_a(uv).rgb * 0.123;
}
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, tint: vec3<f32>) -> vec3<f32> {
    var color = base * tint;
    if moss {
        color = mossy(color, uv);
        if deep { color *= 0.456; }
    } else {
        color += vec3(0.789);
    }
    return color;
}";

#[test]
fn an_off_branch_leaves_nothing_in_the_text() {
    let on = resolved(MOSSY, &[]);
    assert_eq!(&*on, MOSSY, "the defaults need no variant");
    let text = emitted(&on);
    assert!(text.contains("rot_helper_mossy") && text.contains("0.123"));
    assert!(!text.contains("0.456") && !text.contains("0.789"), "{text}");
    let deep = emitted(&resolved(MOSSY, &[("deep", true)]));
    assert!(deep.contains("0.456"), "{deep}");
    let off = resolved(MOSSY, &[("moss", false)]);
    let text = emitted(&off);
    assert!(text.contains("0.789"), "{text}");
    for gone in [
        "mossy",
        "0.123",
        "0.456",
        "texture_a",
        "moss",
        "override",
        "if",
    ] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    // The parameters keep their rows whichever way the switches are.
    assert_eq!(
        surface_shader_parameters(&on).unwrap(),
        surface_shader_parameters(&off).unwrap()
    );
    // What the Inspector offers is what any setting could use.
    assert_eq!(surface_shader_texture_uses(Some(&off)), [true, false]);
    assert_eq!(
        surface_shader_switches(&off).unwrap(),
        [("moss", true), ("deep", false)].map(|(name, default)| ShaderSwitch {
            name: name.into(),
            default
        })
    );
}

/// Every way a switch may decide code compiles for every setting, and
/// each off branch's own number is gone.
#[test]
fn every_setting_of_every_form_compiles_without_its_off_code() {
    let forms = [
        "if a { return base * 0.111; } return base * 0.222;",
        "if !a { return base * 0.222; } let x = texture_b(uv).rgb * 0.111; return x;",
        "return select(base * 0.222, texture_a(uv).rgb * 0.111, a);",
        "if a && b { return base * 0.111; } return base * 0.222;",
        "if a && uv.x > 0.5 { return base * 0.111; } return base;",
        "if a || b { return base * 0.111; } return base * 0.222;",
        "var c = base; if a == b { c = c * 0.111; } else { c = c * 0.222; } return c;",
        "var on = a; if on { return base * 0.111; } return base * 0.222;",
        "var c = base; for (var i = 0; i < 4; i++) { if a { c *= 0.111; continue; } c *= 0.222; } return c;",
        "let k = f32(a); return base * k + fresnel(world, 2.0) * f32(b);",
    ];
    for form in forms {
        let source = format!(
            "override a: bool = true;\noverride b: bool = true;\n{}",
            surface(form)
        );
        for (a, b) in [(false, false), (false, true), (true, false), (true, true)] {
            let source = resolved(&source, &[("a", a), ("b", b)]);
            let text = composed(&source).unwrap_or_else(|error| panic!("{form}: {error}"));
            let module = wgpu::naga::front::wgsl::parse_str(&text).unwrap();
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap_or_else(|error| {
                panic!("{form} {a} {b}: {}\n{text}", error.emit_to_string(&text))
            });
            let text = emitted(&source);
            let on = if form.contains("a && uv") {
                a
            } else if form.contains("a && b") {
                a && b
            } else if form.contains("a || b") {
                a || b
            } else if form.contains("a == b") {
                a == b
            } else {
                a
            };
            if form.contains("0.111") {
                assert_eq!(text.contains("0.111"), on, "{form} {a} {b}: {text}");
            }
            if form.contains("0.222") {
                assert_eq!(text.contains("0.222"), !on, "{form} {a} {b}: {text}");
            }
        }
    }
}

#[test]
fn switches_are_refused_by_name() {
    let body = surface("return base;");
    for (declarations, expected) in [
        ("override moss = true;", "override name: bool = true;"),
        ("override moss: bool;", "override name: bool = true;"),
        ("override moss: f32 = 1.0;", "override name: bool = true;"),
        ("override moss: bool = 1 < 2;", "override name: bool = true;"),
        ("override moss: bool = true; override moss: bool = true;", "switch moss is declared twice"),
        ("override texture_a: bool = true;", "texture_a cannot name a switch"),
        ("override position: bool = true;", "position cannot name a switch"),
        ("override rot_x: bool = true;", "rot_x cannot name a switch"),
        ("override var: bool = true;", "var cannot name a switch"),
        ("@id(1) override moss: bool = true;", "no other declarations"),
        ("const X = 1.0;", "no other declarations"),
        (
            "override a: bool = true; override b: bool = true; override c: bool = true; override d: bool = true; override e: bool = true;",
            "at most 4 switches",
        ),
    ] {
        let error = validate_surface_shader(&format!("{declarations}\n{body}")).unwrap_err();
        assert!(error.contains(expected), "{declarations}: {error}");
    }
    let both = "override moss: bool = true;
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, moss: f32) -> vec3<f32> { return base * moss; }";
    let error = validate_surface_shader(both).unwrap_err();
    assert!(
        error.contains("moss is both a parameter and a switch"),
        "{error}"
    );
}

#[test]
fn a_stored_switch_the_shader_lost_does_nothing() {
    let plain: Arc<str> = surface("return base;").into();
    let kept = resolve_surface_shader(&plain, &[("moss".into(), false)].into(), None);
    assert!(Arc::ptr_eq(&plain, &kept));
    let other = resolved(MOSSY, &[("gone", true), ("moss", true)]);
    assert_eq!(&*other, MOSSY);
}

#[test]
fn a_new_setting_borrows_the_nearest_one_while_it_compiles() {
    let known = [
        resolved(MOSSY, &[]),
        resolved(MOSSY, &[("moss", false), ("deep", true)]),
        surface("return base;").into(),
    ];
    let nearest = |source: &str| {
        shader_variant::nearest(
            source,
            known.iter().enumerate().map(|(at, text)| (&**text, at)),
        )
    };
    assert_eq!(nearest(&resolved(MOSSY, &[("deep", true)])), Some(0));
    assert_eq!(nearest(&surface("return base * 0.5;")), None);
    // Nothing of another shader is borrowed.
    assert_eq!(nearest(&MOSSY.replace("0.123", "0.321")), None);

    // Both known settings are one switch from `deep`; the material drew
    // with the second one, so that is the look it keeps.
    for switches in [&[("moss", false), ("deep", true)][..], &[("deep", true)]] {
        let material = rot_scene::OpaqueMaterial {
            surface_shader: Some(MOSSY.into()),
            shader_switches: switches
                .iter()
                .map(|(name, on)| ((*name).to_owned(), *on))
                .collect(),
            ..Default::default()
        };
        shader_variant::resolved_materials(&[("rock".to_owned(), material)].into(), None);
    }
    assert_eq!(nearest(&resolved(MOSSY, &[("deep", true)])), Some(1));
}

/// A graph's Switch node leaves out the nodes only its other side reads.
#[test]
fn a_graph_switch_compiles_only_its_own_side() {
    let texture = |id: &str, slot: &str| {
        serde_json::json!({"id":id,"position":[0,0],
            "kind":{"type":"sample_texture","slot":slot,"channel":"color"}})
    };
    let graph: rot_scene::MaterialGraph = serde_json::from_value(serde_json::json!({"nodes":[
        texture("a", "a"),
        texture("b", "b"),
        {"id":"tint","position":[0,0],"kind":{"type":"shared_value","name":"sun_tint","value_type":"color"}},
        {"id":"wet","position":[0,0],"kind":{"type":"multiply","a":"a","b":"tint"}},
        {"id":"which","position":[0,0],"kind":{"type":"switch","name":"moss","default":true,"on":"wet","off":"b"}},
        {"id":"out","position":[0,0],"kind":{"type":"output","color":"which"}},
    ]}))
    .unwrap();
    let source = graph.emit_wgsl().unwrap();
    let on = emitted(&resolved(&source, &[]));
    let off = emitted(&resolved(&source, &[("moss", false)]));
    for (text, there, gone) in [
        (&on, "texture_a", "texture_b"),
        (&off, "texture_b", "texture_a"),
    ] {
        assert!(text.contains(there) && !text.contains(gone), "{text}");
        assert!(!text.contains("if"), "{text}");
    }
    assert!(on.contains("rot_shared") && !off.contains("rot_shared"));
}
