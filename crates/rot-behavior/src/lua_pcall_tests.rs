//! `pcall`: caught script errors, limits it never catches, and the rule for
//! changes a failed call staged before it failed.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{DiagnosticCode, Engine, Limits, Runtime};

fn scene_with(code: &str, per_slot: bool) -> ComponentScene {
    let mut scene = empty_component_scene("pcall");
    scene.objects.push(simple_object("mover", None));
    attach_file_script(
        &mut scene,
        "mover",
        "mover-script",
        "mover-file",
        "Assets/Scripts/Mover.lua",
        code,
        BTreeMap::new(),
    );
    if per_slot {
        // Two updating scripts on one object keep the scripts off the batch.
        attach_file_script(
            &mut scene,
            "mover",
            "mover-extra",
            "extra-file",
            "Assets/Extra.lua",
            "return { on_update = function() end }",
            BTreeMap::new(),
        );
    }
    scene
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

fn logs(runtime: &mut Runtime) -> Vec<String> {
    runtime
        .take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect()
}

#[test]
fn a_caught_error_lets_the_tick_continue_and_names_the_file_and_line() {
    let code = r#"
local count = 0
return {
    on_update = function(transform, _, _, host)
        local ok, message = pcall(function()
            error("bad wave")
        end)
        host.log(tostring(ok) .. " " .. message)
        local ok2, message2 = pcall(assert, false, "no prefab")
        host.log(tostring(ok2) .. " " .. message2)
        local ok3, message3 = pcall(function() return vec3.add(1, 2) end)
        host.log(tostring(ok3) .. " " .. message3)
        local ok4, a, b = pcall(function(x, y) return x + y, "sum" end, 2, 3)
        host.log(tostring(ok4) .. " " .. a .. " " .. b)
        host.log(table.concat({pcall(5)}, " ", 2))
        count = count + 1
        transform.translation[1] = count
    end,
}
"#;
    for per_slot in [false, true] {
        let scene = scene_with(code, per_slot);
        let (mut engine, mut runtime) = start(&scene);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("mover").unwrap()[0], 2.0);
        let logs = logs(&mut runtime);
        assert_eq!(logs[0], "false Assets/Scripts/Mover.lua:6: bad wave");
        assert_eq!(logs[1], "false no prefab");
        assert!(
            logs[2].starts_with("false Assets/Scripts/Mover.lua:11: "),
            "{}",
            logs[2]
        );
        assert_eq!(logs[3], "true 5 sum");
        assert_eq!(logs[4], "pcall needs a function, got number");
    }
}

/// The first tick that fails within three; engine coroutines started in a
/// tick first run in a later one.
fn failure(code: &str) -> crate::Diagnostic {
    let scene = scene_with(code, false);
    let (mut engine, mut runtime) = start(&scene);
    for _ in 0..3 {
        if let Err(error) = engine.step(&mut runtime) {
            return error;
        }
    }
    panic!("no tick failed: {code}")
}

#[test]
fn a_wrapped_endless_loop_still_fails_the_tick_with_the_instruction_limit() {
    for wrapped in [
        "pcall(function() while true do end end)",
        "pcall(pcall, function() while true do end end)",
        "local ok = pcall(function() pcall(function() while true do end end) end)",
        // Caught inside, then the outer code keeps going: still a breach.
        "local ok = pcall(function() local ok = pcall(function() while true do end end) end) \
         while not ok do end",
    ] {
        let code = format!("return {{ on_update = function() {wrapped} end }}");
        let error = failure(&code);
        assert_eq!(error.code, DiagnosticCode::InstructionLimit, "{wrapped}");
        assert!(error.message.contains("instruction budget"), "{error}");
    }
}

#[test]
fn a_wrapped_runaway_allocation_still_fails_the_tick() {
    for wrapped in [
        r#"local ok, m = pcall(function() local s = "x" while true do s = s .. s end end)"#,
        r#"local ok, m = pcall(string.rep, "x", 1 << 40)"#,
        r#"local ok, m = pcall(function() return string.rep("x", 1 << 40) end)"#,
    ] {
        let code = format!("return {{ on_update = function() {wrapped} end }}");
        let error = failure(&code);
        assert_eq!(
            error.code,
            DiagnosticCode::MemoryLimit,
            "{wrapped}: {error}"
        );
    }
}

#[test]
fn a_wrapped_limit_inside_a_coroutine_still_fails_the_tick() {
    for wrapped in [
        // A pcall inside a coroutine.
        "local co = coroutine.create(function() pcall(function() while true do end end) end) \
         coroutine.resume(co)",
        // A coroutine resumed inside a pcall; resume itself reports the
        // breach as a return value, and pcall raises it again.
        "local co = coroutine.create(function() while true do end end) \
         pcall(function() coroutine.resume(co) end)",
        "pcall(coroutine.wrap(function() while true do end end))",
        // A coroutine resumed by the engine.
        "host.start_coroutine(function() pcall(function() while true do end end) end)",
    ] {
        let code = format!("return {{ on_update = function(_, _, _, host) {wrapped} end }}");
        let error = failure(&code);
        assert_eq!(error.code, DiagnosticCode::InstructionLimit, "{wrapped}");
    }
    let error = failure(
        r#"return { on_update = function()
            local co = coroutine.create(function()
                pcall(function() local s = "x" while true do s = s .. s end end)
            end)
            coroutine.resume(co)
        end }"#,
    );
    assert_eq!(error.code, DiagnosticCode::MemoryLimit, "{error}");
}

#[test]
fn a_wait_inside_pcall_fails_the_tick_with_a_plain_message() {
    let error = failure(
        "return { on_update = function(_, _, _, host) \
         host.start_coroutine(function() pcall(host.wait, 1) end) end }",
    );
    assert!(
        error.message.contains("cannot run inside pcall"),
        "{}",
        error.message
    );
}

#[test]
fn pcall_nesting_is_bounded() {
    let code = r#"
return { on_update = function(_, _, _, host)
    local function deeper(n) return pcall(deeper, n + 1) end
    local results = {deeper(0)}
    host.log(#results .. " " .. tostring(results[#results - 1]) .. " " .. results[#results])
end }
"#;
    let scene = scene_with(code, false);
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    // The deepest pcall's failure is caught by the one above it, and the 31
    // pcalls outside that one each add their `true`.
    assert_eq!(
        logs(&mut runtime),
        ["33 false Assets/Scripts/Mover.lua:3: pcall nests deeper than 32"]
    );
}

const DOOR: &str = r#"
return {
    functions = {
        jam = function(_, host, x)
            local pose = host.self.transform
            pose.translation[1] = x
            host.self:set_transform(pose)
            error("jammed")
        end,
    },
}
"#;

const LEVER: &str = r#"
return {
    on_update = function(transform, _, _, host)
        if host.frame() ~= 2 then return end
        local door = host.find("door"):script("Door")
        local ok, message = pcall(door.call, door, "jam", 4)
        host.log(tostring(ok) .. " " .. message)
        local ok2, message2 = pcall(function() return door:call("missing") end)
        host.log(tostring(ok2) .. " " .. message2)
        transform.translation[1] = 1
    end,
}
"#;

/// The rule: `pcall` undoes nothing. A change a failed call staged before it
/// failed is kept and commits with the tick.
#[test]
fn a_caught_script_call_failure_keeps_what_it_changed_before_failing() {
    for per_slot in [false, true] {
        let mut scene = scene_with(LEVER, per_slot);
        scene.objects.push(simple_object("door", None));
        attach_file_script(
            &mut scene,
            "door",
            "door-script",
            "door-file",
            "Assets/Door.lua",
            DOOR,
            BTreeMap::new(),
        );
        let (mut engine, mut runtime) = start(&scene);
        let mut all = Vec::new();
        for _ in 0..3 {
            engine.step(&mut runtime).unwrap();
            all.extend(logs(&mut runtime));
        }
        let logs = all;
        assert_eq!(logs[0], "false Assets/Door.lua:8: jammed", "{logs:?}");
        assert!(logs[1].starts_with("false "), "{logs:?}");
        assert!(
            logs[1].contains("offers no function \"missing\""),
            "{logs:?}"
        );
        assert_eq!(runtime.object_translation("door").unwrap()[0], 4.0);
        assert_eq!(runtime.object_translation("mover").unwrap()[0], 1.0);
    }
}

#[test]
fn an_uncaught_error_still_fails_the_tick() {
    let error = failure("return { on_update = function() error('plain') end }");
    assert_eq!(error.code, DiagnosticCode::Runtime);
    assert!(error.message.contains("plain"), "{error}");
}
