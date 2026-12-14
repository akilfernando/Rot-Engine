//! Calls between Scripts (`Object:script`, `Script:call`) and `on_late_update`.
use std::collections::BTreeMap;
use std::sync::{atomic::AtomicBool, Arc};

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ScriptFile};
use rot_scene::StateValue;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::play_check::{self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection};
use crate::script_profile::Callback;
use crate::{Diagnostic, Engine, Limits, Runtime};

const DOOR: &str = r#"
local open = false
return {
    properties = { label = "front", opened_by = "", list = { "number", 1, 2 } },
    functions = {
        open = function(properties, host, by)
            open = true
            properties.opened_by = by
            local pose = host.self.transform
            pose.translation[2] = 2
            host.self:set_transform(pose)
            return true, host.self.id
        end,
        is_open = function() return open end,
        list = function(properties) return properties.list end,
        move = function(_, host, x)
            local pose = host.self.transform
            pose.translation[1] = x
            host.self:set_transform(pose)
        end,
        recurse = function(_, host) return host.self:script("Door"):call("recurse") end,
    },
}
"#;

/// Opens the door on frame 2 and reports what the door says back.
const LEVER: &str = r#"
local door
return {
    on_start = function(_, _, host)
        door = host.find("door"):script("Door")
    end,
    on_update = function(transform, _, _, host)
        if host.frame() ~= 2 then return end
        local ok, who = door:call("open", "lever")
        local list = door:call("list")
        list[1] = 99
        host.log(string.format("%s %s %s %s %s %d %s", tostring(ok), who,
            tostring(door:call("is_open")), door.properties.opened_by,
            door.properties.label, door:call("list")[1], tostring(door.enabled)))
        transform.translation[1] = door.object.id == "door" and 1 or -1
    end,
}
"#;

fn door_scene(lever: &str, per_slot: bool) -> ComponentScene {
    let mut scene = empty_component_scene("calls");
    scene.objects.push(simple_object("door", None));
    scene.objects.push(simple_object("lever", None));
    attach_file_script(
        &mut scene,
        "door",
        "door-script",
        "door-file",
        "Assets/Door.lua",
        DOOR,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "lever",
        "lever-script",
        "lever-file",
        "Assets/Lever.lua",
        lever,
        BTreeMap::new(),
    );
    if per_slot {
        // Two updating scripts on one object keep the scripts off the batch.
        attach_file_script(
            &mut scene,
            "lever",
            "lever-extra",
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

/// Run `ticks` and return the logs of each and the final poses.
fn run(scene: &ComponentScene, ticks: usize) -> (Vec<String>, Vec<[f32; 3]>, bool) {
    let (mut engine, mut runtime) = start(scene);
    let mut all = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        all.extend(logs(&mut runtime));
    }
    let poses = scene
        .objects
        .iter()
        .map(|object| runtime.object_translation(&object.id).unwrap())
        .collect();
    (all, poses, runtime.runs_script_batch())
}

fn play_check(scene: &ComponentScene, object: &str, expected: [f64; 3]) -> play_check::Status {
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "b".repeat(64), 16_666_667)
            .unwrap();
    let case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "Script calls".into(),
        identity: identity.clone(),
        frames: vec![Default::default(); 3],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: object.into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3(expected),
                tolerance: Some(1e-6),
            },
        }],
        scene_load: None,
    };
    let report = play_check::run_component(
        scene,
        &case,
        identity,
        &Default::default(),
        Arc::new(AtomicBool::new(false)),
    );
    assert_eq!(report.status, play_check::Status::Passed, "{report:?}");
    report.status
}

#[test]
fn a_lever_opens_a_door_and_reads_its_state_on_both_paths() {
    let mut results = Vec::new();
    for per_slot in [false, true] {
        let scene = door_scene(LEVER, per_slot);
        let first = run(&scene, 3);
        assert_eq!(first.2, !per_slot, "batch path");
        assert_eq!(first.0, ["true door true lever front 1 true"]);
        assert_eq!(first.1[0], [0.0, 2.0, 0.0], "the door moved itself");
        assert_eq!(first.1[1], [1.0, 0.0, 0.0]);
        assert_eq!(run(&scene, 3), first, "a repeated run");
        play_check(&scene, "door", [0.0, 2.0, 0.0]);
        results.push((first.0, first.1));
    }
    assert_eq!(results[0], results[1], "batch and per-slot paths");
}

#[test]
fn a_script_with_only_functions_loads_and_a_bad_functions_table_is_refused() {
    let scene = door_scene(
        "return { functions = { ping = function() return 1 end } }",
        false,
    );
    start(&scene);
    for (code, message) in [
        ("return { functions = 5 }", "functions must be a table"),
        (
            "return { functions = { function() end } }",
            "functions must map names",
        ),
        (
            "return { functions = { open = 1 } }",
            "functions must map names",
        ),
    ] {
        let scene = door_scene(code, false);
        let error = Engine::new(Limits::default())
            .unwrap()
            .reset_component(&scene, 0)
            .unwrap_err();
        assert!(error.message.contains(message), "{code}: {error}");
        assert_eq!(error.binding_id.as_deref(), Some("lever-script"));
    }
}

/// The first step's error for a lever that runs `call` on frame 1.
fn call_error(call: &str, change: impl FnOnce(&mut ComponentScene)) -> Diagnostic {
    let lever = format!(
        r#"local door
        return {{
            on_start = function(_, _, host) door = host.find("door"):script("Door") end,
            on_update = function(_, _, _, host) {call} end,
        }}"#
    );
    let mut scene = door_scene(&lever, false);
    change(&mut scene);
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap_err()
}

fn script_component<'a>(scene: &'a mut ComponentScene, id: &str) -> &'a mut ComponentInstance {
    scene
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
        .find(|component| component.id == id)
        .unwrap()
}

#[test]
fn each_call_error_names_the_script_and_its_object() {
    let open = r#"door:call("open")"#;
    let cases: Vec<(&str, Diagnostic)> = vec![
        (
            r#"Script "Door" on "door" is on an inactive object"#,
            call_error(open, |scene| scene.objects[0].enabled = false),
        ),
        (
            r#"Script "Door" on "door" is disabled"#,
            call_error(open, |scene| {
                let component = script_component(scene, "door-script");
                component.enabled = false;
                if let Component::Script { binding, .. } = &mut component.kind {
                    binding.enabled = false;
                }
            }),
        ),
        (
            r#"Script "Door" on "door" offers no function "missing""#,
            call_error(r#"door:call("missing")"#, |_| {}),
        ),
        (
            r#"Script "Door" on "door" is a legacy or state script with no functions"#,
            call_error(open, |scene| {
                let file = scene.script_files.get_mut("door-file").unwrap();
                file.text = "return { update = function(o) return o end }".into();
            }),
        ),
        (
            "nested Script:call and event depth exceeded limit (8)",
            call_error(r#"door:call("recurse")"#, |_| {}),
        ),
        (
            "Script:call value only supports nil, booleans, numbers, strings",
            call_error(r#"door:call("open", function() end)"#, |_| {}),
        ),
    ];
    for (message, error) in cases {
        assert!(error.message.contains(message), "{message}: {error}");
        assert_eq!(error.binding_id.as_deref(), Some("lever-script"), "{error}");
    }

    // A script later in component ID order has not started when an earlier
    // one's on_start runs.
    let mut scene = door_scene(
        r#"return { on_start = function(_, _, host) host.find("door"):script("Door"):call("open") end }"#,
        false,
    );
    script_component(&mut scene, "door-script").id = "z-door".into();
    let error = Engine::new(Limits::default())
        .unwrap()
        .reset_component(&scene, 0)
        .unwrap_err();
    assert!(
        error
            .message
            .contains(r#"Script "Door" on "door" has not started yet"#),
        "{error}"
    );
}

#[test]
fn object_script_finds_by_file_name_and_id_and_returns_nil_otherwise() {
    let lever = r#"return { on_update = function(_, _, _, host)
        local door = host.find("door")
        host.log(table.concat({
            tostring(door:script("Door") ~= nil),
            tostring(door:script("door") ~= nil),
            tostring(door:script("Door", "door-script") ~= nil),
            tostring(door:script("Door", "lever-script") ~= nil),
            tostring(door:script("Lever") ~= nil),
            tostring(host.self:script("Lever") ~= nil),
        }, " "))
    end }"#;
    let (logs, _, _) = run(&door_scene(lever, false), 1);
    assert_eq!(logs, ["true false true false false true"]);
}

#[test]
fn a_destroyed_object_and_a_finished_session_leave_stale_handles() {
    let lever = r#"local door
    return {
        on_start = function(_, properties, host) door = host.find("door"):script("Door") end,
        on_update = function(_, properties, _, host)
            if properties.stale then properties.stale:call("open") end
            if host.frame() == 1 then host.destroy(host.find("door")) end
            if host.frame() == 2 then door:call("open") end
        end,
    }"#;
    let scene = door_scene(lever, false);
    let (mut engine, mut first) = start(&scene);
    engine.step(&mut first).unwrap();
    let error = engine.step(&mut first).unwrap_err();
    assert!(
        error
            .message
            .contains(r#"Script "Door" on "door" was destroyed"#),
        "{error}"
    );

    // A handle from a previous Play session is refused in the next one.
    let carrier = door_scene(
        r#"return { properties = { stale = false }, on_start = function(_, properties, host)
            properties.stale = host.find("door"):script("Door")
        end }"#,
        false,
    );
    let old = engine.reset_component(&carrier, 0).unwrap();
    let handle: mlua::Value = old
        .script_properties("lever-script")
        .unwrap()
        .raw_get("stale")
        .unwrap();
    assert!(matches!(handle, mlua::Value::UserData(_)));
    let caller = door_scene(
        r#"return { properties = { stale = false }, on_update = function(_, properties)
            properties.stale:call("open")
        end }"#,
        false,
    );
    let mut next = engine.reset_component(&caller, 0).unwrap();
    next.script_properties("lever-script")
        .unwrap()
        .raw_set("stale", handle)
        .unwrap();
    let error = engine.step(&mut next).unwrap_err();
    assert!(
        error
            .message
            .contains(r#"Script "Door" on "door" is from a scene that is no longer loaded"#),
        "{error}"
    );
}

#[test]
fn a_handle_keeps_working_after_the_callee_reloads() {
    let lever = r#"local door
    return {
        on_start = function(_, _, host) door = host.find("door"):script("Door") end,
        on_update = function(_, _, _, host) host.log(tostring(door:call("is_open"))) end,
    }"#;
    let scene = door_scene(lever, false);
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&mut runtime), ["false"]);
    let replacement = ScriptFile {
        asset_id: "asset-door-file".into(),
        path: "Assets/Door.lua".into(),
        text: r#"return { functions = { is_open = function() return "v2" end } }"#.into(),
    };
    assert!(engine
        .reload_component_file(&mut runtime, "door-file", replacement)
        .unwrap());
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&mut runtime), ["v2"]);
}

/// The door ends where the last write in call order put it: the lever's
/// call and the pusher's direct write run in component ID order.
#[test]
fn a_callee_moves_itself_and_writes_apply_in_call_order() {
    let lever = r#"return { on_update = function(_, _, _, host)
        host.find("door"):script("Door"):call("move", 1)
    end }"#;
    let pusher = r#"return { on_update = function(_, _, _, host)
        local door = host.find("door")
        local pose = door.transform
        pose.translation[1] = 2
        door:set_transform(pose)
    end }"#;
    for per_slot in [false, true] {
        for (pusher_id, expected) in [("z-pusher", 2.0), ("a-pusher", 1.0)] {
            let mut scene = door_scene(lever, per_slot);
            scene.objects.push(simple_object("pusher", None));
            attach_file_script(
                &mut scene,
                "pusher",
                pusher_id,
                "pusher-file",
                "Assets/Pusher.lua",
                pusher,
                BTreeMap::new(),
            );
            let (_, poses, batch) = run(&scene, 1);
            assert_eq!(batch, !per_slot);
            assert_eq!(
                poses[0],
                [expected, 0.0, 0.0],
                "{pusher_id} per slot {per_slot}"
            );
            assert_eq!(poses[1], [0.0, 0.0, 0.0], "the caller did not move");
        }
    }
}

#[test]
fn a_call_counts_as_the_callee_in_the_profiler() {
    let scene = door_scene(LEVER, false);
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    engine.begin_script_profile();
    engine.step(&mut runtime).unwrap();
    let report = engine.finish_script_profile();
    // One row per offered function, each charged to the door.
    let rows: Vec<_> = report
        .rows
        .iter()
        .filter(|row| row.callback == Callback::Call)
        .collect();
    assert_eq!(rows.len(), 3);
    assert!(rows
        .iter()
        .all(|row| row.owners[0].owner.object_id.as_deref() == Some("door")));
    assert_eq!(rows.iter().map(|row| row.totals.calls).sum::<u64>(), 4);
}

/// The door fails inside a call on frame 2 after moving itself. The tick
/// rolls back, and replacing only the lever still refuses to go on.
#[test]
fn a_failed_callee_rolls_back_and_the_refusal_names_it() {
    let door = r#"local moves = 0
    return { functions = { push = function(_, host)
        moves = moves + 1
        local pose = host.self.transform
        pose.translation[1] = moves
        host.self:set_transform(pose)
        if host.frame() == 2 then error("door jammed") end
    end } }"#;
    let lever = r#"return { on_update = function(_, _, _, host)
        host.find("door"):script("Door"):call("push")
    end }"#;
    for per_slot in [false, true] {
        let mut scene = door_scene(lever, per_slot);
        scene.script_files.get_mut("door-file").unwrap().text = door.into();
        let (mut engine, mut runtime) = start(&scene);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("door"), Some([1.0, 0.0, 0.0]));
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains("door jammed"), "{error}");
        assert_eq!(error.binding_id.as_deref(), Some("lever-script"));
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("door"), Some([1.0, 0.0, 0.0]));

        let quiet = ScriptFile {
            asset_id: "asset-lever-file".into(),
            path: "Assets/Lever.lua".into(),
            text: "return { on_update = function() end }".into(),
        };
        assert!(engine
            .reload_component_file(&mut runtime, "lever-file", quiet)
            .unwrap());
        let refusal = engine.step(&mut runtime).unwrap_err();
        assert!(
            refusal.message.contains("A previous tick was discarded"),
            "{refusal}"
        );
        assert_eq!(refusal.binding_id.as_deref(), Some("door-script"));

        let fixed = ScriptFile {
            asset_id: "asset-door-file".into(),
            path: "Assets/Door.lua".into(),
            text: door.replace("error(\"door jammed\")", "return"),
        };
        assert!(engine
            .reload_component_file(&mut runtime, "door-file", fixed)
            .unwrap());
        if per_slot {
            // The slot path also marks the other script that ran before the failure.
            let extra = ScriptFile {
                asset_id: "asset-extra-file".into(),
                path: "Assets/Extra.lua".into(),
                text: "return { on_update = function() end }".into(),
            };
            assert!(engine
                .reload_component_file(&mut runtime, "extra-file", extra)
                .unwrap());
        }
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 2);
    }
}

/// An event listener that ran in a failed tick is marked as having run,
/// as a callee is: its Lua locals moved on while the world rolled back.
#[test]
fn a_listener_in_a_failed_tick_is_refused_until_replaced() {
    let mut scene = empty_component_scene("listen");
    scene.objects.push(simple_object("sender", None));
    scene.objects.push(simple_object("listener", None));
    attach_file_script(
        &mut scene,
        "sender",
        "a-sender",
        "sender-file",
        "Assets/Sender.lua",
        r#"return { on_update = function(_, _, _, host)
            host.emit("ping", nil)
            if host.frame() == 2 then error("sender failed") end
        end }"#,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "listener",
        "b-listener",
        "listener-file",
        "Assets/Listener.lua",
        r#"local heard = 0
        return { on_start = function(_, _, host)
            host.on("ping", function() heard = heard + 1 end)
        end }"#,
        BTreeMap::new(),
    );
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap_err();
    let quiet = ScriptFile {
        asset_id: "asset-sender-file".into(),
        path: "Assets/Sender.lua".into(),
        text: "return { on_update = function() end }".into(),
    };
    assert!(engine
        .reload_component_file(&mut runtime, "sender-file", quiet)
        .unwrap());
    let refusal = engine.step(&mut runtime).unwrap_err();
    assert!(
        refusal.message.contains("A previous tick was discarded"),
        "{refusal}"
    );
    assert_eq!(refusal.binding_id.as_deref(), Some("b-listener"));
}

fn follow_scene(follower: &str, per_slot: bool) -> ComponentScene {
    let mut scene = empty_component_scene("late");
    scene.objects.push(simple_object("target", None));
    scene.objects.push(simple_object("camera", None));
    // The follower sorts first by component ID, so a plain update would lag.
    attach_file_script(
        &mut scene,
        "camera",
        "a-follow",
        "follow-file",
        "Assets/Follow.lua",
        follower,
        BTreeMap::new(),
    );
    attach_file_script(
        &mut scene,
        "target",
        "b-mover",
        "mover-file",
        "Assets/Mover.lua",
        r#"return { on_update = function(transform, _, _, host)
            transform.translation[1] = transform.translation[1] + 1
            if host.frame() == 3 then host.set_time_scale(0) end
        end }"#,
        BTreeMap::new(),
    );
    if per_slot {
        attach_file_script(
            &mut scene,
            "target",
            "c-extra",
            "extra-file",
            "Assets/Extra.lua",
            "return { on_update = function() end }",
            BTreeMap::new(),
        );
    }
    scene
}

const FOLLOW: &str = r#"return { on_late_update = function(transform, _, dt, host)
    local target = host.find("target")
    transform.translation[1] = target.transform.translation[1]
    transform.translation[2] = target.world_transform.translation[1]
    host.log(string.format("late %d %.0f", host.frame(), transform.translation[1]))
end }"#;

#[test]
fn on_late_update_sees_this_ticks_poses_and_stops_at_time_scale_zero() {
    for per_slot in [false, true] {
        let scene = follow_scene(FOLLOW, per_slot);
        let (logs, poses, batch) = run(&scene, 5);
        assert_eq!(batch, !per_slot);
        assert_eq!(logs, ["late 1 1", "late 2 2", "late 3 3"]);
        assert_eq!(poses[0], [3.0, 0.0, 0.0]);
        assert_eq!(poses[1], [3.0, 3.0, 0.0], "per slot {per_slot}");
    }
    // A plain update in the same place reads the pose from the tick's start.
    let lagging = follow_scene(&FOLLOW.replace("on_late_update", "on_update"), false);
    let (logs, _, _) = run(&lagging, 2);
    assert_eq!(logs, ["late 1 0", "late 2 1"]);
}

#[test]
fn on_late_update_sees_explicit_writes_and_its_own_writes_apply() {
    let mut scene = follow_scene(FOLLOW, false);
    scene.script_files.get_mut("mover-file").unwrap().text =
        r#"return { on_update = function(_, _, _, host)
        local target = host.find("target")
        local pose = target.transform
        pose.translation[1] = pose.translation[1] + 5
        target:set_transform(pose)
    end }"#
            .into();
    let (logs, poses, _) = run(&scene, 1);
    assert_eq!(logs, ["late 1 5"]);
    assert_eq!(poses, [[5.0, 0.0, 0.0], [5.0, 5.0, 0.0]]);
}

#[test]
fn a_batched_update_sees_its_object_moved_by_on_late_update_next_tick() {
    // The same script and a second script on the object both move it late.
    let both = r#"return {
        on_update = function(transform, _, _, host)
            host.log("update " .. transform.translation[1])
            transform.translation[1] = transform.translation[1] + 1
        end,
        on_late_update = function(transform)
            transform.translation[1] = transform.translation[1] + 10
        end,
    }"#;
    let update = r#"return { on_update = function(transform, _, _, host)
        host.log("update " .. transform.translation[1])
        transform.translation[1] = transform.translation[1] + 1
    end }"#;
    let late = r#"return { on_late_update = function(transform)
        transform.translation[1] = transform.translation[1] + 10
    end }"#;
    let one = |scripts: &[(&str, &str)]| {
        let mut scene = empty_component_scene("late-batch");
        scene.objects.push(simple_object("mover", None));
        for (id, text) in scripts {
            let file = format!("{id}-file");
            let path = format!("Assets/{id}.lua");
            attach_file_script(&mut scene, "mover", id, &file, &path, text, BTreeMap::new());
        }
        run(&scene, 3)
    };
    for (logs, poses, batch) in [one(&[("a", both)]), one(&[("a", update), ("b", late)])] {
        assert!(batch, "the update runs in the batch");
        assert_eq!(logs, ["update 0.0", "update 11.0", "update 22.0"]);
        assert_eq!(poses, [[33.0, 0.0, 0.0]]);
    }
}

#[test]
fn a_failed_on_late_update_rolls_back_the_tick() {
    let follower = r#"return { on_late_update = function(transform, _, _, host)
        transform.translation[1] = 9
        if host.frame() == 2 then error("follow failed") end
    end }"#;
    for per_slot in [false, true] {
        let scene = follow_scene(follower, per_slot);
        let (mut engine, mut runtime) = start(&scene);
        engine.step(&mut runtime).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains("follow failed"), "{error}");
        assert_eq!(error.binding_id.as_deref(), Some("a-follow"));
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("target"), Some([1.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("camera"), Some([9.0, 0.0, 0.0]));
        let refusal = engine.step(&mut runtime).unwrap_err();
        assert!(refusal.message.contains("A previous tick was discarded"));
    }
}

#[test]
fn properties_are_a_read_only_view() {
    let lever = r#"return { on_update = function(_, _, _, host)
        local door = host.find("door"):script("Door")
        if host.frame() == 1 then
            local keys = {}
            for key in pairs(door.properties) do keys[#keys + 1] = key end
            table.sort(keys)
            host.log(table.concat(keys, ",") .. " " .. #door.properties.list)
        else
            door.properties.label = "back"
        end
    end }"#;
    let scene = door_scene(lever, false);
    let (mut engine, mut runtime) = start(&scene);
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&mut runtime), ["label,list,opened_by 2"]);
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("Script.properties is read-only"),
        "{error}"
    );
}

/// `objects` plain objects, a moving target and a camera that follows it in
/// `callback`; with `movers`, each plain object also moves itself.
fn late_bench_scene(objects: usize, movers: bool, callback: &str) -> ComponentScene {
    const MOVE: &str = r#"return { on_update = function(transform, _, dt)
        transform.translation[1] = transform.translation[1] + dt
    end }"#;
    let mut scene = empty_component_scene("late-bench");
    for i in 0..objects {
        scene.objects.push(simple_object(&format!("o{i:05}"), None));
    }
    scene.objects.push(simple_object("target", None));
    scene.objects.push(simple_object("camera", None));
    let mut owners: Vec<String> = vec!["target".into()];
    if movers {
        owners.extend((0..objects).map(|i| format!("o{i:05}")));
    }
    for owner in &owners {
        let id = format!("{owner}-move");
        attach_file_script(
            &mut scene,
            owner,
            &id,
            "move",
            "Scripts/move.lua",
            MOVE,
            BTreeMap::new(),
        );
    }
    let follow = format!(
        r#"return {{ {callback} = function(transform, _, _, host)
            local at = host.find("target").world_transform.translation
            transform.translation[1] = at[1]
        end }}"#
    );
    attach_file_script(
        &mut scene,
        "camera",
        "camera-follow",
        "follow",
        "Scripts/follow.lua",
        &follow,
        BTreeMap::new(),
    );
    scene
}

fn late_bench_p50(scene: &ComponentScene) -> f64 {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut samples = Vec::with_capacity(100);
    for frame in 0..110 {
        let start = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        if frame >= 10 {
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    let target = runtime.object_translation("target").unwrap();
    let camera = runtime.object_translation("camera").unwrap();
    assert!(target[0] > 0.0 && camera[0] > 0.0);
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

#[test]
#[ignore = "release timing of the on_late_update pose refresh; run with --release --ignored --nocapture"]
fn bench_late_update_snapshot_refresh() {
    // The same follower in on_update reads tick-start poses and needs no
    // refresh; in on_late_update it pays for one copy of the staged local
    // poses and one world resolve per tick.
    for (objects, movers) in [
        (1_000, false),
        (10_000, false),
        (1_000, true),
        (10_000, true),
    ] {
        let early = late_bench_p50(&late_bench_scene(objects, movers, "on_update"));
        let late = late_bench_p50(&late_bench_scene(objects, movers, "on_late_update"));
        println!(
            "{objects} objects, movers {movers}: on_update {early:.3} ms, \
             on_late_update {late:.3} ms, difference {:.3} ms",
            late - early
        );
    }
}
