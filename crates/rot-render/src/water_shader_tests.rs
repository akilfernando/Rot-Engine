//! The built-in water shader passes the creator shader contract, and its
//! WGSL draws the same waves as `Water::height_at`: a small evaluator runs
//! the parsed functions on the CPU and compares them with the Rust waves.
use naga::{BinaryOperator, Expression, Handle, Literal, MathFunction, UnaryOperator};
use rot_scene::water::{Water, WATER_SHADER};

use crate::{surface_shader_parameters, validate_surface_shader, ShaderParameterKind};

#[test]
fn the_water_shader_passes_the_material_shader_contract() {
    validate_surface_shader(WATER_SHADER).unwrap();
    let declared: Vec<_> = surface_shader_parameters(WATER_SHADER)
        .unwrap()
        .into_iter()
        .map(|parameter| (parameter.name, parameter.kind))
        .collect();
    assert_eq!(
        declared,
        [
            ("deep".to_owned(), ShaderParameterKind::Vec3),
            ("waves".to_owned(), ShaderParameterKind::Vec4),
            ("shore".to_owned(), ShaderParameterKind::Vec4),
            ("foam".to_owned(), ShaderParameterKind::Vec3),
        ]
    );
    assert_eq!(
        declared.len(),
        crate::material_shader::MAX_SHADER_PARAMETERS
    );
    // It reads the scene's depth, so a frame with water splits its pass.
    assert!(crate::material_shader::surface_shader_reads_depth(
        WATER_SHADER
    ));
    // Every value the material sets is one the shader declares.
    let material = Water::default().material();
    assert!(material
        .shader_parameters
        .keys()
        .all(|name| declared.iter().any(|(declared, _)| declared == name)));
}

/// Underwater draws both sides of the surface with a shader of its own; with
/// it off the material is the one from before, shader and all.
#[test]
fn only_water_seen_from_below_takes_the_two_sided_shader() {
    let off = Water {
        depth: 3.0,
        underwater_visibility: 4.0,
        ..Water::default()
    };
    assert_eq!(off.material(), Water::default().material());
    assert!(!off.material().double_sided);
    let source = off.material().surface_shader.unwrap();
    assert_eq!(&*source, WATER_SHADER);
    let on = Water {
        underwater: true,
        ..Water::default()
    }
    .material();
    assert!(on.double_sided);
    let source = on.surface_shader.as_deref().unwrap();
    assert_ne!(source, WATER_SHADER);
    validate_surface_shader(source).unwrap();
    assert_eq!(
        surface_shader_parameters(source).unwrap(),
        surface_shader_parameters(WATER_SHADER).unwrap()
    );
    // It is still the engine's water: tall waves are not held to a
    // creator's limit.
    let tall = Water {
        underwater: true,
        wave_height: 40.0,
        ..Water::default()
    };
    assert_eq!(crate::material_shader::vertex_reach(&tall.material()), 40.0);
    assert!(rot_scene::water::is_water_shader(source));
    assert!(!rot_scene::water::is_water_shader("fn surface() {}"));
}

/// Values of the straight-line functions the contract allows: a scalar is
/// one number, a vector its components.
type Value = Vec<f32>;

fn broadcast(a: &Value, b: &Value, op: impl Fn(f32, f32) -> f32) -> Value {
    let width = a.len().max(b.len());
    let at = |v: &Value, i: usize| if v.len() == 1 { v[0] } else { v[i] };
    (0..width).map(|i| op(at(a, i), at(b, i))).collect()
}

struct Evaluator<'a> {
    function: &'a naga::Function,
    module: &'a naga::Module,
    /// What `scene_depth` returns.
    depth: f32,
    arguments: &'a [Value],
}

impl Evaluator<'_> {
    fn value(&self, handle: Handle<Expression>) -> Value {
        let each = |v: Value, op: fn(f32) -> f32| v.into_iter().map(op).collect::<Value>();
        match &self.function.expressions[handle] {
            Expression::Literal(Literal::F32(v)) => vec![*v],
            Expression::Literal(Literal::AbstractFloat(v)) => vec![*v as f32],
            Expression::FunctionArgument(index) => self.arguments[*index as usize].clone(),
            Expression::Compose { components, .. } => {
                components.iter().flat_map(|&c| self.value(c)).collect()
            }
            Expression::Splat { size, value } => vec![self.value(*value)[0]; *size as usize],
            Expression::ZeroValue(ty) => match self.module.types[*ty].inner {
                naga::TypeInner::Vector { size, .. } => vec![0.0; size as usize],
                _ => vec![0.0],
            },
            Expression::Swizzle {
                size,
                vector,
                pattern,
            } => {
                let vector = self.value(*vector);
                pattern[..*size as usize]
                    .iter()
                    .map(|component| vector[*component as usize])
                    .collect()
            }
            Expression::AccessIndex { base, index } => vec![self.value(*base)[*index as usize]],
            Expression::Unary {
                op: UnaryOperator::Negate,
                expr,
            } => each(self.value(*expr), |v| -v),
            Expression::Binary { op, left, right } => {
                let (a, b) = (self.value(*left), self.value(*right));
                match op {
                    BinaryOperator::Add => broadcast(&a, &b, |x, y| x + y),
                    BinaryOperator::Subtract => broadcast(&a, &b, |x, y| x - y),
                    BinaryOperator::Multiply => broadcast(&a, &b, |x, y| x * y),
                    BinaryOperator::Divide => broadcast(&a, &b, |x, y| x / y),
                    // Booleans are 1 and 0.
                    BinaryOperator::Greater => broadcast(&a, &b, |x, y| f32::from(x > y)),
                    other => panic!("the evaluator lacks {other:?}"),
                }
            }
            Expression::Math {
                fun,
                arg,
                arg1,
                arg2,
                ..
            } => {
                let a = self.value(*arg);
                let b = || self.value(arg1.unwrap());
                let c = || self.value(arg2.unwrap());
                match fun {
                    MathFunction::Sin => each(a, f32::sin),
                    MathFunction::Cos => each(a, f32::cos),
                    MathFunction::Max => broadcast(&a, &b(), f32::max),
                    MathFunction::Min => broadcast(&a, &b(), f32::min),
                    MathFunction::Dot => vec![a.iter().zip(b()).map(|(x, y)| x * y).sum()],
                    MathFunction::Clamp => {
                        broadcast(&broadcast(&a, &b(), f32::max), &c(), f32::min)
                    }
                    MathFunction::Mix => {
                        let (to, t) = (b(), c());
                        let blend = broadcast(&a, &to, |x, y| y - x);
                        broadcast(&a, &broadcast(&blend, &t, |d, t| d * t), |x, y| x + y)
                    }
                    MathFunction::SmoothStep => {
                        let (high, x) = (b(), c());
                        let span = broadcast(&high, &a, |h, l| h - l);
                        let t = broadcast(&broadcast(&x, &a, |x, l| x - l), &span, |d, s| {
                            (d / s).clamp(0.0, 1.0)
                        });
                        t.into_iter().map(|t| t * t * (3.0 - 2.0 * t)).collect()
                    }
                    other => panic!("the evaluator lacks {other:?}"),
                }
            }
            Expression::Select {
                condition,
                accept,
                reject,
            } => {
                if self.value(*condition)[0] != 0.0 {
                    self.value(*accept)
                } else {
                    self.value(*reject)
                }
            }
            // The only call the contract allows here is scene_depth.
            Expression::CallResult(_) => vec![self.depth],
            other => panic!("the evaluator lacks {other:?}"),
        }
    }

    /// Runs a function over deep water: nothing within a kilometre below.
    fn run(module: &naga::Module, name: &str, arguments: &[Value]) -> Value {
        Self::run_at(module, name, arguments, 1000.0)
    }

    /// Runs a function of `let` statements and one `return`, with
    /// `scene_depth` returning `depth`.
    fn run_at(module: &naga::Module, name: &str, arguments: &[Value], depth: f32) -> Value {
        let (_, function) = module
            .functions
            .iter()
            .find(|(_, function)| function.name.as_deref() == Some(name))
            .unwrap();
        let returned = function
            .body
            .iter()
            .find_map(|statement| match statement {
                naga::Statement::Return { value } => *value,
                _ => None,
            })
            .unwrap();
        Evaluator {
            function,
            module,
            depth,
            arguments,
        }
        .value(returned)
    }
}

/// The water shader with the engine's `scene_depth` stub, so it parses.
fn water_module() -> naga::Module {
    naga::front::wgsl::parse_str(&format!(
        "{WATER_SHADER}\nfn scene_depth(world: vec3<f32>) -> f32 {{ return world.x; }}"
    ))
    .unwrap()
}

#[test]
fn the_water_shader_mixes_by_depth_and_fades_its_shore() {
    let module = water_module();
    let calm = Water {
        wave_height: 0.0,
        clarity: 2.0,
        shore_fade: 0.5,
        ..Water::default()
    };
    let shore = vec![calm.clarity, calm.shore_fade, 0.0, 0.0];
    let colour = |depth: f32| {
        Evaluator::run_at(
            &module,
            "surface",
            &[
                vec![0.0; 3],
                vec![0.0; 2],
                vec![0.0; 3],
                vec![0.0],
                vec![1.0; 3],
                calm.wave_parameter().to_vec(),
                shore.clone(),
                vec![1.0; 3],
            ],
            depth,
        )[0]
    };
    let alpha = |depth: f32, shore: &Value| {
        Evaluator::run_at(
            &module,
            "alpha",
            &[
                vec![0.8],
                vec![0.0; 2],
                vec![0.0; 3],
                vec![0.0],
                calm.wave_parameter().to_vec(),
                shore.clone(),
            ],
            depth,
        )[0]
    };
    // Calm water rests at the middle of a trough: 0.85 of the deep colour
    // at full depth. Shallow water keeps the base colour.
    assert_eq!(colour(0.0), 0.0);
    assert!((colour(1.0) - 0.425).abs() < 1e-5, "{}", colour(1.0));
    assert!((colour(2.0) - 0.85).abs() < 1e-5);
    assert_eq!(colour(2.0), colour(1000.0), "past Clarity it is deep");
    // The edge fades in over Shore Fade: none at the waterline, smooth,
    // and the material's own alpha once deep enough.
    assert_eq!(alpha(0.0, &shore), 0.0);
    assert!((alpha(0.25, &shore) - 0.4).abs() < 1e-5);
    assert!(alpha(0.1, &shore) < alpha(0.25, &shore));
    assert!((alpha(0.5, &shore) - 0.8).abs() < 1e-6);
    assert!((alpha(1000.0, &shore) - 0.8).abs() < 1e-6);
    // Shore Fade 0 is a hard edge.
    let hard = vec![2.0, 0.0, 0.0, 0.0];
    assert_eq!(alpha(0.0, &hard), 0.0);
    assert!((alpha(0.001, &hard) - 0.8).abs() < 1e-6);
}

/// Runs `name` at world `x`, `z`, time 0, over ground `depth` below, for
/// `water`: black base, white deep colour, red foam; roughness and alpha
/// start at 0.2 and 0.8.
fn foam_at(module: &naga::Module, name: &str, water: &Water, x: f32, z: f32, depth: f32) -> Value {
    let shore = vec![water.clarity, water.shore_fade, water.foam, water.whitecaps];
    let waves = water.wave_parameter().to_vec();
    let place = [vec![0.0; 2], vec![x, 0.0, z], vec![0.0]];
    let arguments: Vec<Value> = match name {
        "surface" => [vec![0.0; 3]]
            .into_iter()
            .chain(place)
            .chain([vec![1.0; 3], waves, shore, vec![1.0, 0.0, 0.0]])
            .collect(),
        "alpha" => [vec![0.8]]
            .into_iter()
            .chain(place)
            .chain([waves, shore])
            .collect(),
        _ => [vec![0.2]]
            .into_iter()
            .chain(place)
            .chain([waves, shore])
            .collect(),
    };
    Evaluator::run_at(module, name, &arguments, depth)
}

/// How much of `foam_at`'s surface colour is foam: the water there is grey
/// and the foam red.
fn foam_share(colour: Value) -> f32 {
    colour[0] - colour[1]
}

#[test]
fn foam_covers_the_shore_band_and_the_tallest_crests() {
    let module = water_module();
    let calm = Water {
        wave_height: 0.0,
        clarity: 2.0,
        shore_fade: 0.5,
        foam: 0.4,
        ..Water::default()
    };
    // At the waterline the surface is all foam: the foam colour, opaque
    // and rough, where the edge fade alone would hide it.
    let at = |name, water: &Water, depth| foam_at(&module, name, water, 1.3, -0.7, depth);
    assert_eq!(at("surface", &calm, 0.0), [1.0, 0.0, 0.0]);
    assert_eq!(at("alpha", &calm, 0.0), [1.0]);
    assert_eq!(at("roughness", &calm, 0.0), [1.0]);
    // Past Foam it is plain water, exactly.
    let plain = Water {
        foam: 0.0,
        ..calm.clone()
    };
    for name in ["surface", "alpha", "roughness"] {
        assert_eq!(at(name, &calm, 0.45), at(name, &plain, 0.45), "{name}");
    }
    // The band's edge moves along the shore with the lace pattern: at
    // 0.25 deep some places foam and some do not.
    let mut foamy = 0;
    let mut clear = 0;
    for step in 0..200 {
        let x = step as f32 * 0.05;
        let red = foam_share(foam_at(&module, "surface", &calm, x, 0.3, 0.25));
        if red > 0.2 {
            foamy += 1;
        } else if red == 0.0 {
            clear += 1;
        }
    }
    assert!(
        foamy > 20 && clear > 20,
        "a broken edge: {foamy} foamy, {clear} clear"
    );

    // Whitecaps: none in a trough, foam on the tallest crests, none on
    // calm water, and none at all with Whitecaps 0.
    let rough = Water {
        wave_height: 0.5,
        whitecaps: 0.5,
        ..Water::default()
    };
    let (mut crest, mut trough) = ((0.0, f32::MIN), (0.0, f32::MAX));
    for step in 0..2000 {
        let x = step as f32 * 0.01;
        let h = rough.height_at(x, 0.0, 0.0);
        if h > crest.1 {
            crest = (x, h);
        }
        if h < trough.1 {
            trough = (x, h);
        }
    }
    let deep = 1000.0;
    let red = |water: &Water, x| foam_share(foam_at(&module, "surface", water, x, 0.0, deep));
    assert!(
        red(&rough, crest.0) >= 0.5,
        "crest at {crest:?}: {}",
        red(&rough, crest.0)
    );
    assert_eq!(red(&rough, trough.0), 0.0, "trough at {trough:?}");
    let none = Water {
        whitecaps: 0.0,
        ..rough.clone()
    };
    assert_eq!(red(&none, crest.0), 0.0);
    let flat = Water {
        wave_height: 0.0,
        whitecaps: 1.0,
        ..rough.clone()
    };
    assert_eq!(red(&flat, crest.0), 0.0, "calm water has no whitecaps");
}

#[test]
fn the_water_shader_draws_the_waves_height_at_evaluates() {
    let module = water_module();
    let waters = [
        Water::default(),
        Water {
            wave_height: 0.6,
            wave_length: 9.0,
            wave_speed: 2.5,
            direction: 125.0,
            ..Water::default()
        },
        Water {
            wave_height: 0.05,
            wave_length: 0.7,
            wave_speed: 0.3,
            direction: -40.0,
            ..Water::default()
        },
    ];
    let mut checked = 0;
    for water in &waters {
        let waves = water.wave_parameter().to_vec();
        let height = water.wave_height;
        for &(x, z) in &[(0.0, 0.0), (3.2, -1.7), (-12.5, 8.25), (40.0, 33.0)] {
            for &time in &[0.0_f32, 0.4, 2.75, 19.0] {
                let world = vec![x, 1.5, z];
                let uv = vec![0.5, 0.5];
                // Over deep water the surface mixes from the base toward
                // the deep colour by 0.7 at a crest to 1 in a trough:
                // black to white reads the trough fraction out.
                let mixed = Evaluator::run(
                    &module,
                    "surface",
                    &[
                        vec![0.0; 3],
                        uv.clone(),
                        world.clone(),
                        vec![time],
                        vec![1.0; 3],
                        waves.clone(),
                        vec![water.clarity, water.shore_fade, 0.0, 0.0],
                        vec![1.0; 3],
                    ],
                );
                let h = water.height_at(x, z, time);
                let trough = (0.5 - 0.5 * h / height).clamp(0.0, 1.0);
                assert!(
                    (mixed[0] - (0.7 + 0.3 * trough)).abs() < 1e-4,
                    "trough at ({x}, {z}) t {time}: shader {} rust {trough}",
                    mixed[0]
                );
                // The normal leans against the slope of the same waves.
                let normal = Evaluator::run(
                    &module,
                    "normal",
                    &[vec![0.0, 1.0, 0.0], uv, world, vec![time], waves.clone()],
                );
                let step = 1e-3;
                let slope = |dx: f32, dz: f32| {
                    (water.height_at(x + dx, z + dz, time) - water.height_at(x - dx, z - dz, time))
                        / (2.0 * step)
                };
                let (sx, sz) = (slope(step, 0.0), slope(0.0, step));
                let tolerance = 2e-3 + 0.02 * (sx.abs() + sz.abs());
                assert_eq!(normal[1], 1.0);
                assert!(
                    (normal[0] + sx).abs() < tolerance && (normal[2] + sz).abs() < tolerance,
                    "slope at ({x}, {z}) t {time}: shader {normal:?} rust ({sx}, {sz})"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 48);
    // The vertices rise by the same waves: the drawn height is height_at.
    let mut lifted = 0;
    for water in &waters {
        let waves = water.wave_parameter().to_vec();
        for &(x, z) in &[(0.0, 0.0), (3.2, -1.7), (-12.5, 8.25), (40.0, 33.0)] {
            for &time in &[0.0_f32, 0.4, 2.75, 19.0] {
                let offset = Evaluator::run(
                    &module,
                    "vertex_offset",
                    &[
                        vec![0.1, 0.0, -0.3],
                        vec![0.5, 0.5],
                        vec![x, 1.5, z],
                        vec![time],
                        waves.clone(),
                    ],
                );
                let h = water.height_at(x, z, time);
                assert_eq!((offset[0], offset[2]), (0.0, 0.0), "it only rises");
                assert!(
                    (offset[1] - h).abs() < 1e-5,
                    "lift at ({x}, {z}) t {time}: shader {} rust {h}",
                    offset[1]
                );
                lifted += 1;
            }
        }
    }
    assert_eq!(lifted, 48);
    // Calm water: the base colour mix stays put and the normal is the base.
    let calm = Water {
        wave_height: 0.0,
        ..Water::default()
    };
    for time in [0.0, 7.0] {
        let normal = Evaluator::run(
            &module,
            "normal",
            &[
                vec![0.0, 1.0, 0.0],
                vec![0.0; 2],
                vec![2.0, 0.0, 3.0],
                vec![time],
                calm.wave_parameter().to_vec(),
            ],
        );
        assert_eq!(normal, [0.0, 1.0, 0.0]);
        let offset = Evaluator::run(
            &module,
            "vertex_offset",
            &[
                vec![0.0; 3],
                vec![0.0; 2],
                vec![2.0, 0.0, 3.0],
                vec![time],
                calm.wave_parameter().to_vec(),
            ],
        );
        assert_eq!(offset, [0.0; 3], "calm water lifts nothing");
    }
}

#[test]
fn water_vertices_may_rise_by_the_tallest_wave_and_are_culled_by_theirs() {
    use crate::material_shader::{composed_for_tests, vertex_reach, MAX_VERTEX_OFFSET};
    let tallest = format!("{:.1}", Water::MAX_WAVE_HEIGHT);
    let composed = composed_for_tests(WATER_SHADER).unwrap();
    assert!(
        composed.contains(&format!("vec3<f32>(-{tallest}), vec3<f32>({tallest}))")),
        "the water's lift is held within the tallest Wave Height"
    );
    // A creator's shader keeps its metre, even one that copies a part of
    // the water's.
    let creator = WATER_SHADER.replace("// Rot Engine water", "// My water");
    let composed = composed_for_tests(&creator).unwrap();
    assert!(composed.contains(&format!(
        "vec3<f32>(-{MAX_VERTEX_OFFSET:.1}), vec3<f32>({MAX_VERTEX_OFFSET:.1}))"
    )));
    for height in [0.0, 0.15, 3.0, Water::MAX_WAVE_HEIGHT] {
        let material = Water {
            wave_height: height,
            ..Water::default()
        }
        .material();
        assert_eq!(vertex_reach(&material), height);
    }
    let mut copied = rot_scene::OpaqueMaterial::default();
    copied.set_surface_shader(Some(creator.into())).unwrap();
    assert_eq!(vertex_reach(&copied), MAX_VERTEX_OFFSET);
    assert_eq!(vertex_reach(&rot_scene::OpaqueMaterial::default()), 0.0);
}
