//! `on_predict` in one game: what a step may do, what it may not, its
//! limits, and that running one again changes nothing but the answer.
use std::collections::BTreeMap;

use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
use rot_scene::PropertyValue;
use serde_json::{json, Value};

use crate::lua_component_tests::attach_file_script;
use crate::net_predict::{InputValue, PredictInput, PredictState};
use crate::{DiagnosticCode, Engine, Limits, Runtime};

pub(crate) fn node(id: &str, place: [f64; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": place, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

pub(crate) fn block(id: &str, place: [f64; 3], half: [f64; 3], role: &str) -> Value {
    node(
        id,
        place,
        json!([{"id": format!("{id}-collider"), "enabled": true, "type": "collider", "role": role,
            "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": half}}]),
    )
}

/// A capsule whose origin is its centre, 1 high and 0.6 across.
pub(crate) fn character(id: &str) -> Value {
    json!({"id": format!("{id}-body"), "enabled": true, "type": "character_controller",
        "radius": 0.3, "height": 1.0, "offset": [0.0, 0.0, 0.0], "slope_limit_degrees": 45.0,
        "step_height": 0.25, "skin_width": 0.02, "snap_to_ground": 0.2})
}

/// A player at the origin on a floor, with actions to move and jump.
pub(crate) fn scene(objects: Vec<Value>) -> ComponentScene {
    let mut all = vec![node(
        "player",
        [0.0, 0.52, 0.0],
        json!([character("player")]),
    )];
    all.push(block(
        "floor",
        [0.0, -0.5, 0.0],
        [50.0, 0.5, 50.0],
        "blocker",
    ));
    all.extend(objects);
    let file = json!({"format": "rot-scene", "format_version": 23,
    "scene": {"id": "predict", "objects": all, "actions": {
        "move_x": {"kind": {"type": "axis1d", "negative": ["a"], "positive": ["d"], "gamepad": "left_x"}},
        "look": {"kind": {"type": "axis2d", "up": [], "down": [], "left": [], "right": [], "mouse": true}},
        "jump": {"kind": {"type": "button", "keys": ["space"]}},
    }}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

pub(crate) fn attach(scene: &mut ComponentScene, object: &str, name: &str, code: &str) {
    attach_file_script(
        scene,
        object,
        &format!("{object}-{name}"),
        name,
        &format!("Assets/{name}.lua"),
        code,
        BTreeMap::new(),
    );
}

pub(crate) fn play(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

pub(crate) fn right(value: f64) -> ActionFrame {
    ActionFrame(BTreeMap::from([(
        "move_x".into(),
        ActionValue::Axis1d { value },
    )]))
}

pub(crate) fn logs(runtime: &Runtime) -> Vec<String> {
    let logs = runtime.script_logs().iter();
    logs.map(|log| log.message.clone()).collect()
}

/// The player with `step` as the body of its `on_predict`.
fn with_step(step: &str) -> (Engine, Runtime) {
    let mut scene = scene(Vec::new());
    let code = format!("return {{ on_predict = function(state, input, dt, host)\n{step}\nend }}");
    attach(&mut scene, "player", "step", &code);
    play(&scene)
}

fn x(runtime: &Runtime) -> f32 {
    runtime.object_translation("player").unwrap()[0]
}

const WALK: &str = r#"
state.ticks = (state.ticks or 0) + 1
local down = state.grounded and 0 or -4 * dt
local moved = host.move(state, {input.move_x * 6 * dt, down, 0})
state.grounded = moved.grounded
"#;

#[test]
fn a_step_moves_its_object_in_the_tick_of_the_input_and_keeps_its_state() {
    let mut scene = scene(vec![block(
        "wall",
        [3.0, 1.0, 0.0],
        [0.5, 1.0, 2.0],
        "blocker",
    )]);
    let code = format!(
        r#"return {{
          on_predict = function(state, input, dt, host) {WALK} end,
          on_update = function(_, _, _, h)
            local state = h.net.state(h.self)
            if state then h.log(string.format("%d %s", state.ticks, state.grounded)) end
          end,
          on_late_update = function(t, _, _, h) h.log(string.format("late %.3f", t.translation[1])) end,
        }}"#
    );
    attach(&mut scene, "player", "walk", &code);
    let (mut engine, mut runtime) = play(&scene);
    engine.step_with_input(&mut runtime, &right(1.0)).unwrap();
    assert!((x(&runtime) - 0.1).abs() < 1.0e-3, "{}", x(&runtime));
    assert_eq!(logs(&runtime), ["late 0.100"]);
    engine.step_with_input(&mut runtime, &right(1.0)).unwrap();
    assert_eq!(logs(&runtime), ["1 true", "late 0.200"]);
    for _ in 0..60 {
        engine.step_with_input(&mut runtime, &right(1.0)).unwrap();
    }
    // The wall's face is at 2.5 and the capsule is 0.3 across.
    assert!((2.1..2.21).contains(&x(&runtime)), "{}", x(&runtime));
    let standing = runtime.object_translation("player").unwrap()[1];
    assert!((0.5..0.54).contains(&standing), "{standing}");
}

#[test]
fn everything_that_cannot_be_repeated_is_refused_by_name() {
    for (code, message) in [
        ("host.log('x')", "host.log cannot be used in on_predict"),
        (
            "host.self:destroy()",
            "host.self cannot be used in on_predict",
        ),
        (
            "host.find('floor')",
            "host.find cannot be used in on_predict",
        ),
        ("host.emit('x')", "host.emit cannot be used in on_predict"),
        (
            "host.assets.load('x', print)",
            "host.assets cannot be used in on_predict",
        ),
        (
            "host.globals.x = 1",
            "host.globals cannot be used in on_predict",
        ),
        (
            "host.net.send('x')",
            "host.net cannot be used in on_predict",
        ),
        (
            "host.save.set('x', 1)",
            "host.save cannot be used in on_predict",
        ),
        (
            "local t = host.time",
            "host.time cannot be used in on_predict",
        ),
        (
            "host.action('jump')",
            "host.action cannot be used in on_predict",
        ),
        ("host.wait(1)", "host.wait cannot be used in on_predict"),
        ("host.kept = 1", "host is read-only"),
        ("math.random()", "math.random cannot be used in on_predict"),
        (
            "math.randomseed(1)",
            "math.randomseed cannot be used in on_predict",
        ),
        (
            "coroutine.wrap(function() end)",
            "coroutine.wrap cannot be used in on_predict",
        ),
        ("math.floor = 1", "read-only"),
        ("input.move_x = 1", "input is read-only"),
        ("local v = input.fly", "unknown input action 'fly'"),
        (
            "host.raycast({0, 0, 0}, {0, 1, 0}, 5, {sensors = true})",
            "takes no options",
        ),
        ("host.raycast({0, 0, 0}, {0, 0, 0}, 5)", "needs a direction"),
        (
            "host.move(state, {0, 0/0, 0})",
            "host.move needs 3 finite numbers",
        ),
        ("return state", "on_predict returns nothing"),
        ("state.f = function() end", "state.f holds a function"),
        ("state.t = host", "state.t holds a table with a metatable"),
        ("state.t = {}; state.t.t = state.t", "refers back"),
        ("state.t = {{{1}}}", "nested deeper"),
        ("state.t = {1, nil, 3}", "neither a list"),
        ("state.t = {1, x = 2}", "neither a list"),
        ("state[1] = 2", "key that is not text"),
        ("state.n = 0/0", "state.n holds a number that is not finite"),
        (
            "state.n = 1e300",
            "state.n holds a number that is not finite",
        ),
        ("state.s = ('x'):rep(65)", "more than 64 bytes"),
        (
            "state.t = {}; for i = 1, 33 do state.t[i] = i end",
            "more than 32 values",
        ),
        (
            "for i = 1, 12 do state['k' .. i] = ('x'):rep(60) end",
            "larger than 500 bytes",
        ),
        (
            "state.rotation[2] = 20000",
            "rotation must stay within 10000 radians",
        ),
        (
            "host.move(state, {0, 1e30, 0})",
            "host.move goes at most 20000 units",
        ),
        (
            "state.translation = nil",
            "state.translation needs 3 finite numbers",
        ),
        (
            "state.translation[1] = 20000",
            "translation must stay within",
        ),
        (
            "for i = 1, 33 do host.move(state, {0, 0, 0}) end",
            "at most 32 moves and rays",
        ),
    ] {
        let (mut engine, mut runtime) = with_step(code);
        let error = engine.step(&mut runtime).expect_err(code);
        assert!(error.message.contains(message), "{code}: {}", error.message);
    }
}

#[test]
fn an_endless_step_ends_at_its_own_instruction_limit() {
    for code in [
        "while true do end",
        "pcall(function() while true do end end)",
    ] {
        let (mut engine, mut runtime) = with_step(code);
        let error = engine.step(&mut runtime).expect_err(code);
        assert_eq!(error.code, DiagnosticCode::InstructionLimit, "{code}");
    }
    // The next callback of the tick has its whole limit again.
    let mut scene = scene(Vec::new());
    attach(
        &mut scene,
        "player",
        "busy",
        r#"return {
          on_predict = function(state) for i = 1, 10000 do state.n = i end end,
          on_late_update = function() for i = 1, 200000 do end end,
        }"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    engine.step(&mut runtime).unwrap();
}

#[test]
fn only_the_state_goes_on_from_one_run_to_the_next() {
    let mut scene = scene(Vec::new());
    attach(
        &mut scene,
        "player",
        "leaky",
        r#"
        local count = 0
        local shared = require("shared")
        return {
          properties = { speed = 2.0, list = {"number", 1, 2} },
          on_update = function(_, props, _, h)
            count = count + 100
            shared.count = shared.count + 100
            props.speed = props.speed + 1
            local state = h.net.state(h.self)
            if state then
              h.log(table.concat({state.count, state.shared, state.global, state.speed, state.runs}, " "))
            end
          end,
          on_predict = function(state, _, _, host)
            count = count + 1
            shared.count = shared.count + 1
            seen = (seen or 0) + 1
            host.properties.list[1] = host.properties.list[1] + 1
            assert(host.properties.list[1] == 2)
            state.count, state.shared, state.global = count, shared.count, seen
            state.speed = host.properties.speed
            host.properties.speed = 50
            state.runs = (state.runs or 0) + 1
          end,
        }"#,
    );
    scene.script_modules.insert(
        "Assets/shared.lua".into(),
        ScriptFile {
            asset_id: "asset-shared".into(),
            path: "Assets/shared.lua".into(),
            text: "return { count = 0 }".into(),
        },
    );
    let (mut engine, mut runtime) = play(&scene);
    let mut seen = Vec::new();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        seen.extend(logs(&runtime));
    }
    // Locals, globals and modules start over; a property that on_update
    // wrote is read; the state counts on.
    assert_eq!(seen, ["1.0 1.0 1.0 3.0 1.0", "1.0 1.0 1.0 4.0 2.0"]);
}

#[test]
fn a_reference_property_is_refused_by_name_and_plain_ones_are_read() {
    let mut scene = scene(Vec::new());
    attach_file_script(
        &mut scene,
        "player",
        "player-refs",
        "refs",
        "Assets/refs.lua",
        r#"return {
          properties = { target = "object", speed = 1.0 },
          on_predict = function(state, _, _, host)
            state.speed = host.properties.speed
            state.missing = host.properties.nothing == nil
            local t = host.properties.target
          end,
        }"#,
        BTreeMap::from([(
            "target".into(),
            PropertyValue::ObjectRef(Some("floor".into())),
        )]),
    );
    let (mut engine, mut runtime) = play(&scene);
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("host.properties.target is a reference"),
        "{}",
        error.message
    );
}

#[test]
fn input_reads_as_the_action_kinds_and_rays_meet_what_stands_still() {
    let code = r#"
      assert(input.jump.pressed and input.jump.held and not input.jump.released)
      assert(input.look[1] == 3.25 and input.look[2] == -1)
      assert(input.move_x == 0)
      local hit = host.raycast(state.translation, {0, -2, 0}, 5)
      assert(hit.object_id == "floor" and hit.normal[2] == 1)
      assert(math.abs(hit.distance - 0.52) < 1e-5 and hit.point[2] == 0)
      assert(host.raycast(state.translation, {0, 1, 0}, 5) == nil)
      state.done = true"#;
    let (mut engine, mut runtime) = with_step(code);
    let button = ButtonState {
        held: true,
        pressed: true,
        released: false,
    };
    let frame = ActionFrame(BTreeMap::from([
        ("jump".into(), ActionValue::Button(button)),
        ("look".into(), ActionValue::Axis2d { x: 3.25, y: -1.0 }),
    ]));
    engine.step_with_input(&mut runtime, &frame).unwrap();
}

#[test]
fn steps_go_through_dynamic_bodies_and_their_own_colliders() {
    let mut crate_ = block("crate", [1.0, 0.5, 0.0], [0.4, 0.5, 0.4], "blocker");
    crate_["components"].as_array_mut().unwrap().push(json!({
        "id": "crate-rb", "enabled": true, "type": "rigid_body", "body_type": "dynamic", "mass": 1.0}));
    let mut shield = block("shield", [0.5, 0.0, 0.0], [0.05, 0.4, 0.4], "blocker");
    shield["parent"] = json!("player");
    let mut scene = scene(vec![crate_, shield]);
    let code = format!("return {{ on_predict = function(state, input, dt, host) {WALK} end }}");
    attach(&mut scene, "player", "walk", &code);
    let (mut engine, mut runtime) = play(&scene);
    for _ in 0..12 {
        engine.step_with_input(&mut runtime, &right(1.0)).unwrap();
    }
    assert!((x(&runtime) - 1.2).abs() < 0.01, "{}", x(&runtime));
}

#[test]
fn what_another_script_does_to_the_object_goes_into_the_state() {
    let mut scene = scene(vec![node("wind", [9.0, 0.0, 9.0], json!([]))]);
    let code = format!("return {{ on_predict = function(state, input, dt, host) {WALK} end }}");
    attach(&mut scene, "player", "walk", &code);
    attach(
        &mut scene,
        "wind",
        "wind",
        r#"local ticks = 0
        return { on_update = function(_, _, _, h)
          ticks = ticks + 1
          if ticks == 3 then
            local player = h.find("player")
            local pose = player.transform
            pose.translation[1] = pose.translation[1] + 5
            pose.rotation = {0, 1, 0}
            player:set_transform(pose)
          end
        end }"#,
    );
    let (mut engine, mut runtime) = play(&scene);
    for tick in 1..=5 {
        engine.step_with_input(&mut runtime, &right(1.0)).unwrap();
        let pushed = if tick >= 3 { 5.0 } else { 0.0 };
        let expected = 0.1 * tick as f32 + pushed;
        assert!(
            (x(&runtime) - expected).abs() < 1.0e-3,
            "tick {tick}: {}",
            x(&runtime)
        );
    }
    let turned = runtime.component_transforms().unwrap()[0].rotation[1];
    assert!((turned - 1.0).abs() < 1.0e-5, "{turned}");
}

#[test]
fn only_the_first_script_steps_and_the_console_says_so() {
    let mut scene = scene(Vec::new());
    for name in ["one", "two"] {
        attach(
            &mut scene,
            "player",
            name,
            "return { on_predict = function(state) state.translation[1] = state.translation[1] + 1 end }",
        );
    }
    let (mut engine, mut runtime) = play(&scene);
    engine.step(&mut runtime).unwrap();
    assert_eq!(x(&runtime), 1.0);
    assert_eq!(
        logs(&runtime),
        ["player: only the first of its scripts with on_predict runs it"]
    );
}

#[test]
fn without_a_controller_a_move_answers_nil_and_leaves_the_state() {
    let mut scene = scene(Vec::new());
    scene.objects[0].components[0].enabled = false;
    attach(
        &mut scene,
        "player",
        "walk",
        "return { on_predict = function(state, _, _, host) assert(host.move(state, {1, 0, 0}) == nil) end }",
    );
    let (mut engine, mut runtime) = play(&scene);
    engine.step(&mut runtime).unwrap();
    assert_eq!(x(&runtime), 0.0);
}

#[test]
fn a_trigger_hears_a_stepping_character_once() {
    let mut scene = scene(vec![block(
        "gate",
        [1.0, 0.5, 0.0],
        [0.2, 0.5, 1.0],
        "sensor",
    )]);
    let code = format!(
        r#"return {{
          on_predict = function(state, input, dt, host)
            -- Looked at from several places, moved once.
            for i = 1, 5 do
              host.move({{translation = {{i * 0.4, 0.52, 0}}, rotation = {{0, 0, 0}}}}, {{0.2, 0, 0}})
            end
            {WALK}
          end,
          on_trigger_enter = function(_, _, other, h) h.log("in " .. h.self.id) end,
          on_trigger_exit = function(_, _, other, h) h.log("out " .. h.self.id) end,
        }}"#
    );
    attach(&mut scene, "player", "walk", &code);
    let (mut engine, mut runtime) = play(&scene);
    let mut heard = Vec::new();
    for tick in 0..30 {
        engine.step_with_input(&mut runtime, &right(1.0)).unwrap();
        heard.extend(logs(&runtime).into_iter().map(|log| (tick, log)));
    }
    let names: Vec<&str> = heard.iter().map(|(_, log)| log.as_str()).collect();
    assert_eq!(names, ["in player", "out player"], "{heard:?}");
    // Its body reaches the gate at 0.5, five ticks in.
    assert!((4..=7).contains(&heard[0].0), "{heard:?}");
}

#[test]
fn a_step_run_again_gives_the_same_answer_and_changes_no_physics() {
    let platform = {
        let mut platform = block("platform", [-1.5, 0.1, 0.0], [0.6, 0.1, 1.0], "blocker");
        platform["components"].as_array_mut().unwrap().push(json!({
            "id": "platform-rb", "enabled": true, "type": "rigid_body",
            "body_type": "kinematic", "mass": 1.0}));
        platform
    };
    let mut scene = scene(vec![
        block("wall", [3.0, 1.0, 0.0], [0.5, 1.0, 2.0], "blocker"),
        block("gate", [1.0, 0.5, 0.0], [0.2, 0.5, 1.0], "sensor"),
        platform,
    ]);
    let code = format!("return {{ on_predict = function(state, input, dt, host) {WALK} end }}");
    attach(&mut scene, "player", "walk", &code);
    let (mut engine, mut runtime) = play(&scene);
    engine.step(&mut runtime).unwrap();
    let physics = runtime.component_world.as_ref().unwrap().physics.clone();
    let fingerprint = || physics.as_ref().unwrap().borrow().fingerprint();
    let before = fingerprint();
    let run = |ticks: usize| {
        engine.with_step(&runtime, "player", |step| {
            let mut state = PredictState::at([0.0, 0.52, 0.0], [0.0; 3]);
            (0..ticks)
                .map(|tick| {
                    // Right into the wall, then left over the platform.
                    let value = if tick < 40 { 1.0 } else { -0.7 };
                    let input = PredictInput(vec![(2, InputValue::Axis(value))]);
                    state = step(&state, &input).state;
                    state.clone()
                })
                .collect::<Vec<_>>()
        })
    };
    let first = run(120);
    assert_eq!(run(120), first);
    // From the middle on, and what a state holds after a trip as JSON.
    let json = serde_json::to_string(&first[60]).unwrap();
    let mut state: PredictState = serde_json::from_str(&json).unwrap();
    assert_eq!(state, first[60]);
    engine.with_step(&runtime, "player", |step| {
        for expected in &first[61..] {
            let input = PredictInput(vec![(2, InputValue::Axis(-0.7))]);
            state = step(&state, &input).state;
            assert_eq!(state, *expected);
        }
    });
    let highest = first.iter().map(|state| state.translation[1]);
    let highest = highest.fold(0.0, f32::max);
    let last = first[119].translation;
    assert!(
        highest > 0.7,
        "stepped onto the platform: {highest}, {last:?}"
    );
    assert_eq!(fingerprint(), before);
    assert!(x(&runtime).abs() < 1.0e-3);
}
