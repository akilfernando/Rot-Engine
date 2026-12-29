//! Call Script Function in a Visual Script: each target, argument and result
//! type, each failure, and the same result in a recorded check.
use std::collections::BTreeMap;
use std::sync::{atomic::AtomicBool, Arc};

use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::{ColliderRole, PropertyValue, RigidBodyType, StateValue};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::play_check::{self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection};
use crate::visual_script_flow_tests::attach_visual;
use crate::{Engine, Limits, Runtime};

const PLACE: &str = "On Update › Call Script Function (events[0].actions[0])";

/// Offers one function per case the tests call.
const DOOR: &str = r##"
local health = 100
return {
    properties = { label = "front" },
    functions = {
        take_damage = function(properties, host, amount)
            health = health - amount
            host.log(string.format("%s %s %d", host.self.id, properties.label, health))
            return health
        end,
        describe = function(_, host, ...)
            local parts = {}
            for index = 1, select("#", ...) do
                local value = select(index, ...)
                if type(value) == "table" then
                    parts[#parts + 1] = value[1] .. "/" .. value[2] .. "/" .. value[3]
                elseif type(value) == "userdata" then
                    parts[#parts + 1] = "object " .. value.id
                else
                    parts[#parts + 1] = type(value) .. " " .. tostring(value)
                end
            end
            host.log(table.concat(parts, ", "))
        end,
        give = function(_, host, what)
            return ({
                number = 5, boolean = true, text = "five", vector = { 1, 2, 3 }, object = host.self,
                big = 9007199254740993, pair = { 1, 2 }, four = { 1, 2, 3, 4 }, keyed = { x = 1 },
                words = { "a", "b", "c" },
            })[what]
        end,
        fail = function() error("the hinge broke") end,
        wait = function(_, host) host.log("before") host.wait(1) host.log("after") end,
        later = function(_, host)
            host.start_coroutine(function() host.wait_frames(1) host.log("later") end)
        end,
        remove = function(_, host) host.destroy(host.self) host.log("removed") end,
        spin = function() while true do end end,
        infinite = function() return 1 / 0 end,
        lift = function(_, host)
            local pose = host.self.transform
            pose.translation[2] = pose.translation[2] + 2
            host.self:set_transform(pose)
            return pose.translation[2]
        end,
        ["end"] = function(_, host) host.log("keyword") end,
        ["say \"hi\"\n]]"] = function(_, host) host.log("quoted") end,
    },
}
"##;

fn lua(scene: &mut ComponentScene, object: &str, id: &str, code: &str) {
    attach_file_script(
        scene,
        object,
        id,
        &format!("{id}-file"),
        &format!("Assets/{id}.lua"),
        code,
        BTreeMap::new(),
    );
}

/// Turn off the script `id` on the door.
fn disable(scene: &mut ComponentScene, id: &str) {
    for component in &mut scene.objects[0].components {
        if component.id == id {
            component.enabled = false;
            if let Component::Script { binding, .. } = &mut component.kind {
                binding.enabled = false;
            }
        }
    }
}

/// `caller` runs `json`, whose `door` variable is the object `door`.
fn scene_with(json: &str) -> ComponentScene {
    let mut scene = empty_component_scene("visual-calls");
    scene.objects.push(simple_object("door", None));
    scene.objects.push(simple_object("caller", None));
    lua(&mut scene, "door", "Door", DOOR);
    attach_visual(&mut scene, "caller", json);
    point_at_door(&mut scene, "caller");
    scene
}

fn point_at_door(scene: &mut ComponentScene, object: &str) {
    let node = scene
        .objects
        .iter_mut()
        .find(|node| node.id == object)
        .unwrap();
    for component in &mut node.components {
        if let Component::Script { binding, .. } = &mut component.kind {
            binding
                .properties
                .insert("door".into(), PropertyValue::ObjectRef(Some("door".into())));
        }
    }
}

const VARIABLES: &str = r#"{ "name": "door", "type": "object" }, { "name": "empty", "type": "object" },
    { "name": "count", "value": 7 }, { "name": "on", "value": false }, { "name": "label", "value": "old" },
    { "name": "aim", "value": [9, 9, 9] }"#;

/// One call each tick, then a log of `then`.
fn update(keys: &str, then: &str) -> String {
    format!(
        r#"{{ "variables": [{VARIABLES}], "events": [{{ "on": "update", "actions": [
            {{ "do": "call_script_function", {keys} }}, {{ "do": "log", "message": {then} }}] }}] }}"#
    )
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

fn take(runtime: &mut Runtime) -> Vec<String> {
    runtime
        .take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect()
}

fn logs(scene: &ComponentScene, ticks: usize) -> Vec<String> {
    let (mut engine, mut runtime) = start(scene);
    let mut all = take(&mut runtime);
    for _ in 0..ticks {
        engine
            .step(&mut runtime)
            .unwrap_or_else(|error| panic!("{error:?}"));
        all.extend(take(&mut runtime));
    }
    all
}

#[test]
fn a_call_reaches_an_object_variable_and_uses_the_result() {
    let scene = scene_with(&update(
        r#""target": "door", "function": "take_damage", "args": [10], "result": "count""#,
        r#"{ "var": "count" }"#,
    ));
    assert_eq!(
        logs(&scene, 2),
        ["door front 90", "90", "door front 80", "80"]
    );
}

#[test]
fn a_call_reaches_a_script_on_its_own_object() {
    let mut scene = empty_component_scene("own");
    scene.objects.push(simple_object("crate", None));
    lua(&mut scene, "crate", "Crate", DOOR);
    attach_visual(
        &mut scene,
        "crate",
        &update(r#""function": "take_damage", "args": [1]"#, "1"),
    );
    assert_eq!(logs(&scene, 1), ["crate front 99", "1"]);
}

#[test]
fn a_call_reaches_the_other_object_of_a_trigger() {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    let mut zone = box_object("zone", [0.0; 3], [1.0; 3], None);
    if let Component::Collider { role, .. } = &mut zone.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    scene.objects.push(zone);
    scene.objects.push(box_object(
        "visitor",
        [0.0; 3],
        [0.25; 3],
        Some(rb_component("visitor-rb", RigidBodyType::Dynamic)),
    ));
    lua(&mut scene, "visitor", "Visitor", DOOR);
    attach_visual(
        &mut scene,
        "zone",
        r#"{ "events": [{ "on": "trigger_enter", "actions": [
            { "do": "call_script_function", "target": "other", "function": "take_damage", "args": [25] }] }] }"#,
    );
    assert_eq!(logs(&scene, 4), ["visitor front 75"]);
}

#[test]
fn arguments_of_every_type_arrive_as_that_type() {
    let scene = scene_with(&update(
        r#""target": "door", "function": "describe", "args": [1.5, true, "a \"b\"\n]]", [1, 2, 3], { "var": "door" }, { "var": "empty" }, { "calc": "add", "args": [1, 2] }, { "var": "label" }]"#,
        "1",
    ));
    assert_eq!(
        logs(&scene, 1),
        [
            "number 1.5, boolean true, string a \"b\"\n]], 1.0/2.0/3.0, object door, nil nil, number 3.0, string old",
            "1"
        ]
    );
}

#[test]
fn results_of_every_type_reach_a_variable_of_that_type() {
    for (what, variable, shown) in [
        ("number", "count", "5"),
        ("boolean", "on", "true"),
        ("text", "label", "five"),
        ("vector", "aim", "1, 2, 3"),
    ] {
        let scene = scene_with(&update(
            &format!(
                r#""target": "door", "function": "give", "args": ["{what}"], "result": "{variable}""#
            ),
            &format!(r#"{{ "var": "{variable}" }}"#),
        ));
        assert_eq!(logs(&scene, 2), [shown, shown], "{what}");
    }
    // An object result is a target from then on, and no result clears it.
    let scene = scene_with(&format!(
        r#"{{ "variables": [{VARIABLES}], "events": [{{ "on": "update", "actions": [
            {{ "do": "call_script_function", "target": "door", "function": "give", "args": ["object"], "result": "empty" }},
            {{ "do": "call_script_function", "target": "empty", "function": "take_damage", "args": [1] }},
            {{ "do": "call_script_function", "target": "door", "function": "give", "args": ["none"], "result": "empty" }},
            {{ "do": "call_script_function", "target": "empty", "function": "take_damage", "args": [1] }}] }}] }}"#
    ));
    assert_eq!(
        logs(&scene, 1),
        [
            "door front 99",
            "On Update › Call Script Function (events[0].actions[3]): the target is not set or was destroyed"
        ]
    );
}

#[test]
fn a_result_the_variable_cannot_hold_exactly_warns_once_and_leaves_it() {
    for (what, variable, got, wanted, old) in [
        ("text", "count", "text", "a number", "7"),
        ("none", "count", "nothing", "a number", "7"),
        (
            "big",
            "count",
            "a number too large to keep exactly",
            "a number",
            "7",
        ),
        ("number", "on", "a number", "a Boolean", "false"),
        ("none", "on", "nothing", "a Boolean", "false"),
        ("boolean", "label", "a Boolean", "text", "old"),
        ("number", "label", "a number", "text", "old"),
        ("object", "label", "an object", "text", "old"),
        (
            "number",
            "aim",
            "a number",
            "a vector of three numbers",
            "9, 9, 9",
        ),
        (
            "pair",
            "aim",
            "a table",
            "a vector of three numbers",
            "9, 9, 9",
        ),
        (
            "four",
            "aim",
            "a table",
            "a vector of three numbers",
            "9, 9, 9",
        ),
        (
            "keyed",
            "aim",
            "a table",
            "a vector of three numbers",
            "9, 9, 9",
        ),
        (
            "words",
            "aim",
            "a table",
            "a vector of three numbers",
            "9, 9, 9",
        ),
    ] {
        let scene = scene_with(&update(
            &format!(
                r#""target": "door", "function": "give", "args": ["{what}"], "result": "{variable}""#
            ),
            &format!(r#"{{ "var": "{variable}" }}"#),
        ));
        let warning =
            format!("{PLACE}: the result is {got}, not {wanted}; {variable} is unchanged");
        assert_eq!(logs(&scene, 3), [warning.as_str(), old, old, old]);
    }
    let scene = scene_with(&update(
        r#""target": "door", "function": "give", "args": ["number"], "result": "door""#,
        "1",
    ));
    assert_eq!(
        logs(&scene, 1)[0],
        format!("{PLACE}: the result is a number, not an object; door is unchanged")
    );
}

#[test]
fn each_failed_call_warns_once_with_its_place_and_the_event_goes_on() {
    let long = "x".repeat(4097);
    let cases = [
        (
            r#""target": "empty", "function": "open""#.to_owned(),
            "the target is not set or was destroyed",
        ),
        (
            r#""target": "door", "function": "open""#.to_owned(),
            "no script on \"door\" offers a function \"open\"",
        ),
        (
            r#""target": "door", "function": "OPEN\"]]\n""#.to_owned(),
            "no script on \"door\" offers a function \"OPEN\"]]\n\"",
        ),
        (
            r#""target": "door", "function": "fail""#.to_owned(),
            "Assets/Door.lua:32: the hinge broke",
        ),
        (
            r#""target": "door", "function": "infinite", "result": "count""#.to_owned(),
            "Script:call value number must be finite",
        ),
        (
            format!(r#""target": "door", "function": "describe", "args": [1, "{long}"]"#),
            "Script:call value string exceeds 4096 bytes",
        ),
    ];
    for (keys, problem) in cases {
        let scene = scene_with(&update(&keys, r#"{ "var": "count" }"#));
        let mut found = logs(&scene, 3);
        assert_eq!(found.remove(0), format!("{PLACE}: {problem}"));
        assert_eq!(found, ["7", "7", "7"], "{problem}");
    }
    // No script at all: the caller's own object has only this Visual Script,
    // which offers no functions.
    let mut scene = scene_with(&update(r#""target": "door", "function": "open""#, "1"));
    scene.objects[0]
        .components
        .retain(|component| !matches!(component.kind, Component::Script { .. }));
    assert_eq!(
        logs(&scene, 2),
        [
            format!("{PLACE}: \"door\" has no script").as_str(),
            "1",
            "1"
        ]
    );
    let scene = scene_with(&update(r#""function": "open""#, "1"));
    assert_eq!(
        logs(&scene, 1)[0],
        format!("{PLACE}: no script on \"caller\" offers a function \"open\"")
    );
}

#[test]
fn a_disabled_script_and_an_inactive_object_say_so() {
    let mut scene = scene_with(&update(r#""target": "door", "function": "lift""#, "1"));
    disable(&mut scene, "Door");
    assert_eq!(
        logs(&scene, 2),
        [
            format!("{PLACE}: no enabled script on \"door\" offers a function \"lift\"").as_str(),
            "1",
            "1"
        ]
    );
    let mut scene = scene_with(&update(r#""target": "door", "function": "lift""#, "1"));
    scene.objects[0].enabled = false;
    let found = logs(&scene, 2);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        found[0].starts_with(&format!("{PLACE}: Script \"Door\" on \"door\" ")),
        "{found:?}"
    );
    // A script that starts later is called from a Start event before it ran.
    let mut scene = scene_with(
        r#"{ "variables": [{ "name": "door", "type": "object" }], "events": [{ "on": "start", "actions": [
            { "do": "call_script_function", "target": "door", "function": "lift" }, { "do": "log", "message": 1 }] }] }"#,
    );
    for component in &mut scene.objects[0].components {
        if matches!(component.kind, Component::Script { .. }) {
            component.id = "zzz".into();
        }
    }
    assert_eq!(
        logs(&scene, 1),
        [
            "On Start › Call Script Function (events[0].actions[0]): Script \"Door\" on \"door\" has not started yet",
            "1"
        ]
    );
}

#[test]
fn the_first_enabled_script_that_offers_the_function_runs() {
    let script = |name: &str| {
        format!("return {{ functions = {{ hit = function(_, host) host.log(\"{name}\") end }} }}")
    };
    let mut scene = scene_with(&update(r#""target": "door", "function": "hit""#, "1"));
    // `Door` offers no `hit`; `B` comes before `A` on the object.
    lua(&mut scene, "door", "B", &script("b"));
    lua(&mut scene, "door", "A", &script("a"));
    assert_eq!(logs(&scene, 1), ["b", "1"]);
    disable(&mut scene, "B");
    assert_eq!(logs(&scene, 1), ["a", "1"]);
    disable(&mut scene, "A");
    assert_eq!(
        logs(&scene, 1)[0],
        format!("{PLACE}: no enabled script on \"door\" offers a function \"hit\"")
    );
}

#[test]
fn a_waiting_function_warns_and_may_start_a_coroutine_instead() {
    let problem = "Script \"Door\" on \"door\" cannot wait inside a called function (\"wait\"); start a coroutine there";
    let plain = update(r#""target": "door", "function": "wait""#, "1");
    // The same from an event that is itself a coroutine.
    let waiting = plain.replace(
        r#"{ "do": "log", "message": 1 }"#,
        r#"{ "do": "log", "message": 1 }, { "do": "wait", "seconds": 0 }"#,
    );
    assert_ne!(plain, waiting);
    for json in [plain, waiting] {
        assert_eq!(
            logs(&scene_with(&json), 1),
            ["before", format!("{PLACE}: {problem}").as_str(), "1"]
        );
    }
    let scene = scene_with(
        r#"{ "variables": [{ "name": "door", "type": "object" }], "events": [{ "on": "click", "actions": [] }, { "on": "start", "actions": [
            { "do": "wait", "seconds": 0.01 },
            { "do": "call_script_function", "target": "door", "function": "later" }, { "do": "log", "message": 1 }] }] }"#,
    );
    assert_eq!(logs(&scene, 5), ["1", "later"]);
}

#[test]
fn a_call_after_the_target_was_destroyed_in_the_same_tick_still_runs_and_warns_from_the_next() {
    let scene = scene_with(&format!(
        r#"{{ "variables": [{VARIABLES}], "events": [{{ "on": "update", "actions": [
            {{ "do": "call_script_function", "target": "door", "function": "remove" }},
            {{ "do": "call_script_function", "target": "door", "function": "take_damage", "args": [1], "result": "count" }},
            {{ "do": "log", "message": {{ "var": "count" }} }}] }}] }}"#
    ));
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    assert_eq!(take(&mut runtime), ["removed", "door front 99", "99"]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        take(&mut runtime),
        [
            format!("{PLACE}: the target is not set or was destroyed"),
            "On Update › Call Script Function (events[0].actions[1]): the target is not set or was destroyed".into(),
            "99".into()
        ]
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(take(&mut runtime), ["99"]);
}

#[test]
fn a_limit_in_the_called_function_still_fails_the_tick() {
    let scene = scene_with(&update(r#""target": "door", "function": "spin""#, "1"));
    let (mut engine, mut runtime) = start(&scene);
    let error = engine.step(&mut runtime).unwrap_err();
    assert_eq!(error.code, crate::DiagnosticCode::InstructionLimit);
}

#[test]
fn a_call_that_calls_back_through_an_event_stops_at_the_nesting_limit() {
    let mut scene = scene_with(
        r#"{ "variables": [{ "name": "door", "type": "object" }, { "name": "count", "value": 0 }], "events": [
            { "on": "event", "name": "again", "actions": [
                { "do": "add", "var": "count", "value": 1 },
                { "do": "call_script_function", "target": "door", "function": "bounce" }] },
            { "on": "click", "actions": [] },
            { "on": "start", "actions": [{ "do": "wait", "seconds": 0.01 }, { "do": "emit", "event": "again" }, { "do": "log", "message": { "var": "count" } }] }] }"#,
    );
    lua(
        &mut scene,
        "door",
        "Bounce",
        "return { functions = { bounce = function(_, host) host.emit(\"again\") end } }",
    );
    let found = logs(&scene, 5);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("depth exceeded limit (8)"), "{found:?}");
    assert_eq!(found[1], "4");
}

#[test]
fn names_that_are_lua_keywords_or_hold_quotes_are_called_as_they_are() {
    for (name, logged) in [("end", "keyword"), ("say \\\"hi\\\"\\n]]", "quoted")] {
        let scene = scene_with(&update(
            &format!(r#""target": "door", "function": "{name}""#),
            "1",
        ));
        assert_eq!(logs(&scene, 1), [logged, "1"]);
    }
}

#[test]
fn a_recorded_check_repeats_the_calls() {
    let scene = scene_with(&update(
        r#""target": "door", "function": "lift", "result": "count""#,
        r#"{ "var": "count" }"#,
    ));
    let first = logs(&scene, 3);
    assert_eq!(first, ["2", "4", "6"]);
    assert_eq!(logs(&scene, 3), first);
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "b".repeat(64), 16_666_667)
            .unwrap();
    let case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "Visual Script calls".into(),
        identity: identity.clone(),
        frames: vec![Default::default(); 3],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "door".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3([0.0, 6.0, 0.0]),
                tolerance: Some(0.0),
            },
        }],
        scene_load: None,
    };
    let report = play_check::run_component(
        &scene,
        &case,
        identity,
        &Default::default(),
        Arc::new(AtomicBool::new(false)),
    );
    assert_eq!(report.status, play_check::Status::Passed, "{report:?}");
}
