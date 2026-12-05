use std::f64::consts::{FRAC_PI_2, PI};

use glam::{DQuat, DVec3};
use std::collections::BTreeMap;

use mlua::{Lua, Table, Value};
use rot_scene::Transform;

use super::*;
use crate::lua_component::ComponentEngineCache;

fn sandbox() -> (Lua, Table) {
    let lua = Lua::new();
    let cache = ComponentEngineCache::new(&lua).unwrap();
    let env = cache.new_environment(&lua).unwrap();
    (lua, env)
}

fn eval<T: mlua::FromLuaMulti>(lua: &Lua, env: &Table, code: &str) -> mlua::Result<T> {
    lua.load(code).set_environment(env.clone()).eval()
}

fn vector(table: Table) -> DVec3 {
    assert_eq!(table.raw_len(), 3);
    DVec3::new(
        table.raw_get(1).unwrap(),
        table.raw_get(2).unwrap(),
        table.raw_get(3).unwrap(),
    )
}

fn lua_vec(v: DVec3) -> String {
    format!("{{{:?}, {:?}, {:?}}}", v.x, v.y, v.z)
}

fn close(a: DVec3, b: DVec3, tolerance: f64) -> bool {
    (a - b).abs().max_element() <= tolerance
}

#[track_caller]
fn assert_vec(lua: &Lua, env: &Table, code: &str, expected: [f64; 3]) {
    let got = vector(eval(lua, env, &format!("return {code}")).unwrap());
    assert!(
        close(got, DVec3::from_array(expected), 1e-12),
        "{code} = {got}, expected {expected:?}"
    );
}

#[track_caller]
fn assert_number(lua: &Lua, env: &Table, code: &str, expected: f64) {
    let got: f64 = eval(lua, env, &format!("return {code}")).unwrap();
    assert!(
        (got - expected).abs() <= 1e-12,
        "{code} = {got}, expected {expected}"
    );
}

#[test]
fn vector_calls_return_known_values() {
    let (lua, env) = sandbox();
    let v = |code, expected| assert_vec(&lua, &env, code, expected);
    v("vec3.add({1, 2, 3}, {4, 5, 6})", [5.0, 7.0, 9.0]);
    v("vec3.sub({1, 2, 3}, {4, 5, 6})", [-3.0, -3.0, -3.0]);
    v("vec3.scale({1, -2, 3}, 2)", [2.0, -4.0, 6.0]);
    v("vec3.cross({1, 0, 0}, {0, 1, 0})", [0.0, 0.0, 1.0]);
    v("vec3.normalize({3, 0, 4})", [0.6, 0.0, 0.8]);
    v("vec3.normalize({0, 0, 0})", [0.0, 0.0, 0.0]);
    v("vec3.lerp({0, 0, 0}, {10, 20, 30}, 0.25)", [2.5, 5.0, 7.5]);
    v("vec3.lerp({0, 0, 0}, {10, 0, 0}, 2)", [10.0, 0.0, 0.0]);
    v("vec3.lerp({0, 0, 0}, {10, 0, 0}, -1)", [0.0, 0.0, 0.0]);
    v(
        "vec3.move_towards({0, 0, 0}, {10, 0, 0}, 3)",
        [3.0, 0.0, 0.0],
    );
    v(
        "vec3.move_towards({0, 0, 0}, {1, 0, 0}, 3)",
        [1.0, 0.0, 0.0],
    );
    v(
        "vec3.move_towards({2, 2, 2}, {2, 2, 2}, 1)",
        [2.0, 2.0, 2.0],
    );
    v("vec3.project({3, 4, 5}, {0, 2, 0})", [0.0, 4.0, 0.0]);
    v("vec3.project({3, 4, 5}, {0, 0, 0})", [0.0, 0.0, 0.0]);
    v("vec3.reflect({1, -1, 0}, {0, 2, 0})", [1.0, 1.0, 0.0]);
    v("vec3.reflect({1, -1, 0}, {0, 0, 0})", [1.0, -1.0, 0.0]);
    let n = |code, expected| assert_number(&lua, &env, code, expected);
    n("vec3.dot({1, 2, 3}, {4, 5, 6})", 32.0);
    n("vec3.length({2, 3, 6})", 7.0);
    n("vec3.distance({1, 1, 1}, {3, 4, 7})", 7.0);
    n("vec3.angle({1, 0, 0}, {0, 0, 5})", FRAC_PI_2);
    n("vec3.angle({1, 0, 0}, {-2, 0, 0})", PI);
    n("vec3.angle({1, 0, 0}, {0, 0, 0})", 0.0);
}

#[test]
fn results_are_new_plain_tables_and_arguments_are_unchanged() {
    let (lua, env) = sandbox();
    let unchanged: bool = eval(
        &lua,
        &env,
        r#"
        local a, b = {1, 2, 3}, {4, 5, 6}
        local sum = vec3.add(a, b)
        local turned = euler.rotate({0, 1, 0}, a)
        return sum ~= a and sum ~= b and turned ~= a
            and getmetatable == nil and #sum == 3
            and a[1] == 1 and a[2] == 2 and a[3] == 3
            and b[1] == 4 and b[2] == 5 and b[3] == 6
        "#,
    )
    .unwrap();
    assert!(unchanged);
    // A result is the plain shape transform accepts.
    let table: Table = eval(&lua, &env, "return vec3.add({1, 2, 3}, {0, 0, 0})").unwrap();
    assert!(table.metatable().is_none());
    assert_eq!(table.pairs::<Value, Value>().count(), 3);
}

#[test]
fn wrong_arguments_raise_an_error_naming_the_call_and_argument() {
    let (lua, env) = sandbox();
    for (code, expected) in [
        (
            "vec3.add(1, {1, 2, 3})",
            "vec3.add: argument 1 (a) needs a table of three finite numbers",
        ),
        (
            "vec3.add({1, 2, 3})",
            "vec3.add: argument 2 (b) needs a table of three finite numbers",
        ),
        (
            "vec3.length({1, 2})",
            "vec3.length: argument 1 (v) needs a table of three finite numbers",
        ),
        (
            "vec3.length({1, 2, 3, 4})",
            "vec3.length: argument 1 (v) needs a table",
        ),
        (
            "vec3.dot({0/0, 0, 0}, {1, 1, 1})",
            "vec3.dot: argument 1 (a) needs",
        ),
        (
            "vec3.dot({1, 1, 1}, {1/0, 0, 0})",
            "vec3.dot: argument 2 (b) needs",
        ),
        (
            "vec3.length({'1', 2, 3})",
            "vec3.length: argument 1 (v) needs",
        ),
        (
            "vec3.scale({1, 2, 3}, 0/0)",
            "vec3.scale: argument 2 (s) needs a finite number",
        ),
        (
            "vec3.lerp({1, 2, 3}, {1, 2, 3})",
            "vec3.lerp: argument 3 (t) needs a finite number",
        ),
        (
            "vec3.move_towards({1, 2, 3}, {1, 2, 3}, 'far')",
            "vec3.move_towards: argument 3 (max_distance) needs",
        ),
        (
            "vec3.project({1, 2, 3}, nil)",
            "vec3.project: argument 2 (onto) needs",
        ),
        (
            "vec3.reflect({1, 2, 3}, true)",
            "vec3.reflect: argument 2 (normal) needs",
        ),
        (
            "vec3.cross({1, 2, 3}, {})",
            "vec3.cross: argument 2 (b) needs",
        ),
        (
            "vec3.distance({1, 2, 3}, 4)",
            "vec3.distance: argument 2 (b) needs",
        ),
        ("vec3.normalize()", "vec3.normalize: argument 1 (v) needs"),
        (
            "vec3.angle({}, {1, 2, 3})",
            "vec3.angle: argument 1 (a) needs",
        ),
        ("vec3.sub({1, 2, 3}, 'x')", "vec3.sub: argument 2 (b) needs"),
        (
            "euler.rotate({0, 0, 0}, {1, 0})",
            "euler.rotate: argument 2 (v) needs",
        ),
        (
            "euler.rotate(nil, {1, 0, 0})",
            "euler.rotate: argument 1 (rotation) needs",
        ),
        (
            "euler.forward({0, 1/0, 0})",
            "euler.forward: argument 1 (rotation) needs",
        ),
        ("euler.right(5)", "euler.right: argument 1 (rotation) needs"),
        ("euler.up({})", "euler.up: argument 1 (rotation) needs"),
        (
            "euler.look('up')",
            "euler.look: argument 1 (direction) needs",
        ),
        (
            "euler.look({0, 0, -1}, {0, 0/0, 0})",
            "euler.look: argument 2 (up) needs",
        ),
        (
            "euler.between({1, 0, 0})",
            "euler.between: argument 2 (to) needs",
        ),
        (
            "euler.angle({0, 0, 0}, 1)",
            "euler.angle: argument 2 (b) needs",
        ),
        (
            "euler.slerp({0, 0, 0}, {0, 1, 0})",
            "euler.slerp: argument 3 (t) needs a finite number",
        ),
        (
            "euler.slerp(1, {0, 1, 0}, 0)",
            "euler.slerp: argument 1 (a) needs",
        ),
    ] {
        let error = eval::<Value>(&lua, &env, code).unwrap_err().to_string();
        assert!(error.contains(expected), "{code}: {error}");
    }
    // The libraries are read-only, as `math` is.
    let error = eval::<()>(&lua, &env, "vec3.add = nil")
        .unwrap_err()
        .to_string();
    assert!(error.contains("library table is read-only"), "{error}");
}

#[test]
fn a_creators_own_global_of_the_same_name_wins_in_their_script() {
    let (lua, env) = sandbox();
    let own: String = eval(
        &lua,
        &env,
        "vec3 = { add = function() return 'mine' end }; euler = 7; return vec3.add() .. euler",
    )
    .unwrap();
    assert_eq!(own, "mine7");
    // Another script's environment still has the library.
    let (lua, env) = sandbox();
    assert_number(&lua, &env, "vec3.length({0, 3, 4})", 5.0);
}

/// The platformer's follow camera now places itself with
/// `vec3.add(origin, vec3.scale(pullback, fraction))`. It gives the same
/// bits as the arithmetic it replaced, so its replays cannot change.
#[test]
fn the_follow_camera_rewrite_gives_the_same_bits_as_before() {
    let (lua, env) = sandbox();
    let checked: i64 = eval(
        &lua,
        &env,
        r#"
        local checked = 0
        local values = {0, -0.0, 1e-300, 0.1, -2.5, 3.75, 6.2, 13, 1e9, -7.123456789}
        for _, a in ipairs(values) do for _, b in ipairs(values) do
            for _, f in ipairs({0, 0.07, 0.5, 1, 0.999999, 1.25}) do
                local origin = {a, b + 1.12, -a}
                local horizontal, height = b * math.cos(a), b * math.sin(a)
                local pullback = {horizontal * math.sin(b), height, horizontal * math.cos(b)}
                local before = {
                    origin[1] + pullback[1] * f,
                    origin[2] + height * f,
                    origin[3] + pullback[3] * f,
                }
                local after = vec3.add(origin, vec3.scale(pullback, f))
                for axis = 1, 3 do
                    local x, y = string.format("%a", before[axis]), string.format("%a", after[axis])
                    if x ~= y then error(axis .. ": " .. x .. " ~= " .. y) end
                end
                checked = checked + 1
            end
        end end
        return checked
        "#,
    )
    .unwrap();
    assert_eq!(checked, 600);
}

/// Rotations covering each axis, both signs, and the gimbal-lock cases
/// where the Y angle is a quarter turn.
fn rotation_grid() -> Vec<[f64; 3]> {
    let steps = [-PI, -2.0, -FRAC_PI_2, -0.7, 0.0, 0.3, FRAC_PI_2, 1.9, PI];
    let mut grid = Vec::new();
    for x in steps {
        for y in steps {
            for z in [-2.5, -FRAC_PI_2, 0.0, 0.4, FRAC_PI_2, PI] {
                grid.push([x, y, z]);
            }
        }
    }
    grid
}

fn engine_matrix(angles: [f64; 3]) -> glam::DMat4 {
    Transform {
        translation: [0.0; 3],
        rotation: angles.map(|a| a as f32),
        scale: [1.0; 3],
    }
    .affine_matrix()
}

/// Tolerance against the engine: the transform stores angles as f32.
const ENGINE_TOLERANCE: f64 = 1e-6;

#[test]
fn rotation_calls_agree_with_the_engines_transform_maths() {
    let (lua, env) = sandbox();
    let directions = [
        DVec3::new(1.0, 2.0, 3.0),
        DVec3::new(-0.5, 0.0, 4.0),
        DVec3::new(0.0, -1.0, 0.0),
    ];
    for angles in rotation_grid() {
        // Round the angles to what a transform stores, then compare.
        let stored = angles.map(|a| f64::from(a as f32));
        let r = lua_vec(DVec3::from_array(stored));
        let matrix = engine_matrix(angles);
        for (call, axis) in [
            ("forward", DVec3::NEG_Z),
            ("right", DVec3::X),
            ("up", DVec3::Y),
        ] {
            let got = vector(eval(&lua, &env, &format!("return euler.{call}({r})")).unwrap());
            let expected = matrix.transform_vector3(axis);
            assert!(
                close(got, expected, ENGINE_TOLERANCE),
                "{call} {angles:?}: {got} {expected}"
            );
        }
        for direction in directions {
            let got = vector(
                eval(
                    &lua,
                    &env,
                    &format!("return euler.rotate({r}, {})", lua_vec(direction)),
                )
                .unwrap(),
            );
            let expected = matrix.transform_vector3(direction);
            assert!(close(got, expected, ENGINE_TOLERANCE), "rotate {angles:?}");
        }
        // A blend of a rotation with itself stores a rotation the engine
        // draws the same way, even in gimbal lock.
        let same = vector(eval(&lua, &env, &format!("return euler.slerp({r}, {r}, 0.5)")).unwrap());
        assert!(
            engine_matrix(same.to_array()).abs_diff_eq(matrix, ENGINE_TOLERANCE),
            "slerp round trip {angles:?} -> {same}"
        );
        // The same stored angles as Transform::try_from_affine.
        let from_engine = Transform::try_from_affine(matrix).unwrap();
        assert!(engine_matrix(same.to_array()).abs_diff_eq(
            engine_matrix(from_engine.rotation.map(f64::from)),
            ENGINE_TOLERANCE
        ));
    }
}

#[test]
fn look_between_angle_and_slerp_match_the_engine() {
    let (lua, env) = sandbox();
    for direction in [
        DVec3::new(5.0, 0.0, -4.0),
        DVec3::new(-3.0, 7.0, 3.0),
        DVec3::new(0.0, 0.0, 10.0),
        DVec3::new(0.0, 1.0, 0.0),
        DVec3::new(0.0, -2.0, 0.0),
    ] {
        let looked = vector(
            eval(
                &lua,
                &env,
                &format!("return euler.look({})", lua_vec(direction)),
            )
            .unwrap(),
        );
        let matrix = engine_matrix(looked.to_array());
        assert!(
            close(
                matrix.transform_vector3(DVec3::NEG_Z),
                direction.normalize(),
                ENGINE_TOLERANCE
            ),
            "look {direction}"
        );
        // The same rotation the camera Look At aims with.
        let aimed =
            rot_scene::camera_look_at::aim(DVec3::ZERO, direction, DQuat::IDENTITY).unwrap();
        assert!(
            rotation(looked).dot(aimed).abs() > 1.0 - 1e-9,
            "look {direction} differs from the camera aim"
        );
    }
    // An explicit up rolls the view.
    let rolled = vector(eval(&lua, &env, "return euler.look({0, 0, -1}, {1, 0, 0})").unwrap());
    assert!(close(
        engine_matrix(rolled.to_array()).transform_vector3(DVec3::Y),
        DVec3::X,
        ENGINE_TOLERANCE
    ));
    assert_vec(&lua, &env, "euler.look({0, 0, 0})", [0.0, 0.0, 0.0]);

    for (from, to) in [
        (DVec3::X, DVec3::Y),
        (DVec3::new(1.0, 2.0, 3.0), DVec3::new(-3.0, 0.5, 2.0)),
        (DVec3::Z, -DVec3::Z),
        (DVec3::NEG_Z, DVec3::new(0.0, 0.0, -9.0)),
    ] {
        let turn = vector(
            eval(
                &lua,
                &env,
                &format!("return euler.between({}, {})", lua_vec(from), lua_vec(to)),
            )
            .unwrap(),
        );
        let turned = engine_matrix(turn.to_array()).transform_vector3(from.normalize());
        assert!(
            close(turned, to.normalize(), ENGINE_TOLERANCE),
            "between {from} {to}: {turned}"
        );
    }
    assert_vec(
        &lua,
        &env,
        "euler.between({0, 0, 0}, {1, 0, 0})",
        [0.0, 0.0, 0.0],
    );

    let grid = rotation_grid();
    for (a, b) in grid.iter().zip(grid.iter().rev()).step_by(7) {
        let (ra, rb) = (
            lua_vec(DVec3::from_array(*a)),
            lua_vec(DVec3::from_array(*b)),
        );
        let qa = DQuat::from_mat4(&engine_matrix(*a));
        let qb = DQuat::from_mat4(&engine_matrix(*b));
        let angle: f64 = eval(&lua, &env, &format!("return euler.angle({ra}, {rb})")).unwrap();
        assert!(
            (angle - qa.angle_between(qb)).abs() < ENGINE_TOLERANCE,
            "angle {a:?} {b:?}"
        );
        assert!((0.0..=PI + 1e-12).contains(&angle));
        // The blend takes the shortest arc: halfway is half the angle away.
        let half =
            vector(eval(&lua, &env, &format!("return euler.slerp({ra}, {rb}, 0.5)")).unwrap());
        let qh = DQuat::from_mat4(&engine_matrix(half.to_array()));
        assert!(
            (qa.angle_between(qh) - angle / 2.0).abs() < 1e-5,
            "slerp {a:?} {b:?}"
        );
        for (t, end) in [(0.0, qa), (1.0, qb), (-3.0, qa), (4.0, qb)] {
            let got =
                vector(eval(&lua, &env, &format!("return euler.slerp({ra}, {rb}, {t})")).unwrap());
            let q = DQuat::from_mat4(&engine_matrix(got.to_array()));
            assert!(q.angle_between(end) < 1e-5, "slerp t={t} {a:?} {b:?}");
        }
    }
}

#[test]
fn results_go_straight_into_the_transform_and_host_calls() {
    use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
    use crate::{Engine, Limits};

    let mut scene = empty_component_scene("maths");
    scene.objects.push(simple_object("mover", None));
    attach_file_script(
        &mut scene,
        "mover",
        "move",
        "move-file",
        "Assets/Move.lua",
        r#"return {
            on_update = function(transform, _, dt, host)
                transform.translation = vec3.add(transform.translation, {1, 0, 0})
                transform.rotation = euler.look({1, 0, -1})
                local hit = host.raycast(vec3.scale({0, 1, 0}, 10), euler.up({0, 0, 0}), 5)
                host.log(tostring(hit))
            end,
        }"#,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.object_translation("mover"), Some([2.0, 0.0, 0.0]));
    let matrix = runtime.world_matrices().unwrap()[0];
    let forward = matrix.transform_vector3(DVec3::NEG_Z);
    assert!(
        close(forward, DVec3::new(1.0, 0.0, -1.0).normalize(), 1e-6),
        "{forward}"
    );
}

/// Prints the time per call of a native `vec3.add`, of the same sum
/// written in Lua, and of `euler.forward`. Timing only; run with
/// `--ignored --nocapture`.
#[test]
#[ignore]
fn bench_vec3_add_per_call() {
    let (lua, env) = sandbox();
    for (name, code) in [
        ("vec3.add", "local a, b = {1, 2, 3}, {4, 5, 6} for _ = 1, 200000 do a = vec3.add(a, b) end return a[1]"),
        ("lua add", "local function add(a, b) return {a[1] + b[1], a[2] + b[2], a[3] + b[3]} end local a, b = {1, 2, 3}, {4, 5, 6} for _ = 1, 200000 do a = add(a, b) end return a[1]"),
        ("euler.forward", "local r = {0.1, 0.2, 0.3} local f for _ = 1, 200000 do f = euler.forward(r) end return f[1]"),
    ] {
        let start = std::time::Instant::now();
        let _: f64 = eval(&lua, &env, code).unwrap();
        println!("{name}: {:?} per call", start.elapsed() / 200_000);
    }
}
