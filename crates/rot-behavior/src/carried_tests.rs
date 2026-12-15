//! `on_carry` and `host.carried`: a kept script's own data across scene
//! changes, copied by value, with refusals that name the key.
use std::collections::BTreeMap;

use rot_scene::component_scene::ComponentScene;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession};

const A: &str = "a.scene.json";
const B: &str = "b.scene.json";

fn session() -> SceneSession {
    SceneSession::new(
        vec![(A.into(), "a".into()), (B.into(), "b".into())],
        A.into(),
    )
}

/// The counter keeps itself, counts its ticks and loads the other scene
/// each tick. `carry` is the body of its `on_carry`.
const COUNTER: &str = r#"
local count, here = 0, "a"
local me, saved_host
return {
    on_start = function(_, _, host)
        me, saved_host = host.self, host
        host.keep(me)
        local carried = host.carried
        if carried then
            count = carried.count
            here = carried.here == "a" and "b" or "a"
            -- A fresh copy each read: changing it changes nothing kept.
            carried.count = 99
            host.log(string.format("start %d in %s from %s at %g %s %s", count, here,
                carried.here, host.carried.spot[2], tostring(host.carried.deep.yes),
                host.carried.deep[1]))
        else
            host.log("start nothing " .. tostring(carried))
        end
    end,
    on_update = function(_, _, _, host)
        count = count + 1
        host.load_scene(here == "a" and "b" or "a")
    end,
    on_carry = function()
        CARRY
    end,
}"#;

const PLAIN: &str =
    r#"return { count = count, here = here, spot = { 1, 2, 3 }, deep = { yes = true, "first" } }"#;

fn scene(id: &str, carry: &str) -> ComponentScene {
    let mut scene = empty_component_scene(id);
    scene.objects.push(simple_object("counter", None));
    attach_file_script(
        &mut scene,
        "counter",
        "counter-script",
        "counter-file",
        "Assets/Counter.lua",
        &COUNTER.replace("CARRY", carry),
        BTreeMap::new(),
    );
    scene
}

fn logs(runtime: &mut Runtime) -> Vec<String> {
    runtime
        .take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect()
}

/// Take the committed load and start its destination with what was kept,
/// as the editor, the player and Play Checks do.
fn change(source: &mut Runtime, file: &str, carry: &str) -> (Engine, Runtime) {
    assert_eq!(
        source.take_scene_request(),
        Some(SceneRequest::Load(file.into()))
    );
    let mut destination = scene(if file == A { "a" } else { "b" }, carry);
    destination.objects.clear();
    destination.objects.push(simple_object("ground", None));
    let arrival = source.carry_kept_into(&mut destination).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let next = engine
        .reset_component_with_session(
            &destination,
            0,
            false,
            source.scene_session_for(file.into()).with_kept(arrival),
        )
        .unwrap();
    (engine, next)
}

fn start(carry: &str) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(&scene("a", carry), 0, false, session())
        .unwrap();
    (engine, runtime)
}

#[test]
fn a_count_is_carried_by_value_across_two_scene_changes() {
    let (mut engine, mut a) = start(PLAIN);
    assert_eq!(logs(&mut a), ["start nothing nil"]);
    engine.step(&mut a).unwrap();
    let (mut engine, mut b) = change(&mut a, B, PLAIN);
    assert_eq!(logs(&mut b), ["start 1 in b from a at 2 true first"]);
    engine.step(&mut b).unwrap();
    let (_engine, mut again) = change(&mut b, A, PLAIN);
    assert_eq!(logs(&mut again), ["start 2 in a from b at 2 true first"]);
}

#[test]
fn a_kept_script_without_on_carry_reads_nil() {
    let (mut engine, mut a) = start("return nil");
    engine.step(&mut a).unwrap();
    let (_engine, mut b) = change(&mut a, B, "return nil");
    assert_eq!(logs(&mut b), ["start nothing nil"]);
}

/// A refused carry refuses the load with a warning; the scene goes on.
fn refusal(carry: &str) -> String {
    let (mut engine, mut a) = start(carry);
    engine.step(&mut a).unwrap();
    assert_eq!(a.take_scene_request(), None, "{carry}");
    let logs = logs(&mut a);
    let refused: Vec<_> = logs
        .iter()
        .filter(|log| log.starts_with("Scene load refused."))
        .collect();
    assert_eq!(refused.len(), 1, "{carry}: {logs:?}");
    // The next tick runs and asks again.
    engine.step(&mut a).unwrap();
    refused[0].clone()
}

#[test]
fn a_function_a_handle_or_a_cycle_is_refused_by_its_key() {
    for (carry, expected) in [
        (
            "return { wave = { next = function() end } }",
            r#"Scene load refused. Assets/Counter.lua on "counter": on_carry: key "wave.next" holds a function; on_carry returns numbers, Booleans, text and tables of them"#,
        ),
        ("return { who = me }", r#"key "who" holds a handle"#),
        (
            "local t = { list = {} } t.list[1] = t return { t = t }",
            r#"key "t.list[1]" refers back to a table that holds it"#,
        ),
        ("return 5", "on_carry returns a table or nil, got integer"),
        ("return { [true] = 1 }", "has a key that is not text"),
        (
            "return { n = 0/0 }",
            r#"key "n" holds a number that is not finite"#,
        ),
        ("error(\"nope\")", "Assets/Counter.lua:26: nope"),
        (
            "return { n = saved_host.find(\"counter\") }",
            "host access requires an active Script callback",
        ),
    ] {
        let refused = refusal(carry);
        assert!(refused.contains(expected), "{carry}:\n{refused}");
    }
}

#[test]
fn carried_data_has_a_size_limit() {
    for (carry, expected) in [
        (
            r#"return { text = string.rep("x", 64 * 1024) }"#,
            "on_carry returns more than 64 KiB of text",
        ),
        (
            "local t = {} for i = 1, 4096 do t[i] = i end return t",
            "on_carry returns more than 4096 keys and values",
        ),
        (
            "local t = {} local top = t for i = 1, 16 do t.x = {} t = t.x end return top",
            "on_carry returns tables nested deeper than 16",
        ),
    ] {
        let refused = refusal(carry);
        assert!(refused.contains(expected), "{carry}:\n{refused}");
    }
    // Just inside each limit carries.
    for carry in [
        r#"return { t = string.rep("x", 64 * 1024 - 2) }"#,
        "local t = {} for i = 1, 2048 do t[i] = i end return t",
        "local t = {} local top = t for i = 1, 15 do t.x = {} t = t.x end return top",
    ] {
        let (mut engine, mut a) = start(carry);
        engine.step(&mut a).unwrap();
        assert_eq!(
            a.take_scene_request(),
            Some(SceneRequest::Load(B.into())),
            "{carry}"
        );
    }
}

#[test]
fn an_endless_on_carry_hits_the_instruction_limit_and_refuses_the_load() {
    let refused = refusal("while true do end");
    assert!(refused.contains("instruction"), "{refused}");
}
