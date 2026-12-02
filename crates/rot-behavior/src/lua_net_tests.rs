//! `host.net` through the real tick: events in, staged commands out.
use std::collections::BTreeMap;

use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent, NetStatus};
use crate::{Engine, Limits, Runtime};

fn start(code: &str) -> (Engine, Runtime) {
    let mut scene = empty_component_scene("net");
    scene.objects.push(simple_object("peer", None));
    attach_file_script(
        &mut scene,
        "peer",
        "peer-script",
        "net",
        "Assets/net.lua",
        code,
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    (engine, runtime)
}

fn logs(runtime: &Runtime) -> Vec<&str> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.as_str())
        .collect()
}

#[test]
fn events_reach_listeners_and_the_session_reads_from_the_tick() {
    let (mut engine, mut runtime) = start(
        r#"return {
          on_start = function(_, _, h)
            assert(h.net.status() == "offline" and h.net.id() == nil)
            assert(#h.net.peers() == 0)
            h.on("net_status", function(e, h)
              h.log("status " .. e.status .. " " .. h.net.status() .. " " .. tostring(h.net.id()))
            end)
            h.on("net_peer_joined", function(e, h)
              h.log("joined " .. e.peer .. " of " .. #h.net.peers())
            end)
            h.on("net_peer_left", function(e) h.log("left " .. e.peer) end)
            h.on("net:pos", function(e)
              h.log("pos " .. e.from .. " " .. e.data.x .. " " .. e.data.tag .. " " .. #e.data.list)
            end)
          end,
          on_update = function(_, _, _, h)
            h.log(h.net.status() .. " " .. table.concat(h.net.peers(), ","))
          end,
        }"#,
    );
    let deep = json!({"a": {"b": {"c": {"d": 1}}}});
    runtime.set_net_inbox(vec![
        NetEvent::Status {
            status: NetStatus::Connected,
            id: Some(2),
            error: None,
        },
        NetEvent::PeerJoined(1),
        NetEvent::PeerJoined(3),
        NetEvent::PeerLeft(3),
        NetEvent::Message {
            from: 1,
            name: "pos".into(),
            payload: json!({"x": 3, "tag": "a", "list": [1, 2.5, "z"]}),
        },
        // A message past the limits is dropped instead of failing the tick.
        NetEvent::Message {
            from: 1,
            name: "pos".into(),
            payload: deep,
        },
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        [
            "status connected connected 2",
            "joined 1 of 1",
            "joined 3 of 1",
            "left 3",
            "pos 1 3 a 3",
            "connected 1",
        ]
    );
    // Delivered events are gone; the session they described stays.
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&runtime), ["connected 1"]);
    runtime.set_net_inbox(vec![NetEvent::Status {
        status: NetStatus::Offline,
        id: None,
        error: Some("host closed".into()),
    }]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&runtime), ["status offline offline nil", "offline "]);
}

#[test]
fn commands_publish_only_after_their_tick_commits() {
    let (mut engine, mut runtime) = start(
        r#"return {
          on_start = function(_, _, h)
            h.net.host(7777)
            h.net.join("192.168.1.4", 7000)
          end,
          on_update = function(_, _, _, h)
            h.net.send("pos", {x = h.frame(), at = {1, 2}}, h.frame() == 2 and 4 or nil)
            if h.frame() == 3 then
              h.net.leave()
              error("discard this tick")
            end
          end,
        }"#,
    );
    assert_eq!(
        runtime.take_net_outbox(),
        [
            NetCommand::Host {
                address: "127.0.0.1".into(),
                port: 7777
            },
            NetCommand::Join {
                address: "192.168.1.4".into(),
                port: 7000
            },
        ]
    );
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    // Two committed ticks wait until the host takes them.
    assert_eq!(
        runtime.take_net_outbox(),
        [
            NetCommand::Send {
                to: None,
                name: "pos".into(),
                payload: json!({"x": 1, "at": [1, 2]}),
            },
            NetCommand::Send {
                to: Some(4),
                name: "pos".into(),
                payload: json!({"x": 2, "at": [1, 2]}),
            },
        ]
    );
    assert!(engine.step(&mut runtime).is_err());
    assert!(runtime.take_net_outbox().is_empty());
}

#[test]
fn without_a_driver_the_game_stays_offline_and_the_outbox_is_bounded() {
    let (mut engine, mut runtime) = start(
        r#"return {
          on_start = function(_, _, h) h.net.host(7777) end,
          on_update = function(_, _, _, h)
            assert(h.net.status() == "offline")
            for i = 1, 256 do h.net.send("tick", i) end
          end,
        }"#,
    );
    for _ in 0..8 {
        engine.step(&mut runtime).unwrap();
    }
    let outbox = runtime.take_net_outbox();
    assert_eq!(outbox.len(), 1024);
    // The oldest commands go first.
    assert!(matches!(&outbox[0], NetCommand::Send { payload, .. } if payload == &json!(1)));
}

#[test]
fn calls_past_the_limits_fail_the_tick() {
    let cases = [
        (r#"h.net.send(string.rep("n", 65), 1)"#, "1 to 64 bytes"),
        (r#"h.net.send("", 1)"#, "1 to 64 bytes"),
        (r#"h.net.send("x", h.self)"#, "Object handles"),
        (
            r#"h.net.send("x", {a = {b = {c = {d = 1}}}})"#,
            "3 tables deep",
        ),
        (
            r#"local t = {} for i = 1, 63 do t[i] = i end h.net.send("x", t)"#,
            "62 table entries",
        ),
        (r#"h.net.send("x", {1, nil, 3})"#, "no gaps"),
        (
            r#"h.net.send("x", {1, a = 2})"#,
            "string keys or a sequence",
        ),
        (r#"h.net.send("x", string.rep("s", 4097))"#, "4096 bytes"),
        (
            r#"local t = {} for i = 1, 16 do t[i] = string.rep("s", 4000) end h.net.send("x", t)"#,
            "60 KiB",
        ),
        (r#"h.net.send("x", 1, 0)"#, "peer id"),
        (r#"h.net.send("x", 0/0)"#, "finite"),
        (
            r#"for i = 1, 257 do h.net.send("x", i) end"#,
            "256 calls per tick",
        ),
        (r#"h.net.host(0)"#, "1 to 65535"),
        (r#"h.net.host(70000)"#, "1 to 65535"),
        (r#"h.net.join("", 7777)"#, "addresses"),
        (r#"h.net.join("127.0.0.1")"#, "1 to 65535"),
    ];
    for (call, expected) in cases {
        let (mut engine, mut runtime) = start(&format!(
            "return {{ on_update = function(_, _, _, h) {call} end }}"
        ));
        let error = engine.step(&mut runtime).unwrap_err();
        let message = format!("{error:?}");
        assert!(message.contains(expected), "{call}: {message}");
        assert!(runtime.take_net_outbox().is_empty(), "{call}");
    }
}
