//! `vec3` and `euler`: vector and rotation helpers for every script.
//!
//! Each function takes the plain 1-based tables scripts already use and
//! returns a new plain table, so results go straight into `transform` and
//! every host call. Arguments are never changed. Rotations are the
//! transform's own Euler angles: radians, applied about the fixed X, then Y,
//! then Z axes, converted with the same `glam` f64 calls as
//! `Transform::affine_matrix` (`EulerRot::ZYX`). Forward is -Z, right +X and
//! up +Y, as for cameras, lights and vehicles.
//!
//! Each call is one native function: one Lua instruction against the
//! instruction budget plus a fixed amount of native work.

use glam::{DQuat, DVec3, EulerRot};
use mlua::{Lua, Table, Value};

/// Up to three arguments; missing ones are `nil`, extra ones are ignored.
/// A fixed tuple avoids allocating per call.
type Args = (Value, Value, Value);

/// The functions of each library, in the order the docs list them. The
/// completion files and their coverage test read these names.
pub const VEC3_FUNCTIONS: [&str; 13] = [
    "add",
    "sub",
    "scale",
    "dot",
    "cross",
    "length",
    "distance",
    "normalize",
    "lerp",
    "move_towards",
    "angle",
    "project",
    "reflect",
];
pub const EULER_FUNCTIONS: [&str; 8] = [
    "rotate", "forward", "right", "up", "look", "between", "angle", "slerp",
];

/// The read-only `vec3` and `euler` tables.
pub(super) fn libraries(lua: &Lua) -> mlua::Result<(Table, Table)> {
    let vec3 = lua.create_table()?;
    vector_fn(lua, &vec3, "vec3.add", &["a", "b"], |v, _| {
        Out::V(v[0] + v[1])
    })?;
    vector_fn(lua, &vec3, "vec3.sub", &["a", "b"], |v, _| {
        Out::V(v[0] - v[1])
    })?;
    mixed_fn(lua, &vec3, "vec3.scale", &["v"], &["s"], |v, s| {
        Out::V(v[0] * s[0])
    })?;
    vector_fn(lua, &vec3, "vec3.dot", &["a", "b"], |v, _| {
        Out::N(v[0].dot(v[1]))
    })?;
    vector_fn(lua, &vec3, "vec3.cross", &["a", "b"], |v, _| {
        Out::V(v[0].cross(v[1]))
    })?;
    vector_fn(lua, &vec3, "vec3.length", &["v"], |v, _| {
        Out::N(v[0].length())
    })?;
    vector_fn(lua, &vec3, "vec3.distance", &["a", "b"], |v, _| {
        Out::N(v[0].distance(v[1]))
    })?;
    vector_fn(lua, &vec3, "vec3.normalize", &["v"], |v, _| {
        Out::V(v[0].normalize_or_zero())
    })?;
    mixed_fn(lua, &vec3, "vec3.lerp", &["a", "b"], &["t"], |v, s| {
        Out::V(v[0].lerp(v[1], s[0].clamp(0.0, 1.0)))
    })?;
    mixed_fn(
        lua,
        &vec3,
        "vec3.move_towards",
        &["current", "target"],
        &["max_distance"],
        |v, s| Out::V(move_towards(v[0], v[1], s[0])),
    )?;
    vector_fn(lua, &vec3, "vec3.angle", &["a", "b"], |v, _| {
        Out::N(angle_between(v[0], v[1]))
    })?;
    vector_fn(lua, &vec3, "vec3.project", &["v", "onto"], |v, _| {
        let along = v[1].length_squared();
        Out::V(if along > 0.0 {
            v[1] * (v[0].dot(v[1]) / along)
        } else {
            DVec3::ZERO
        })
    })?;
    vector_fn(lua, &vec3, "vec3.reflect", &["v", "normal"], |v, _| {
        let normal = v[1].normalize_or_zero();
        Out::V(v[0] - 2.0 * v[0].dot(normal) * normal)
    })?;

    let euler = lua.create_table()?;
    rotation_fn(lua, &euler, "rotate", &["rotation", "v"], 1, |q, v| {
        Out::V(q[0] * v[0])
    })?;
    rotation_fn(lua, &euler, "forward", &["rotation"], 1, |q, _| {
        Out::V(q[0] * DVec3::NEG_Z)
    })?;
    rotation_fn(lua, &euler, "right", &["rotation"], 1, |q, _| {
        Out::V(q[0] * DVec3::X)
    })?;
    rotation_fn(lua, &euler, "up", &["rotation"], 1, |q, _| {
        Out::V(q[0] * DVec3::Y)
    })?;
    euler.raw_set(
        "look",
        lua.create_function(|lua, (a, b, c): Args| {
            let args = [a, b, c];
            let direction = vector_arg(&args, 0, "euler.look", "direction")?;
            let up = match args.get(1) {
                None | Some(Value::Nil) => None,
                Some(_) => Some(vector_arg(&args, 1, "euler.look", "up")?),
            };
            out(lua, Out::R(look(direction, up)))
        })?,
    )?;
    vector_fn(lua, &euler, "euler.between", &["from", "to"], |v, _| {
        let (from, to) = (v[0].normalize_or_zero(), v[1].normalize_or_zero());
        Out::R(if from == DVec3::ZERO || to == DVec3::ZERO {
            DQuat::IDENTITY
        } else {
            DQuat::from_rotation_arc(from, to)
        })
    })?;
    rotation_fn(lua, &euler, "angle", &["a", "b"], 2, |q, _| {
        Out::N(q[0].angle_between(q[1]))
    })?;
    euler.raw_set(
        "slerp",
        lua.create_function(|lua, (a, b, c): Args| {
            let args = [a, b, c];
            let a = rotation(vector_arg(&args, 0, "euler.slerp", "a")?);
            let b = rotation(vector_arg(&args, 1, "euler.slerp", "b")?);
            let t = number_arg(&args, 2, "euler.slerp", "t")?;
            out(lua, Out::R(a.slerp(b, t.clamp(0.0, 1.0))))
        })?,
    )?;

    Ok((
        crate::lua_component::read_only_table(lua, &vec3)?,
        crate::lua_component::read_only_table(lua, &euler)?,
    ))
}

enum Out {
    V(DVec3),
    R(DQuat),
    N(f64),
}

fn out(lua: &Lua, value: Out) -> mlua::Result<Value> {
    let vector = match value {
        Out::N(n) => return Ok(Value::Number(n)),
        Out::V(v) => v,
        Out::R(q) => euler_angles(q),
    };
    let table = lua.create_table_with_capacity(3, 0)?;
    table.raw_set(1, vector.x)?;
    table.raw_set(2, vector.y)?;
    table.raw_set(3, vector.z)?;
    Ok(Value::Table(table))
}

/// A stored rotation as a quaternion, exactly as `Transform::affine_matrix`.
pub(crate) fn rotation(angles: DVec3) -> DQuat {
    DQuat::from_euler(EulerRot::ZYX, angles.z, angles.y, angles.x)
}

/// A quaternion as stored angles, exactly as `Transform::try_from_affine`.
pub(crate) fn euler_angles(rotation: DQuat) -> DVec3 {
    let (z, y, x) = rotation.to_euler(EulerRot::ZYX);
    DVec3::new(x, y, z)
}

fn move_towards(current: DVec3, target: DVec3, max_distance: f64) -> DVec3 {
    let offset = target - current;
    let distance = offset.length();
    if distance <= max_distance || distance == 0.0 {
        target
    } else {
        current + offset / distance * max_distance
    }
}

fn angle_between(a: DVec3, b: DVec3) -> f64 {
    let lengths = (a.length_squared() * b.length_squared()).sqrt();
    if lengths == 0.0 {
        return 0.0;
    }
    (a.dot(b) / lengths).clamp(-1.0, 1.0).acos()
}

/// A rotation whose forward (-Z) is `direction` and whose up is as near to
/// `up` (world up by default) as possible, as the camera Look At aims.
pub(crate) fn look(direction: DVec3, up: Option<DVec3>) -> DQuat {
    let Some(forward) = direction.try_normalize() else {
        return DQuat::IDENTITY;
    };
    let right = [up.unwrap_or(DVec3::Y), DVec3::Y, DVec3::Z, DVec3::X]
        .into_iter()
        .find_map(|up| {
            let right = forward.cross(up);
            (right.length() > 1e-6).then(|| right.normalize())
        })
        .unwrap_or(DVec3::X);
    let up = right.cross(forward);
    DQuat::from_mat3(&glam::DMat3::from_cols(right, up, -forward)).normalize()
}

fn argument_error(function: &str, index: usize, name: &str, needs: &str) -> mlua::Error {
    mlua::Error::runtime(format!(
        "{function}: argument {} ({name}) needs {needs}",
        index + 1
    ))
}

fn vector_arg(args: &[Value], index: usize, function: &str, name: &str) -> mlua::Result<DVec3> {
    let fail = || argument_error(function, index, name, "a table of three finite numbers");
    let Some(Value::Table(table)) = args.get(index) else {
        return Err(fail());
    };
    if table.raw_len() != 3 {
        return Err(fail());
    }
    let mut axes = [0.0; 3];
    for (index, axis) in axes.iter_mut().enumerate() {
        *axis = match table.raw_get::<Value>(index as i64 + 1)? {
            Value::Number(n) if n.is_finite() => n,
            Value::Integer(n) => n as f64,
            _ => return Err(fail()),
        };
    }
    Ok(DVec3::from_array(axes))
}

fn number_arg(args: &[Value], index: usize, function: &str, name: &str) -> mlua::Result<f64> {
    match args.get(index) {
        Some(Value::Number(n)) if n.is_finite() => Ok(*n),
        Some(Value::Integer(n)) => Ok(*n as f64),
        _ => Err(argument_error(function, index, name, "a finite number")),
    }
}

fn vector_fn(
    lua: &Lua,
    library: &Table,
    name: &'static str,
    args: &'static [&'static str],
    body: fn(&[DVec3], &[f64]) -> Out,
) -> mlua::Result<()> {
    mixed_fn(lua, library, name, args, &[], body)
}

/// A function of `vectors` then `numbers`, in that argument order. `name`
/// is the full name, such as `vec3.add`, that errors use.
fn mixed_fn(
    lua: &Lua,
    library: &Table,
    name: &'static str,
    vectors: &'static [&'static str],
    numbers: &'static [&'static str],
    body: fn(&[DVec3], &[f64]) -> Out,
) -> mlua::Result<()> {
    let key = name.split_once('.').map_or(name, |(_, key)| key);
    library.raw_set(
        key,
        lua.create_function(move |lua, (a, b, c): Args| {
            let args = [a, b, c];
            let mut v = [DVec3::ZERO; 2];
            for (index, arg) in vectors.iter().enumerate() {
                v[index] = vector_arg(&args, index, name, arg)?;
            }
            let mut s = [0.0; 1];
            for (offset, arg) in numbers.iter().enumerate() {
                s[offset] = number_arg(&args, vectors.len() + offset, name, arg)?;
            }
            out(lua, body(&v[..vectors.len()], &s[..numbers.len()]))
        })?,
    )
}

/// A function whose first `rotations` arguments are rotations.
fn rotation_fn(
    lua: &Lua,
    library: &Table,
    name: &'static str,
    args: &'static [&'static str],
    rotations: usize,
    body: fn(&[DQuat], &[DVec3]) -> Out,
) -> mlua::Result<()> {
    let function = format!("euler.{name}");
    library.raw_set(
        name,
        lua.create_function(move |lua, (a, b, c): Args| {
            let values = [a, b, c];
            let mut q = [DQuat::IDENTITY; 2];
            let mut v = [DVec3::ZERO; 1];
            for (index, arg) in args.iter().enumerate() {
                let value = vector_arg(&values, index, &function, arg)?;
                if index < rotations {
                    q[index] = rotation(value);
                } else {
                    v[index - rotations] = value;
                }
            }
            out(lua, body(&q[..rotations], &v[..args.len() - rotations]))
        })?,
    )
}

#[cfg(test)]
#[path = "lua_vector_tests.rs"]
mod tests;
