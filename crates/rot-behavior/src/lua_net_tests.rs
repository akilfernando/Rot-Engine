//! `host.net` through the real tick: events in, staged commands out.
use std::collections::BTreeMap;

use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent, NetQuality, NetStatus};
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
fn announce_and_search_stage_commands_and_results_reach_listeners() {
    use std::time::Duration;
    let (mut engine, mut runtime) = start(
        r#"return {
          on_start = function(_, _, h)
            h.net.host(7777, "0.0.0.0")
            h.net.announce("Ada's room")
            h.net.announce(nil)
            h.net.search()
            h.net.search(0.5)
            h.net.search(10)
            h.on("net_found", function(e)
              h.log("found " .. e.name .. " at " .. e.address .. ":" .. e.port
                .. " " .. e.peers .. "/" .. e.max_peers)
            end)
            h.on("net_search_done", function() h.log("done") end)
          end,
        }"#,
    );
    let search = |millis| NetCommand::Search {
        duration: Duration::from_millis(millis),
    };
    assert_eq!(
        runtime.take_net_outbox(),
        [
            NetCommand::Host {
                address: "0.0.0.0".into(),
                port: 7777
            },
            NetCommand::Announce(Some("Ada's room".into())),
            NetCommand::Announce(None),
            search(2000),
            search(500),
            search(10_000),
        ]
    );
    let found = |address: &str, port, name: &str| NetEvent::Found {
        address: address.into(),
        port,
        name: name.into(),
        peers: 2,
        max_peers: 32,
    };
    runtime.set_net_inbox(vec![
        found("192.168.1.4", 7777, "Ada's room"),
        found("192.168.1.5", 7000, "Lab"),
        // Warnings go to the Console, never to listeners.
        NetEvent::Warning("Ignored network search answers".into()),
        NetEvent::SearchDone,
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        [
            "found Ada's room at 192.168.1.4:7777 2/32",
            "found Lab at 192.168.1.5:7000 2/32",
            "done",
            "Ignored network search answers",
        ]
    );
    // A connected game cannot announce.
    let (mut client, mut joined) = start(
        r#"return { on_update = function(_, _, _, h)
          if h.net.status() == "connected" then h.net.search(1) h.net.announce("Mine") end
        end }"#,
    );
    joined.set_net_inbox(vec![NetEvent::Status {
        status: NetStatus::Connected,
        id: Some(2),
        error: None,
    }]);
    let error = format!("{:?}", client.step(&mut joined).unwrap_err());
    assert!(error.contains("only the host"), "{error}");
}

#[test]
fn ping_and_stats_read_the_drivers_last_measure() {
    let (mut engine, mut runtime) = start(
        r#"return {
          on_start = function(_, _, h)
            h.on("net_status", function(e) h.log("heard " .. e.status) end)
          end,
          on_update = function(_, _, _, h)
            local s = h.net.stats()
            local ms = function(value)
              return value and string.format("%.1f", value) or "nil"
            end
            h.log(string.format("%s %d %s %.0f %.0f | %s %s %s %s", s.role, s.peers,
              ms(s.ping_ms), s.sent_per_second, s.received_per_second, ms(h.net.ping()),
              ms(h.net.ping(1)), ms(h.net.ping(2)), ms(h.net.ping(3.0))))
            if s.path then h.log(s.path .. " " .. ms(s.loss)) end
          end,
        }"#,
    );
    let quality = |pings: Vec<(u32, f64)>| {
        NetEvent::Quality(NetQuality {
            pings,
            sent_per_second: 120.0,
            received_per_second: 340.0,
            fast_peers: 1,
            loss: Some(0.025),
        })
    };
    let connected = |status, id| NetEvent::Status {
        status,
        id,
        error: None,
    };
    // A measure outside a session is not kept.
    runtime.set_net_inbox(vec![quality(vec![(1, 9.0)])]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&runtime), ["offline 0 nil 0 0 | nil nil nil nil"]);

    // A client measures only its host; other peers have no ping.
    runtime.set_net_inbox(vec![
        connected(NetStatus::Connected, Some(2)),
        NetEvent::PeerJoined(1),
        NetEvent::PeerJoined(3),
        quality(vec![(1, 24.5)]),
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        [
            "heard connected",
            "client 2 24.5 120 340 | 24.5 24.5 nil nil",
            "udp 2.5"
        ]
    );

    // A host measures each client; with no argument, their mean.
    runtime.set_net_inbox(vec![
        connected(NetStatus::Offline, None),
        connected(NetStatus::Hosting, Some(1)),
        NetEvent::PeerJoined(2),
        NetEvent::PeerJoined(3),
        quality(vec![(2, 10.0), (3, 30.0)]),
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        [
            "heard offline",
            "heard hosting",
            "host 2 20.0 120 340 | 20.0 nil 10.0 30.0",
            "mixed 2.5"
        ]
    );
    // A peer that leaves takes its ping with it.
    runtime.set_net_inbox(vec![NetEvent::PeerLeft(3)]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        ["host 1 10.0 120 340 | 10.0 nil 10.0 nil", "udp 2.5"]
    );
    // Every status starts afresh, and quality events never reach scripts.
    runtime.set_net_inbox(vec![connected(NetStatus::Offline, None)]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        ["heard offline", "offline 0 nil 0 0 | nil nil nil nil"]
    );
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
        (r#"h.net.announce("")"#, "1 to 48 bytes"),
        (r#"h.net.announce(string.rep("n", 49))"#, "1 to 48 bytes"),
        (r#"h.net.announce("a\nb")"#, "1 to 48 bytes"),
        (r#"h.net.announce("\255")"#, "1 to 48 bytes"),
        (r#"h.net.announce(5)"#, "nil or a name"),
        (r#"h.net.search(0.4)"#, "0.5 to 10 seconds"),
        (r#"h.net.search(10.5)"#, "0.5 to 10 seconds"),
        (r#"h.net.search(0/0)"#, "0.5 to 10 seconds"),
        (r#"h.net.search("2")"#, "0.5 to 10 seconds"),
        (r#"h.net.ping(0)"#, "nil or a peer id"),
        (r#"h.net.ping(1.5)"#, "nil or a peer id"),
        (r#"h.net.ping("1")"#, "nil or a peer id"),
        (r#"h.net.ping(h.self)"#, "nil or a peer id"),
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

// P5B-242: an ordinary game is player 1 of 1; an editor Play with several
// players numbers each game, and no script can change either value.
#[test]
fn play_player_values_are_fixed_numbers_scripts_cannot_set() {
    let code = r#"return {
      on_start = function(_, _, h)
        h.log("player " .. h.net.play_player .. " of " .. h.net.play_players)
        h.log(type(h.net.play_player) .. " " .. type(h.net.play_players))
      end,
    }"#;
    let (_, runtime) = start(code);
    assert_eq!(logs(&runtime), ["player 1 of 1", "number number"]);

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
    engine.set_play_players(3, 4);
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(logs(&runtime), ["player 3 of 4", "number number"]);
    // A second Reset of the same engine keeps the values.
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(logs(&runtime), ["player 3 of 4", "number number"]);

    for write in ["h.net.play_player = 2", "h.net.play_players = 4"] {
        let (mut engine, mut runtime) = start(&format!(
            "return {{ on_update = function(_, _, _, h) {write} end }}"
        ));
        let error = engine.step(&mut runtime).unwrap_err();
        let message = format!("{error:?}");
        assert!(message.contains("read-only"), "{write}: {message}");
    }
}

// P5B-251: `host.net.server` is true only in `rot-player --server`, and no
// script can change it.
#[test]
fn net_server_is_a_fixed_boolean_scripts_cannot_set() {
    let code = r#"return {
      on_start = function(_, _, h) h.log(type(h.net.server) .. " " .. tostring(h.net.server)) end,
      on_update = function(_, _, _, h) h.net.server = false end,
    }"#;
    let (_, runtime) = start(code);
    assert_eq!(logs(&runtime), ["boolean false"]);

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
    engine.set_net_server(true);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(logs(&runtime), ["boolean true"]);
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(format!("{error:?}").contains("read-only"), "{error:?}");
}
