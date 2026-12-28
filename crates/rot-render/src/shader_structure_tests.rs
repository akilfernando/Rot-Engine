//! Material shaders with mutable locals, branches, counted loops and
//! helper functions: each form accepted and composed into a valid module,
//! each refusal located, and no authored text in the engine module.
use super::*;

const SIGNATURE: &str = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32>";
const WORN: &str = include_str!("../../../examples/content/material-shader/worn-paint.wgsl");

/// The composed module passes Naga's whole-module checks, uniformity
/// included, so a branch around an engine call would fail here.
fn assert_valid_module(shader: &str) {
    let module = wgpu::naga::front::wgsl::parse_str(shader)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(shader)));
}

#[test]
fn vars_branches_counted_loops_and_helpers_are_accepted_and_compose() {
    let sources = [
        // A var assigned more than once, compound assignment, else if and
        // an early return.
        format!(
            "{SIGNATURE} {{
    var c = base;
    c *= 0.5;
    c.x = uv.x;
    if uv.y < 0.25 {{
        return vec3(1.0, 0.0, 0.0);
    }} else if uv.y < 0.5 {{
        c = c.bgr;
    }} else {{
        c += vec3(0.1);
    }}
    return c;
}}"
        ),
        // Two nested counted loops with break and continue; a bound named
        // with let; an unsigned counter counting down.
        format!(
            "{SIGNATURE} {{
    let rows = 4;
    var sum = 0.0;
    for (var i = 0; i < rows; i++) {{
        if f32(i) > uv.x * 8.0 {{
            break;
        }}
        for (var j = 8u; j > 0u; j -= 2u) {{
            if j % 4u == 0u {{
                continue;
            }}
            sum += f32(i * 2 + 1) * f32(j) * 0.001;
        }}
    }}
    return base * fract(sum);
}}"
        ),
        // Helpers calling each other and the engine, shared by two hooks.
        format!(
            "fn band(x: f32, width: f32) -> f32 {{
    return step(0.5, fract(x * width));
}}
fn tinted(c: vec3<f32>, on: bool) -> vec3<f32> {{
    if on {{
        return c * 0.5;
    }}
    return c;
}}
{SIGNATURE} {{
    return tinted(base_texture(uv).rgb, band(uv.x, 4.0) > 0.5);
}}
fn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{
    return base * band(world.y, 2.0);
}}"
        ),
        // A vertex hook may call a helper that uses only the noise.
        "fn wave(p: vec2<f32>) -> f32 {
    var total = 0.0;
    for (var i = 1; i <= 3; i++) {
        total += gradient_noise(p * f32(i)) / f32(i);
    }
    return total;
}
fn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, time: f32) -> vec3<f32> {
    return vec3(0.0, wave(world.xz + vec2(time)) * 0.1, 0.0);
}"
        .to_owned(),
        WORN.to_owned(),
    ];
    for source in &sources {
        validate_surface_shader(source).unwrap_or_else(|error| panic!("{source}\n{error}"));
        let shader = composed(source).unwrap();
        assert_valid_module(&shader);
        if let Some(shadow) = shadow_mask_shader(source) {
            assert_valid_module(&shadow);
        }
    }
    // Helpers take an engine name; hooks are called by theirs.
    let shader = composed(&sources[2]).unwrap();
    for name in ["fn rot_helper_band(", "fn rot_helper_tinted("] {
        assert_eq!(shader.matches(name).count(), 1, "{name}");
    }
    assert!(!shader.contains("fn band(") && !shader.contains("fn tinted("));
    assert_eq!(
        surface_shader_builtins(&sources[2]).unwrap(),
        ["base_texture"]
    );
    // Calls from helpers count toward what the source reads.
    assert_eq!(surface_shader_builtins(WORN).unwrap(), [GRADIENT_NOISE]);
    assert!(surface_shader_moves_vertices(&sources[3]));
}

#[test]
fn naga_writes_a_for_loop_as_a_loop_with_its_test_and_step() {
    let source = format!(
        "{SIGNATURE} {{
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {{
        sum += f32(i);
    }}
    return base * sum;
}}"
    );
    let emitted = checked(&source).unwrap().functions;
    // The counter keeps its constant start; the test breaks out of a plain
    // loop and the step sits in its continuing block.
    for line in [
        "var i: i32 = 0i;",
        "loop {",
        "let _e",
        "} else {",
        "break;",
        "continuing {",
        "i = (_e",
    ] {
        assert!(emitted.contains(line), "{line:?} in\n{emitted}");
    }
    eprintln!("Naga re-emits the for loop as:\n{emitted}");
}

/// Each refusal, with its place in the source.
#[test]
fn refusals_name_the_rule_and_the_place() {
    let helper = |index: usize| format!("fn h{index}(x: f32) -> f32 {{ return x + {index}.0; }}\n");
    let nine: String = (0..9).map(helper).collect();
    let calls: String = (0..9).map(|index| format!(" + h{index}(1.0)")).collect();
    let deep = |turns: usize| {
        format!(
            "{SIGNATURE} {{
    var sum = 0.0;
    for (var i = 0; i < {turns}; i++) {{
        for (var j = 0; j < 64; j++) {{
            sum += sin(world.x * f32(i) + f32(j)) * cos(world.y * f32(j)) * 0.001;
        }}
    }}
    return base * fract(sum);
}}"
        )
    };
    for (source, expected) in [
        (
            format!("{SIGNATURE} {{\n    var c = base;\n    while c.x < 1.0 {{ c.x += 0.1; }}\n    return c;\n}}"),
            "surface shader at 3:5: while is not allowed: use a for loop, such as for (var i = 0; i < 8; i++)",
        ),
        (
            format!("{SIGNATURE} {{\n    loop {{ break; }}\n    return base;\n}}"),
            "surface shader at 2:5: loop is not allowed",
        ),
        (
            format!("{SIGNATURE} {{\n    var c = base;\n    for (var i = 0; i < 8; i++) {{\n        i += 1;\n        c *= 0.9;\n    }}\n    return c;\n}}"),
            "surface shader at 4:9: the loop counter i may change only in its for statement's step",
        ),
        (
            format!("{SIGNATURE} {{\n    var c = base;\n    for (var i = 0; i < 65; i++) {{ c *= 0.99; }}\n    return c;\n}}"),
            "surface shader at 3:5: this for loop runs more than 64 turns; at most 64",
        ),
        (
            format!("{SIGNATURE} {{\n    var c = base;\n    for (var i = 0; i < 8; i--) {{ c *= 0.99; }}\n    return c;\n}}"),
            "surface shader at 3:5: this for loop runs more than 64 turns",
        ),
        (
            format!("{SIGNATURE} {{\n    var c = base;\n    for (var i = 0; i < 2; i++) {{\n        for (var j = 0; j < 2; j++) {{\n            for (var k = 0; k < 2; k++) {{ c *= 0.9; }}\n        }}\n    }}\n    return c;\n}}"),
            "surface shader at 5:13: loops may nest at most 2 deep",
        ),
        (
            format!("{SIGNATURE} {{\n    var c = base;\n    var n = 0.0;\n    for (; n < 8.0; n += 1.0) {{ c *= 0.9; }}\n    return c;\n}}"),
            "surface shader at 4:5: expected for (var i = A; i < B; i += C) with constant A, B and C",
        ),
        (
            format!("fn grow(x: f32) -> f32 {{\n    return grow(x * 0.5);\n}}\n{SIGNATURE} {{ return base * grow(uv.x); }}"),
            "surface shader at 1:4: recursion is not allowed: grow calls itself",
        ),
        (
            format!("fn ping(x: f32) -> f32 {{ return pong(x); }}\nfn pong(x: f32) -> f32 {{ return ping(x); }}\n{SIGNATURE} {{ return base * ping(uv.x); }}"),
            "surface shader at 2:4: recursion is not allowed: ping calls itself through another helper",
        ),
        (
            format!("{nine}{SIGNATURE} {{ return base * (0.0{calls}); }}"),
            "surface shader at 9:1: surface shader may declare at most 8 helper functions",
        ),
        (
            "fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> i32 {\n    return 1;\n}".to_owned(),
            "surface shader at 1:1: expected fn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> f32",
        ),
        (
            "fn steps(x: f32) -> i32 {\n    return 1;\n}\nfn roughness(base: f32, uv: vec2<f32>, world: vec3<f32>) -> f32 {\n    return f32(steps(base));\n}".to_owned(),
            "surface shader at 1:1: expected fn surface(",
        ),
        (
            format!("{SIGNATURE} {{\n    var count = 0;\n    count = 2;\n    return base * f32(count);\n}}"),
            "surface shader at 2:5: integers may only count a for loop; use f32(i) in arithmetic",
        ),
        (
            format!("{SIGNATURE} {{\n    if uv.x < 0.5 {{\n        return base;\n    }}\n}}"),
            "surface shader at 1:1: surface must return a value on every path",
        ),
        (
            format!("{SIGNATURE} {{\n    switch 1 {{ default {{}} }}\n    return base;\n}}"),
            "surface shader at 2:5: switch is not allowed: use if and else",
        ),
        (
            format!("{SIGNATURE} {{\n    const k = 2.0;\n    return base * k;\n}}"),
            "surface shader at 2:5: const is not allowed in a function: use let",
        ),
        (
            format!("{SIGNATURE} {{ return base; }}\nfn emission(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {{\n    return surface(base, uv, world);\n}}"),
            "surface shader at 3:12: a hook function cannot be called; move shared code into a helper",
        ),
        (
            format!("fn unused(x: f32) -> f32 {{ return x; }}\n{SIGNATURE} {{ return base; }}"),
            "surface shader at 1:1: unused is not called from any hook function",
        ),
        (
            "fn read(uv: vec2<f32>) -> vec3<f32> {\n    return base_texture(uv).rgb;\n}\nfn vertex_offset(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {\n    return read(uv) * 0.1;\n}".to_owned(),
            "surface shader at 2:12: vertex_offset cannot call base_texture through read: it runs on vertices",
        ),
        (
            "fn helper(x: f32) -> f32 { return x; }".to_owned(),
            "surface shader at 1:1: expected fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>[, time: f32]) -> vec3<f32> or fn emission(",
        ),
    ] {
        let error = validate_surface_shader(&source).expect_err(&source);
        assert!(error.contains(expected), "expected {expected:?}:\n{error}\nin\n{source}");
    }
    // The budget: more outer turns of the same work pass until the source
    // costs more than the limit, which is refused with both figures.
    let refused = (1..=64)
        .find(|&turns| validate_surface_shader(&deep(turns)).is_err())
        .expect("64 by 64 turns are past the budget");
    assert!(refused > 1, "one turn of the outer loop fits");
    let fits = cost_for_tests(&deep(refused - 1));
    assert!(fits > 0 && fits <= crate::shader_check::MAX_COST, "{fits}");
    let error = validate_surface_shader(&deep(refused)).unwrap_err();
    let figure = error
        .strip_prefix("surface shader at 1:1: surface shader costs ")
        .and_then(|rest| rest.split(' ').next())
        .and_then(|figure| figure.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("{error}"));
    assert!(figure > crate::shader_check::MAX_COST, "{error}");
    assert!(
        error.ends_with(&format!(
            "operations a pixel; at most {}: shorten its loops",
            crate::shader_check::MAX_COST
        )),
        "{error}"
    );
}

#[test]
fn no_authored_text_reaches_the_composed_module() {
    // Authored spellings that Naga writes differently: comments, `+=`,
    // `i++`, a let that is used once, `else if` and the helper's name.
    let source = "// authored note
fn shade(x: f32) -> f32 { /* inner note */ return x * 2.0; }
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    var total=0.0;
    for (var i = 0; i < 3; i++) { total += shade(uv.x); }
    if total > 1.0 { total -= 1.0; } else if total < 0.1 { total = 0.1; }
    return base * total;
}";
    let checked = checked(source).unwrap();
    let shader = composed(source).unwrap();
    for note in ["authored note", "inner note"] {
        assert!(!shader.contains(note), "{note:?} reached the module");
    }
    for authored in [
        "var total=0.0;",
        "total += shade(uv.x)",
        "i++",
        "else if",
        "fn shade(",
        "fn surface(",
    ] {
        assert!(
            !checked.functions.contains(authored),
            "{authored:?} reached the module"
        );
    }
    // What the source adds is exactly the re-emitted functions: the module
    // is the engine's surface shader with its hooks filled, then them.
    let functions = checked.functions;
    let at = shader.find(&functions).expect("the re-emitted functions");
    assert!(shader[at + functions.len()..].trim().is_empty());
    let engine = composed_with_surface(
        "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }",
        surface_shader(),
    )
    .unwrap();
    let plain = checked_functions("fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> { return base; }");
    assert_eq!(&shader[..at], &engine[..engine.len() - plain.len()]);
}

fn checked_functions(source: &str) -> String {
    checked(source).unwrap().functions
}

#[test]
fn the_screen_colour_shader_keeps_straight_line_functions() {
    // The screen colour shader shares the checker but not the new forms:
    // each is refused with the message it had before.
    let signature = "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32>";
    for (source, expected) in [
        (
            format!("{signature} {{ var c = rgb; c = c.bgr; return c; }}"),
            "local variables must be immutable lets",
        ),
        (
            format!("{signature} {{ if uv.x < 0.5 {{ return rgb; }} return rgb.bgr; }}"),
            "expected straight-line lets and one value return",
        ),
        (
            format!("{signature} {{ for (var i = 0; i < 4; i++) {{}} return rgb; }}"),
            "local variables must be immutable lets",
        ),
        (
            format!("fn half(x: vec3<f32>) -> vec3<f32> {{ return x * 0.5; }}\n{signature} {{ return half(rgb); }}"),
            "must declare only the screen_color function",
        ),
    ] {
        let error = crate::validate_screen_color(&source).expect_err(&source);
        assert!(error.contains(expected), "expected {expected:?}: {error}");
    }
}
