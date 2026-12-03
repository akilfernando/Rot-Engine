//! `host.net.set_value` and `host.net.value` between runtimes on one
//! thread, with the driver's delivery stood in for by `deliver`.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, RuntimePrefab};
use rot_scene::net_sync::NetSync;
use rot_scene::PropertyValue;
use serde_json::{json, Value as Json};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent};
use crate::net_spawn_tests::{deliver, Game};

/// Acts on `net:do` messages the test injects and logs what it hears.
const GAME: &str = r#"
local cases = {
  empty_key = function() return "", 1 end,
  long_key = function() return string.rep("k", 33), 1 end,
  long_text = function() return "k", string.rep("x", 257) end,
  five = function() return "k", {1, 2, 3, 4, 5} end,
  words = function() return "k", {"a"} end,
  map = function() return "k", {a = 1} end,
  empty = function() return "k", {} end,
  nan = function() return "k", 0 / 0 end,
  object = function(h) return "k", h.self end,
}
return {
  properties = { ball = "prefab" },
  on_start = function(_, props, h)
    h.on("net_value", function(e, h)
      h.log("heard " .. e.key .. "=" .. tostring(e.value) .. " from " .. e.from
        .. " on " .. tostring(e.object.id))
    end)
    h.on("net:do", function(e, h)
      local d = e.data
      local target = d.id and h.find(d.id)
      if d.op == "set" then
        h.net.set_value(target, d.key, d.value)
        h.log("read " .. tostring(h.net.value(target, d.key)))
      elseif d.op == "twice" then
        h.net.set_value(target, d.key, 1)
        h.net.set_value(target, d.key, 2)
      elseif d.op == "list" then
        h.net.set_value(target, d.key, {1, 2.5, -3})
        local list = h.net.value(target, d.key)
        h.log("list " .. #list .. " " .. list[2])
      elseif d.op == "read" then
        h.log("read " .. tostring(h.net.value(target, d.key)))
      elseif d.op == "case" then
        h.net.set_value(target, cases[d.case](h))
      elseif d.op == "count" then
        for i = 1, d.n do h.net.set_value(target, "k" .. i, i) end
      elseif d.op == "spawn" then
        h.net.spawn(props.ball, {translation = {0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}})
      elseif d.op == "destroy" then
        h.destroy(target)
      elseif d.op == "owner" then
        h.net.set_owner(target, d.peer)
      end
    end)
  end,
}"#;

fn net_sync(id: &str) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::NetSync(NetSync::default()),
    }
}

fn scene() -> ComponentScene {
    let mut ball = empty_component_scene("ball");
    ball.objects.push(simple_object("ball", None));
    ball.objects[0].components.push(net_sync("ball-sync"));
    let mut scene = empty_component_scene("values");
    scene.objects.extend([
        simple_object("game", None),
        simple_object("capsule", None),
        simple_object("plain", None),
    ]);
    scene.objects[1].components.push(net_sync("capsule-sync"));
    attach_file_script(
        &mut scene,
        "game",
        "game-script",
        "game",
        "Assets/game.lua",
        GAME,
        BTreeMap::from([("ball".into(), PropertyValue::PrefabRef(Some("ball".into())))]),
    );
    scene
        .runtime_prefabs
        .insert("ball".into(), RuntimePrefab::new("ball", ball).unwrap());
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    ComponentScene::read_json(bytes.as_slice()).unwrap()
}

/// One tick of a host and a client: both step, then trade commands.
fn tick(host: &mut Game, client: &mut Game) -> (Vec<NetCommand>, Vec<NetCommand>) {
    let sent = host.step();
    let back = client.step();
    client.inbox.extend(deliver(1, &sent));
    host.inbox.extend(deliver(client.id, &back));
    (sent, back)
}

fn session() -> (Game, Game) {
    let scene = scene();
    let mut host = Game::new(&scene, 1);
    let mut client = Game::new(&scene, 2);
    host.connect(&[2]);
    client.connect(&[1]);
    tick(&mut host, &mut client);
    (host, client)
}

fn set(id: &str, key: &str, value: Json) -> Json {
    json!({"op": "set", "id": id, "key": key, "value": value})
}

fn values(commands: &[NetCommand]) -> Vec<(&str, &str, &Json)> {
    commands
        .iter()
        .filter_map(|command| match command {
            NetCommand::Value { object, key, value } => {
                Some((object.as_str(), key.as_str(), value))
            }
            _ => None,
        })
        .collect()
}

fn stored(game: &Game, object: &str, key: &str) -> Option<Json> {
    let state = game.runtime.scene_flow.net.state();
    state.value(object, key).cloned()
}

#[test]
fn the_setter_reads_a_value_at_once_and_every_other_game_hears_it() {
    let (mut host, mut client) = session();
    host.order(set("capsule", "score", json!(3)));
    let (sent, _) = tick(&mut host, &mut client);
    assert_eq!(host.logs(), ["read 3"]);
    assert_eq!(values(&sent), [("capsule", "score", &json!(3))]);
    tick(&mut host, &mut client);
    assert_eq!(client.logs(), ["heard score=3 from 1 on capsule"]);
    assert!(host.logs().is_empty(), "the setter hears nothing");
    assert_eq!(stored(&client, "capsule", "score"), Some(json!(3)));

    // An equal value sends nothing; 3.0 equals 3.
    host.order(set("capsule", "score", json!(3.0)));
    let (sent, _) = tick(&mut host, &mut client);
    assert!(values(&sent).is_empty());
    // A second set in one tick replaces the first.
    host.order(json!({"op": "twice", "id": "capsule", "key": "lives"}));
    let (sent, _) = tick(&mut host, &mut client);
    assert_eq!(values(&sent), [("capsule", "lives", &json!(2))]);
    // Lists of numbers round-trip.
    host.order(json!({"op": "list", "id": "capsule", "key": "colour"}));
    tick(&mut host, &mut client);
    assert_eq!(host.logs(), ["list 3 2.5"]);
    tick(&mut host, &mut client);
    assert_eq!(
        stored(&client, "capsule", "colour"),
        Some(json!([1, 2.5, -3]))
    );

    // nil removes it everywhere.
    host.order(set("capsule", "score", Json::Null));
    let (sent, _) = tick(&mut host, &mut client);
    assert_eq!(host.logs(), ["read nil"]);
    assert_eq!(values(&sent), [("capsule", "score", &Json::Null)]);
    tick(&mut host, &mut client);
    assert_eq!(client.logs(), ["heard score=nil from 1 on capsule"]);
    assert_eq!(stored(&client, "capsule", "score"), None);
    assert_eq!(stored(&client, "capsule", "lives"), Some(json!(2)));
}

/// The error of a tick that runs `order`, in the host or the client of a
/// fresh session. A failed tick keeps its events, so each needs its own.
fn failure(order: Json, client: bool) -> (String, Game) {
    let (host, guest) = session();
    let mut game = if client { guest } else { host };
    game.order(order);
    let failed = game.try_step().unwrap_err();
    assert!(game.runtime.take_net_outbox().is_empty(), "sent nothing");
    (failed.message, game)
}

#[test]
fn values_are_checked_with_errors_that_say_why() {
    let case = |name: &str| json!({"op": "case", "id": "capsule", "case": name});
    let expected = [
        ("empty_key", "keys are 1 to 32 bytes"),
        ("long_key", "keys are 1 to 32 bytes"),
        ("long_text", "strings are at most 256 bytes"),
        ("five", "a list of 1 to 4 numbers"),
        ("words", "a list of 1 to 4 numbers"),
        ("map", "a list of 1 to 4 numbers"),
        ("empty", "a list of 1 to 4 numbers"),
        ("nan", "numbers must be finite"),
        ("object", "a list of 1 to 4 numbers"),
    ];
    for (name, error) in expected {
        let (failed, _) = failure(case(name), false);
        assert!(failed.contains(error), "{name}: {failed}");
    }
    let (failed, _) = failure(set("plain", "score", json!(1)), false);
    assert!(
        failed.contains("requires an object with Net Sync"),
        "{failed}"
    );

    // Sixteen keys an object; the seventeenth fails the tick, which keeps
    // nothing.
    let (failed, game) = failure(json!({"op": "count", "id": "capsule", "n": 17}), false);
    assert!(failed.contains("at most 16 values"), "{failed}");
    assert_eq!(stored(&game, "capsule", "k1"), None);
    let (mut host, _) = session();
    host.order(json!({"op": "count", "id": "capsule", "n": 16}));
    assert_eq!(values(&host.step()).len(), 16);

    // Only the controller sets: the client is told who controls it.
    let (failed, _) = failure(set("capsule", "score", json!(1)), true);
    assert!(
        failed.contains("peer 1 controls this object; only that game can set its values"),
        "{failed}"
    );
}

#[test]
fn values_follow_a_spawned_object_through_a_handoff_and_go_with_it() {
    let (mut host, mut client) = session();
    host.order(json!({"op": "spawn"}));
    tick(&mut host, &mut client);
    host.order(set("rot-net-1-1", "score", json!(5)));
    tick(&mut host, &mut client);
    tick(&mut host, &mut client);
    assert_eq!(client.logs(), ["heard score=5 from 1 on rot-net-1-1"]);

    // Handed to the client, the value stays and the client may set more;
    // the host no longer may.
    host.order(json!({"op": "owner", "id": "rot-net-1-1", "peer": 2}));
    tick(&mut host, &mut client);
    tick(&mut host, &mut client);
    client.order(set("rot-net-1-1", "lives", json!(3)));
    let (_, back) = tick(&mut host, &mut client);
    assert_eq!(client.logs(), ["read 3"]);
    assert_eq!(values(&back), [("rot-net-1-1", "lives", &json!(3))]);
    tick(&mut host, &mut client);
    assert_eq!(host.logs(), ["heard lives=3 from 2 on rot-net-1-1"]);
    assert_eq!(stored(&host, "rot-net-1-1", "score"), Some(json!(5)));
    assert_eq!(stored(&client, "rot-net-1-1", "score"), Some(json!(5)));

    // Destroyed, it takes its values from both games.
    client.order(json!({"op": "destroy", "id": "rot-net-1-1"}));
    tick(&mut host, &mut client);
    tick(&mut host, &mut client);
    assert!(!host.has("rot-net-1-1") && !client.has("rot-net-1-1"));
    for game in [&host, &client] {
        assert!(game.runtime.scene_flow.net.state().values.is_empty());
    }
}

#[test]
fn the_host_cannot_set_a_value_on_an_object_it_handed_away() {
    let (mut host, mut client) = session();
    host.order(json!({"op": "owner", "id": "capsule", "peer": 2}));
    tick(&mut host, &mut client);
    host.order(set("capsule", "score", json!(6)));
    let failed = host.try_step().unwrap_err();
    assert!(failed.message.contains("peer 2 controls"), "{failed:?}");
    assert!(host.runtime.take_net_outbox().is_empty());
}

#[test]
fn without_a_session_values_stay_in_this_game() {
    let scene = scene();
    let mut game = Game::new(&scene, 1);
    game.order(set("capsule", "score", json!(1)));
    let sent = game.step();
    assert_eq!(game.logs(), ["read 1"]);
    assert!(values(&sent).is_empty());
    game.order(json!({"op": "read", "id": "capsule", "key": "score"}));
    game.step();
    assert_eq!(game.logs(), ["read 1"]);
    // A spawned object's values go when it is destroyed.
    game.order(json!({"op": "spawn"}));
    game.step();
    game.order(set("rot-prefab-1", "score", json!(2)));
    game.step();
    assert_eq!(stored(&game, "rot-prefab-1", "score"), Some(json!(2)));
    game.order(json!({"op": "destroy", "id": "rot-prefab-1"}));
    game.step();
    assert_eq!(stored(&game, "rot-prefab-1", "score"), None);
    // Starting a session starts its table afresh.
    game.connect(&[]);
    game.step();
    assert_eq!(stored(&game, "capsule", "score"), None);
}

#[test]
fn received_values_a_game_cannot_take_are_ignored_with_a_warning() {
    let (mut host, mut client) = session();
    let value = |from: u32, object: &str, key: &str, value: Json| NetEvent::Value {
        from,
        object: object.into(),
        key: key.into(),
        value,
    };
    client.inbox.extend([
        value(1, "plain", "k", json!(1)),
        value(1, "capsule", "", json!(1)),
        value(1, "capsule", "k", json!({"a": 1})),
        value(2, "capsule", "k", json!(1)),
        value(1, "capsule", "ok", json!(true)),
    ]);
    client.step();
    let logs = client.logs();
    assert_eq!(logs.len(), 5, "{logs:?}");
    assert!(logs.contains(&"heard ok=true from 1 on capsule".to_owned()));
    assert_eq!(
        client.runtime.scene_flow.net.state().values.len(),
        1,
        "only the good value was kept"
    );
    host.step();
}
