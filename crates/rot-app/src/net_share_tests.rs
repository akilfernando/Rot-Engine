//! What a changed game may use up of what the host's own scripts share, and
//! what a fault in one handler may cost the others. Built games on
//! 127.0.0.1 only.
use super::misuse_tests::{at, ball, cube, engine, node, scene, sync, Duel, ONE};
use super::session_tests::{read, script};
use super::*;
use rot_behavior::net::net_object_id;
use rot_scene::component_scene::{Component, ComponentScene, RuntimePrefab};
use rot_scene::input::ActionFrame;
use rot_scene::{PropertyValue, SoundRef};
use serde_json::json;

/// A scene with a prefab "thing", and `lua` as the script of "ear".
fn listening(lua: &str, mut objects: Vec<Json>) -> ComponentScene {
    let sparks = json!({"type": "particle_system", "play_on_start": false, "emission_rate": 0.0});
    objects.push(node("ear", None, 0.0, ONE, &[sparks]));
    let mut scene = scene(objects);
    let thing = vec![node("thing", None, 0.0, ONE, &[sync()])];
    let prefab = RuntimePrefab::new("thing", read("thing", thing)).unwrap();
    scene.runtime_prefabs.insert("thing".into(), prefab);
    let beep = SoundRef {
        asset_id: Some("beep".into()),
        gain: 1.0,
        playback: Default::default(),
    };
    let round = vec![node("round", None, 0.0, ONE, &[sync(), ball()])];
    let prefab = RuntimePrefab::new("round", read("round", round)).unwrap();
    scene.runtime_prefabs.insert("round".into(), prefab);
    script(&mut scene, "ear", "ear", lua);
    let ear = scene.objects.iter_mut().find(|node| node.id == "ear");
    let script = ear.unwrap().components.last_mut().unwrap();
    let Component::Script { binding, .. } = &mut script.kind else {
        unreachable!("a script was just added");
    };
    binding.properties.extend([
        (
            "thing".to_owned(),
            PropertyValue::PrefabRef(Some("thing".into())),
        ),
        ("beep".to_owned(), PropertyValue::SoundRef(beep)),
    ]);
    scene
}

/// An honest built game that hosts `scene`.
fn built(scene: &ComponentScene, objects: &[&str]) -> Duel {
    let mut engine = engine();
    engine.set_play_on_after_peer_faults(true);
    Duel::host_on(engine, scene, objects)
}

fn message(name: &str, payload: Json) -> NetCommand {
    NetCommand::Send {
        to: None,
        name: name.into(),
        payload,
    }
}

/// Sends `commands` and waits until all are there, so that the honest game
/// takes as many as it can in one tick.
fn at_once(duel: &mut Duel, commands: Vec<NetCommand>) {
    duel.send(commands);
    for _ in 0..20 {
        duel.changed.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A message to the honest game's own scripts, from itself.
fn own(duel: &mut Duel, payload: Json) {
    duel.honest.hear(vec![NetEvent::Message {
        from: HOST_ID,
        name: "own".into(),
        payload,
    }]);
}

/// Runs until the Console has said `what`.
fn hear(duel: &mut Duel, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while duel.told(what) == 0 {
        assert!(
            Instant::now() < deadline,
            "no {what:?} in {:?}",
            duel.console
        );
        duel.run(1);
    }
}

/// Runs until the honest game takes `count` messages in one tick.
fn hear_all(duel: &mut Duel, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < deadline, "never {count} at once");
        duel.run(1);
        let messages = duel.honest.events.iter();
        if messages
            .filter(|event| matches!(event, NetEvent::Message { .. }))
            .count()
            >= count
        {
            return;
        }
    }
}

/// `of` runs `n` times for each of `messages`. The host's own script does it
/// once a tick, and `whole` times in the one tick it is asked to.
fn shares(name: &str, of: &str, (messages, n): (usize, usize), whole: usize) {
    let lua = format!(
        r#"return {{
  on_start = function(_, _, h)
    h.on("some", function() end)
    h.on("net:ask", function(e, h) local p = things for i = 1, e.data do {of} end end)
    h.on("net:own", function(e) mine = e.data end)
    mine = 1
  end,
  on_update = function(_, p, _, h)
    things = p
    for i = 1, mine do {of} end
    if mine > 1 then h.log("did " .. mine) end
    mine = 1
  end,
}}"#
    );
    let mut duel = built(&listening(&lua, vec![]), &[]);
    duel.run(2);
    at_once(&mut duel, vec![message("ask", json!(n)); messages]);
    hear_all(&mut duel, messages);
    duel.run(3);
    assert_eq!(duel.told("failed"), 0, "{name}: {:?}", duel.console);
    // Past the share of messages only the message fails.
    at_once(&mut duel, vec![message("ask", json!(whole + 1))]);
    hear(&mut duel, "A script failed on net:ask");
    duel.run(3);
    // The host has the whole for itself, and no more.
    own(&mut duel, json!(whole));
    hear(&mut duel, "did");
    own(&mut duel, json!(whole + 1));
    let ended = (0..3).any(|_| duel.honest.try_step(&ActionFrame::default()).is_err());
    assert!(ended, "{name}: the host's own call past the limit fails");
}

#[test]
fn messages_use_up_only_their_own_share_of_a_tick() {
    let ray = "h.raycast({0, 50, 0}, {0, 1, 0}, 1)";
    shares("calls", "h.net.send('reply', i)", (256, 1), 256);
    shares("queries", ray, (64, 16), 1_024);
    shares("events", "h.emit('some')", (64, 63), 4_096 - 1);
    shares("sounds", "h.play_sound('beep')", (64, 1), 64);
    let part = "local c = h.self:add_component('Light') c:remove()";
    shares("components", part, (250, 4), 1_000);
    let emit = "h.self:component('ParticleSystem'):emit(1)";
    shares("particles", emit, (64, 64), 4_096);
}

#[test]
fn objects_and_values_a_player_adds_leave_the_host_its_own() {
    let lua = r#"return {
  on_start = function(_, _, h)
    h.on("net:own", function(e) order = e.data end)
  end,
  on_update = function(_, p, _, h)
    if order == "spawn" then
      h.net.spawn(p.thing, {translation = {0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}})
    elseif order == "value" then
      h.net.set_value(h.find("hat"), "mine", 1)
    end
    if order then h.log("did " .. order) end
    order = nil
  end,
}"#;
    let scene = listening(lua, vec![node("hat", None, 1.0, ONE, &[sync()])]);
    let mut duel = built(&scene, &["hat"]);
    for first in (1..=1_024).step_by(64) {
        duel.send((first..first + 64).map(thing).collect());
        duel.run(1);
    }
    let value = |key: usize| NetCommand::Value {
        object: "hat".into(),
        key: format!("k{key}"),
        value: json!(key),
    };
    duel.send((0..16).map(value).collect());
    let last = net_object_id(2, 1_024);
    let deadline = Instant::now() + Duration::from_secs(120);
    while duel.honest.runtime.object_translation(&last).is_none() {
        assert!(Instant::now() < deadline, "the last spawn never came");
        duel.run(1);
    }
    duel.run(5);
    own(&mut duel, json!("spawn"));
    hear(&mut duel, "did spawn");
    let mine = net_object_id(1, 1);
    assert!(duel.honest.runtime.object_translation(&mine).is_some());
    duel.honest
        .order(json!({"op": "owner", "id": "hat", "peer": 1}));
    duel.run(2);
    own(&mut duel, json!("value"));
    hear(&mut duel, "did value");
    assert_eq!(duel.honest.runtime.net_stats().peers, 1);
}

/// Handlers that start and spawn for what players ask have a share too.
#[test]
fn what_handlers_keep_going_leaves_the_host_room() {
    for (of, whole) in [
        ("h.start_coroutine(function() h.wait(1000) end)", 64),
        ("h.on('some', function() end)", 8_000),
        ("h.net.spawn(p.thing, {translation = {0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}})", 1_024),
        ("h.net.set_value(h.find('hat'), 'k' .. i, 1)", 16),
    ] {
        let lua = format!(
            r#"return {{
  on_start = function(_, _, h)
    h.on("net:ask", function(e, h) local p = things for i = e.data[1], e.data[2] do {of} end end)
    h.on("net:own", function(e) order = true end)
  end,
  on_update = function(_, p, _, h)
    things = p
    if order then
      for i = -1, -1 do {of} end
      h.log("did it")
    end
    order = nil
  end,
}}"#
        );
        let scene = listening(&lua, vec![node("hat", None, 1.0, ONE, &[sync()])]);
        let mut duel = built(&scene, &[]);
        duel.run(2);
        // Until one is refused, which only the message feels.
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut next = 1;
        while duel.told("A script failed on net:ask") == 0 {
            assert!(Instant::now() < deadline, "{of} never met a limit");
            duel.send(vec![message("ask", json!([next, next + 63]))]);
            next += 64;
            duel.run(1);
        }
        assert!(
            next > whole,
            "{of}: a game inside the limit of today is fine"
        );
        own(&mut duel, json!(1));
        hear(&mut duel, "did it");
    }
}

/// A key that a handler added stays in the part for messages, also when
/// the script sets it again in the same tick. The host closes a game that
/// adds more keys than both parts hold.
#[test]
fn a_key_a_handler_added_and_on_update_changes_keeps_its_part() {
    let lua = r#"return {
  on_start = function(_, _, h)
    h.on("net:key", function(e, h)
      keys = (keys or 0) + 1
      h.net.set_value(h.find("hat"), "k" .. keys, 0)
      new = "k" .. keys
    end)
  end,
  on_update = function(_, _, _, h)
    if new then h.net.set_value(h.find("hat"), new, 1) end
    new = nil
  end,
}"#;
    let scene = listening(lua, vec![node("hat", None, 1.0, ONE, &[sync()])]);
    let mut engine = engine();
    engine.set_play_on_after_peer_faults(true);
    let mut duel = Duel::join_on(engine, &scene);
    duel.send(vec![NetCommand::Owner {
        object: "hat".into(),
        peer: 2,
    }]);
    duel.run(5);
    for _ in 0..40 {
        duel.send(vec![message("key", json!(1))]);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            assert!(Instant::now() < deadline, "the message never came");
            duel.run(1);
            let mut events = duel.honest.events.iter();
            if events.any(|event| matches!(event, NetEvent::Message { .. })) {
                break;
            }
        }
    }
    duel.run(20);
    assert_eq!(duel.told("A script failed on net:key"), 1, "past 16 keys");
    assert_eq!(duel.honest.runtime.net_stats().peers, 1);
}

/// What a script waits for on behalf of a message is the message's as well.
#[test]
fn a_wait_that_a_message_began_does_not_end_the_game() {
    let lua = r#"return {
  on_start = function(_, _, h)
    h.on("net:late", function(e, h)
      h.start_coroutine(function() h.wait_frames(3) local _ = e.data.a.b end)
    end)
    h.on("net:slow", function(e, h)
      h.start_coroutine(function() h.wait_frames(3) while true do end end)
    end)
    h.on("net:own", function(e, h)
      h.start_coroutine(function() h.wait_frames(3) local _ = e.data.a.b end)
    end)
  end,
  on_update = function(pose) for i = 1, 1000 do end pose.translation[2] = pose.translation[2] + 0.001 end,
}"#;
    let mut duel = built(&listening(lua, vec![]), &[]);
    let slow = std::iter::repeat_n(message("slow", json!(1)), 40);
    at_once(&mut duel, slow.chain([message("late", json!(1))]).collect());
    hear(&mut duel, "A script failed on net:late from peer 2");
    hear(&mut duel, "A script failed on net:slow from peer 2");
    duel.run(10);
}

fn gamepad() -> ActionFrame {
    let frame = json!({"$device": {"type": "device", "device": "gamepad"}});
    serde_json::from_value(frame).unwrap()
}

/// Slow messages do not cost the callbacks after them, whichever those are.
#[test]
fn slow_messages_leave_the_game_its_instructions() {
    let lua = r#"
local function work() for i = 1, 200000 do end end
return {
  on_start = function(_, _, h)
    h.on("net:slow", function() while true do end end)
  end,
  on_net_message = function() while true do end end,
  on_input_device_changed = function(_, _, _, h) work() h.log("picked up") end,
  on_update = function(_, _, _, h) work() end,
}"#;
    let mut scene = listening(lua, vec![node("hat", None, 1.0, ONE, &[sync()])]);
    script(&mut scene, "hat", "ear", lua);
    let to_hat = NetCommand::SendTo {
        object: "hat".into(),
        to: None,
        name: "slow".into(),
        payload: json!(1),
    };
    for slow in [message("slow", json!(1)), to_hat] {
        let mut duel = built(&scene, &[]);
        duel.run(2);
        at_once(&mut duel, vec![slow; 60]);
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            assert!(Instant::now() < deadline, "never picked up");
            let heard = duel.told("A script failed") > 0;
            let stepped = duel.honest.try_step(&gamepad());
            stepped.unwrap_or_else(|error| panic!("the game ended: {}", error.message));
            duel.console.extend(duel.honest.take_logs());
            if heard && duel.told("picked up") > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// An object left where a player had it moves only for a pose that then
/// stands.
#[test]
fn a_pose_that_is_left_out_all_the_same_moves_nothing() {
    let scene = listening(
        "return { on_start = function() end }",
        vec![
            node("cart", None, 0.0, ONE, &[sync()]),
            node("crate", Some("cart"), 5.0, ONE, &[sync(), cube()]),
            node("load", Some("cart"), 20.0, ONE, &[cube()]),
        ],
    );
    let mut duel = Duel::host(&scene, &["cart", "crate"]);
    duel.poses(&[at("crate", 8.0)]);
    duel.run(20);
    duel.honest
        .order(json!({"op": "owner", "id": "crate", "peer": 1}));
    duel.run(140);
    assert_eq!(duel.x("crate"), 8.0);
    duel.poses(&[at("cart", 9_993.0)]);
    duel.run(20);
    assert_eq!((duel.x("cart"), duel.x("crate")), (0.0, 8.0));
    assert_eq!(duel.told("crate back"), 0, "{:?}", duel.console);
}

/// A listener that fails costs only itself, and slow messages cost nobody
/// the news of who came and went.
#[test]
fn one_handler_that_fails_hides_no_event_from_the_others() {
    let trips = r#"return { on_start = function(_, _, h)
        h.on("net_peer_left", function(e) local _ = e.peer.a.b end)
        h.on("net:slow", function() while true do end end)
    end }"#;
    let hears = r#"return { on_start = function(_, _, h)
        h.on("net_peer_joined", function(e, h) for i = 1, 200000 do end h.log("joined " .. e.peer) end)
        h.on("net_peer_left", function(e, h) h.log("left " .. e.peer) end)
    end }"#;
    let mut scene = listening(trips, vec![node("other", None, 0.0, ONE, &[])]);
    script(&mut scene, "other", "other", hears);
    let mut duel = built(&scene, &[]);
    // All of it waits in the driver, so that one tick has it.
    duel.send(vec![message("slow", json!(1)); 60]);
    let mut late = super::message_tests::join(duel.port);
    let mut events = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !events.contains(&NetEvent::PeerJoined(3)) {
        assert!(Instant::now() < deadline, "nobody joined");
        duel.changed.poll();
        late.poll();
        events.extend(duel.honest.driver.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    let slow = events
        .iter()
        .filter(|event| matches!(event, NetEvent::Message { .. }));
    assert_eq!(slow.count(), 60);
    duel.honest.hear(events);
    duel.run(1);
    assert_eq!(duel.told("joined 3"), 1, "{:?}", duel.console);
    // The peers go, and the first listener trips over each.
    duel.send(vec![NetCommand::Leave]);
    drop(late);
    hear(&mut duel, "left 2");
    hear(&mut duel, "left 3");
    assert_eq!(duel.told("A script failed on net_peer_left"), 1);
}

#[test]
fn each_broken_handler_is_named_and_joining_again_silences_nothing() {
    let lua = r#"return { on_start = function(_, _, h)
        h.on("net:one", function(e) local _ = e.data.a.b end)
        h.on("net:two", function(e) local _ = e.data.a.b end)
    end }"#;
    let scene = listening(lua, vec![node("hat", None, 1.0, ONE, &[sync()])]);
    let mut duel = built(&scene, &[]);
    duel.send(vec![message("one", json!(1)); 3]);
    duel.send(vec![message("two", json!(1)); 3]);
    hear(&mut duel, "A script failed on net:one from peer 2");
    hear(&mut duel, "A script failed on net:two from peer 2");
    assert_eq!(duel.told("A script failed"), 2, "{:?}", duel.console);
    // Others come and go, each with a spawn that cannot stand.
    let refused = |peer: u32| NetCommand::Spawn {
        object: net_object_id(peer, 1),
        asset: "round".into(),
        pose: Transform {
            scale: [1.0, 2.0, 1.0],
            ..Transform::default()
        },
    };
    let visit = |duel: &mut Duel, peer: u32| {
        let mut guest = super::message_tests::join(duel.port);
        guest.apply(vec![refused(peer)]);
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut came = false;
        while !came {
            assert!(Instant::now() < deadline, "peer {peer} sent nothing");
            guest.apply(vec![refused(peer)]);
            guest.poll();
            duel.run(1);
            let mut events = duel.honest.events.iter();
            came = events.any(|event| matches!(event, NetEvent::Spawn { .. }));
        }
        duel.run(1);
    };
    for peer in 3..80 {
        visit(&mut duel, peer);
    }
    let named = duel.told("Left out a spawn");
    assert!((10..77).contains(&named), "it is no flood: {named}");
    // Half a minute later the log has room again.
    duel.run(30 * 60);
    visit(&mut duel, 80);
    assert_eq!(duel.told("Left out a spawn of peer 80"), 1);
}

fn thing(number: u64) -> NetCommand {
    NetCommand::Spawn {
        object: net_object_id(2, number),
        asset: "thing".into(),
        pose: Transform::default(),
    }
}
