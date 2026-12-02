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
        ]
    );
    // Every value the material sets is one the shader declares.
    let material = Water::default().material();
    assert!(material
        .shader_parameters
        .keys()
        .all(|name| declared.iter().any(|(declared, _)| declared == name)));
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
                    other => panic!("the evaluator lacks {other:?}"),
                }
            }
            other => panic!("the evaluator lacks {other:?}"),
        }
    }

    /// Runs a function of `let` statements and one `return`.
    fn run(module: &naga::Module, name: &str, arguments: &[Value]) -> Value {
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
            arguments,
        }
        .value(returned)
    }
}

#[test]
fn the_water_shader_draws_the_waves_height_at_evaluates() {
    let module = naga::front::wgsl::parse_str(WATER_SHADER).unwrap();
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
                // The surface mixes from the base toward the deep colour
                // with the trough fraction: black to white reads it out.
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
                    ],
                );
                let h = water.height_at(x, z, time);
                let trough = (0.5 - 0.5 * h / height).clamp(0.0, 1.0);
                assert!(
                    (mixed[0] - trough).abs() < 1e-4,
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
    }
}
