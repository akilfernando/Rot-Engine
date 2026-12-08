//! `host.net.send_to` and `on_net_message` through the real tick: messages
//! in as the driver delivers them, staged commands out.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance};
use rot_scene::net_sync::NetSync;
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent, NetStatus};
use crate::{Engine, Limits, Runtime};

/// Logs each message its object receives.
const LISTENER: &str = r#"return {
  on_net_message = function(transform, _, message, h)
    h.log(h.self.id .. " got " .. message.name .. " from " .. message.from
      .. " x=" .. tostring(message.data and message.data.x)
      .. " on " .. message.object.id)
    transform.translation[2] = transform.translation[2] + 1
  end,
}"#;

fn synced(id: &str) -> rot_scene::component_scene::ObjectNode {
    let mut object = simple_object(id, None);
    object.components.push(ComponentInstance {
        id: format!("{id}-sync"),
        enabled: true,
        kind: Component::NetSync(NetSync::default()),
    });
    object
}

/// "crate" and "lamp" have Net Sync and a listener; "plain" has a listener
/// and no Net Sync; "sender" runs `sender`.
fn start(sender: &str) -> (Engine, Runtime) {
    let mut scene = empty_component_scene("messages");
    scene.objects.push(synced("crate"));
    scene.objects.push(synced("lamp"));
    scene.objects.push(simple_object("plain", None));
    scene.objects.push(simple_object("sender", None));
    for id in ["crate", "lamp", "plain"] {
        attach_file_script(
            &mut scene,
            id,
            &format!("{id}-script"),
            &format!("{id}-listener"),
            &format!("Assets/{id}.lua"),
            LISTENER,
            BTreeMap::new(),
        );
    }
    attach_file_script(
        &mut scene,
        "sender",
        "sender-script",
        "sender",
        "Assets/sender.lua",
        sender,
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

fn message(from: u32, object: &str, name: &str, payload: serde_json::Value) -> NetEvent {
    NetEvent::ObjectMessage {
        from,
        object: object.into(),
        name: name.into(),
        payload,
    }
}

fn y(runtime: &Runtime, id: &str) -> f32 {
    let scene = runtime.component_scene().unwrap();
    let index = scene.objects.iter().position(|o| o.id == id).unwrap();
    runtime.component_transforms().unwrap()[index].translation[1]
}

#[test]
fn object_messages_reach_only_their_objects_scripts_and_a_missing_object_is_counted() {
    let run = || {
        let (mut engine, mut runtime) = start(
            r#"return {
              on_update = function(_, _, _, h)
                local stats = h.net.stats()
                h.log("dropped " .. stats.dropped)
              end,
            }"#,
        );
        runtime.set_net_inbox(vec![
            NetEvent::Status {
                status: NetStatus::Connected,
                id: Some(2),
                error: None,
            },
            NetEvent::PeerJoined(1),
            message(1, "crate", "open", json!({"x": 3})),
            message(3, "lamp", "dim", json!(null)),
            // No such object here, and an object whose ID is its own.
            message(1, "ghost", "open", json!({"x": 1})),
            message(1, "plain", "open", json!({"x": 2})),
            // Past the payload limits: dropped, never failing the tick.
            message(1, "crate", "deep", json!({"a": {"b": {"c": {"d": 1}}}})),
        ]);
        engine.step(&mut runtime).unwrap();
        let first: Vec<String> = logs(&runtime).iter().map(|log| log.to_string()).collect();
        engine.step(&mut runtime).unwrap();
        let second: Vec<String> = logs(&runtime).iter().map(|log| log.to_string()).collect();
        let moved = (
            y(&runtime, "crate"),
            y(&runtime, "lamp"),
            y(&runtime, "plain"),
        );
        (first, second, moved)
    };
    let (first, second, moved) = run();
    assert_eq!(
        first,
        [
            "crate got open from 1 x=3 on crate",
            "lamp got dim from 3 x=nil on lamp",
            "dropped 0",
        ]
    );
    // The count commits with the tick that dropped them.
    assert_eq!(second, ["dropped 3"]);
    // Each callback moved its own object, and only that.
    assert_eq!(moved, (1.0, 1.0, 0.0));
    // In-process peers stepped in the same order give the same results.
    assert_eq!(run(), (first, second, moved));
}

fn hosting() -> NetEvent {
    NetEvent::Status {
        status: NetStatus::Hosting,
        id: Some(1),
        error: None,
    }
}

/// The error a hosting game's `send_to` call raises, which fails its tick.
fn refused(call: &str) -> String {
    let code = format!(
        "return {{ on_update = function(_, _, _, h)\n  if h.net.status() == 'hosting' then {call} end\nend }}"
    );
    let (mut engine, mut runtime) = start(&code);
    runtime.set_net_inbox(vec![hosting()]);
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(runtime.take_net_outbox().is_empty());
    error.message
}

#[test]
fn send_to_takes_objects_with_the_same_id_in_every_game() {
    let (mut engine, mut runtime) = start(
        r#"return {
          on_update = function(_, _, _, h)
            if h.net.status() ~= "hosting" then
              -- Offline nothing is sent, so any object will do.
              h.net.send_to(h.find("plain"), "hello")
              return
            end
            h.net.send_to(h.find("crate"), "open", {x = 1})
            h.net.send_to(h.find("lamp"), "dim", 0.5, 2)
          end,
        }"#,
    );
    engine.step(&mut runtime).unwrap();
    let offline = runtime.take_net_outbox();
    assert!(
        matches!(offline.as_slice(), [NetCommand::SendTo { object, .. }] if object == "plain"),
        "{offline:?}"
    );
    runtime.set_net_inbox(vec![hosting()]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_net_outbox(),
        [
            NetCommand::SendTo {
                object: "crate".into(),
                to: None,
                name: "open".into(),
                payload: json!({"x": 1}),
            },
            NetCommand::SendTo {
                object: "lamp".into(),
                to: Some(2),
                name: "dim".into(),
                payload: json!(0.5),
            },
        ]
    );
    for (call, expected) in [
        (
            r#"h.net.send_to(h.find("plain"), "open")"#,
            "requires a scene object with Net Sync or one from host.net.spawn",
        ),
        (r#"h.net.send_to(h.find("crate"), "")"#, "1 to 64 bytes"),
        (
            r#"h.net.send_to(h.find("crate"), "x", nil, 0)"#,
            "host.net.send_to peer must be a peer id",
        ),
        (r#"h.net.send_to(h.find("crate"), "x", {{{{1}}}})"#, "nest"),
        (r#"h.net.send_to("crate", "x")"#, "host.net.send_to"),
    ] {
        let message = refused(call);
        assert!(message.contains(expected), "{call}: {message}");
    }
}
