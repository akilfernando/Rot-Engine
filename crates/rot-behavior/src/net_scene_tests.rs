//! `host.net.load_scene` and the scene loads a session's host chooses,
//! through the real tick: events in as the driver delivers them, the scene
//! request and staged commands out.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::net_sync::NetSync;
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent, NetStatus};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession};

fn entries() -> Vec<(String, String)> {
    vec![
        ("one.scene.json".into(), "scene-one".into()),
        ("two.scene.json".into(), "scene-two".into()),
    ]
}

/// A scene with a Net Sync object "crate" and a script on "game".
fn scene(id: &str, code: &str) -> ComponentScene {
    let mut scene = empty_component_scene(id);
    let mut synced = simple_object("crate", None);
    synced.components.push(ComponentInstance {
        id: "crate-sync".into(),
        enabled: true,
        kind: Component::NetSync(NetSync::default()),
    });
    scene.objects.push(synced);
    scene.objects.push(simple_object("game", None));
    attach_file_script(
        &mut scene,
        "game",
        "game-script",
        "game",
        "Assets/game.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn start(code: &str) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(entries(), "one.scene.json".into());
    let runtime = engine
        .reset_component_with_session(&scene("scene-one", code), 0, false, session)
        .unwrap();
    (engine, runtime)
}

fn status(status: NetStatus, id: u32) -> NetEvent {
    NetEvent::Status {
        status,
        id: Some(id),
        error: None,
    }
}

fn logs(runtime: &Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

/// The error a game's `host.net.load_scene(name)` call raises, if any, and
/// what it staged.
fn call(hosting: bool, name: &str) -> (Option<String>, Vec<NetCommand>) {
    let (mut engine, mut runtime) = start(&format!(
        "return {{ on_update = function(_, _, _, h) h.net.load_scene({name}) end }}"
    ));
    if hosting {
        runtime.set_net_inbox(vec![status(NetStatus::Hosting, 1)]);
    }
    let error = engine.step(&mut runtime).err().map(|error| error.message);
    (error, runtime.take_net_outbox())
}

#[test]
fn only_the_host_loads_a_scene_for_everyone_and_it_names_it_by_scene_id() {
    // By file or by scene ID, the command names the scene ID, which every
    // game's Scenes in Build shares.
    for name in ["'two.scene.json'", "'scene-two'"] {
        let (error, outbox) = call(true, name);
        assert_eq!(error, None);
        assert_eq!(
            outbox,
            [NetCommand::LoadScene {
                scene: "scene-two".into()
            }]
        );
    }
    let (error, outbox) = call(false, "'two.scene.json'");
    assert!(
        error.as_deref().is_some_and(|e| e.contains(
            "only the host can call host.net.load_scene; use host.load_scene to leave the session"
        )),
        "{error:?}"
    );
    assert!(outbox.is_empty());
    for (name, expected) in [
        ("'three.scene.json'", "three.scene.json"),
        ("3", "host.net.load_scene requires a scene name or filename"),
    ] {
        let (error, outbox) = call(true, name);
        assert!(
            error.as_deref().is_some_and(|e| e.contains(expected)),
            "{name}: {error:?}"
        );
        assert!(outbox.is_empty());
    }
}

const LISTENER: &str = r#"return {
  on_start = function(_, _, h)
    for _, name in ipairs({"net_scene_loading", "net_scene_ready", "net_scene_failed", "net_scene_loaded", "message"}) do
      h.on(name, function(event, h)
        local parts = {name}
        for _, key in ipairs({"scene", "peer", "error", "from"}) do
          if event[key] ~= nil then parts[#parts + 1] = key .. "=" .. tostring(event[key]) end
        end
        if event.waiting then parts[#parts + 1] = "waiting=" .. #event.waiting end
        h.log(table.concat(parts, " "))
      end)
    end
  end,
  on_update = function(_, _, _, h)
    local owner = h.net.owner(h.find("crate"))
    h.log("tick " .. h.net.status() .. " id=" .. tostring(h.net.id()) .. " peers=" .. #h.net.peers()
      .. " owner=" .. tostring(owner) .. " value=" .. tostring(h.net.value(h.find("crate"), "hp")))
  end,
}"#;

#[test]
fn a_load_ends_the_tick_and_the_next_scene_carries_the_session_on() {
    let (mut engine, mut runtime) = start(LISTENER);
    runtime.set_net_inbox(vec![
        NetEvent::Status {
            status: NetStatus::Joining,
            id: None,
            error: None,
        },
        status(NetStatus::Connected, 2),
        NetEvent::PeerJoined(1),
        NetEvent::PeerJoined(3),
        NetEvent::Owner {
            object: "crate".into(),
            peer: 2,
        },
        NetEvent::Value {
            from: 1,
            object: "crate".into(),
            key: "hp".into(),
            value: json!(5),
        },
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime).last().map(String::as_str),
        Some("tick connected id=2 peers=2 owner=2 value=5")
    );
    // The load is the tick's last event; what follows waits for the next
    // scene.
    runtime.set_net_inbox(vec![
        NetEvent::LoadScene {
            generation: 1,
            scene: "scene-two".into(),
        },
        NetEvent::Message {
            from: 1,
            name: "message".into(),
            payload: json!(null),
        },
    ]);
    assert!(!runtime.has_scene_request());
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        [
            "net_scene_loading scene=scene-two",
            "tick connected id=2 peers=2 owner=2 value=5"
        ]
    );
    assert!(runtime.has_scene_request());
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::NetLoad("scene-two".into()))
    );
    assert_eq!(runtime.take_scene_request(), None);
    // The next scene keeps the status, ID and peers; owners and values
    // ended with the old scene, so the host owns the crate again.
    let session = runtime.net_scene_session_for("two.scene.json".into());
    let mut next = engine
        .reset_component_with_session(&scene("scene-two", LISTENER), 0, false, session)
        .unwrap();
    engine.step(&mut next).unwrap();
    assert_eq!(
        logs(&next).last().map(String::as_str),
        Some("tick connected id=2 peers=2 owner=1 value=nil")
    );
    // An ordinary load's session starts offline, as before.
    let session = runtime.scene_session_for("two.scene.json".into());
    let mut alone = engine
        .reset_component_with_session(&scene("scene-two", LISTENER), 0, false, session)
        .unwrap();
    engine.step(&mut alone).unwrap();
    assert_eq!(
        logs(&alone).last().map(String::as_str),
        Some("tick offline id=nil peers=0 owner=nil value=nil")
    );
}

#[test]
fn the_host_hears_each_game_ready_or_failed_and_the_load_finished() {
    let (mut engine, mut runtime) = start(LISTENER);
    runtime.set_net_inbox(vec![
        status(NetStatus::Hosting, 1),
        NetEvent::SceneReady {
            peer: 2,
            scene: "scene-two".into(),
        },
        NetEvent::SceneFailed {
            peer: 3,
            scene: "scene-two".into(),
            error: "no such scene".into(),
        },
        NetEvent::SceneLoaded {
            scene: "scene-two".into(),
            waiting: vec![4],
        },
        NetEvent::Dropped(2),
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime)[..4],
        [
            "net_scene_ready scene=scene-two peer=2",
            "net_scene_failed scene=scene-two peer=3 error=no such scene",
            "net_scene_loaded scene=scene-two waiting=1",
            "tick hosting id=1 peers=0 owner=1 value=nil",
        ]
    );
    // Dropped messages are counted, never delivered.
    let (mut engine, mut runtime) =
        start("return { on_update = function(_, _, _, h) h.log('dropped ' .. h.net.stats().dropped) end }");
    runtime.set_net_inbox(vec![status(NetStatus::Hosting, 1), NetEvent::Dropped(2)]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&runtime), ["dropped 2"]);
}

#[test]
fn quitting_wins_over_a_load_and_a_load_wins_over_a_scripts_own() {
    let code = "return { on_update = function(_, props, _, h)
        if h.net.status() == 'connected' then h.load_scene('one.scene.json') end
      end }";
    let (mut engine, mut runtime) = start(code);
    runtime.set_net_inbox(vec![
        status(NetStatus::Connected, 2),
        NetEvent::LoadScene {
            generation: 1,
            scene: "scene-two".into(),
        },
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_scene_request(),
        Some(SceneRequest::NetLoad("scene-two".into()))
    );
    let (mut engine, mut runtime) =
        start("return { on_update = function(_, _, _, h) h.quit() end }");
    runtime.set_net_inbox(vec![
        status(NetStatus::Connected, 2),
        NetEvent::LoadScene {
            generation: 1,
            scene: "scene-two".into(),
        },
    ]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.take_scene_request(), Some(SceneRequest::Quit));
}

#[test]
fn a_host_choosing_twice_in_a_tick_sends_the_last() {
    let (mut engine, mut runtime) = start(
        "return { on_update = function(_, _, _, h)
          if h.net.status() == 'hosting' then
            h.net.load_scene('one.scene.json')
            h.net.send('x')
            h.net.load_scene('two.scene.json')
          end
        end }",
    );
    runtime.set_net_inbox(vec![status(NetStatus::Hosting, 1)]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        runtime.take_net_outbox(),
        [
            NetCommand::Send {
                to: None,
                name: "x".into(),
                payload: json!(null),
            },
            NetCommand::LoadScene {
                scene: "scene-two".into()
            },
        ]
    );
}
