//! A changed game that sends anything the protocol allows, most of it from
//! the ends of each range, at a scene with a bit of everything. The honest
//! game must play on, whichever of the two hosts.
//!
//! The seed is fixed. A failure prints it with the step: run the test again
//! and it is the same up to when messages arrive.
use super::misuse_tests::{at, collider, cube, node, scene, sync, Duel, NO_TURN, ONE};
use super::session_tests::{read, script};
use super::*;
use rot_behavior::net::{net_object_id, AnimValue, Shown};
use rot_behavior::net_predict::{InputValue, Plain, PredictInput, PredictState};
use rot_scene::component_scene::{Component, ComponentScene, RuntimePrefab};
use rot_scene::PropertyValue;
use serde_json::json;

const STEPS: usize = 3_000;

/// Moves what it plays by its input, wherever the answer put it.
const WALK: &str = r#"return { on_predict = function(state, input, dt, host)
  local moved = host.move(state, {input.move_x * 600 * dt, state.grounded and 0 or -4 * dt, 0})
  state.grounded = moved.grounded
end }"#;

/// Hears everything and answers it, as games do: with messages, spawns,
/// values, waits, sounds of its own kind and queries. The game's own turn
/// each tick does a little of the same. `TRUSTS` is a built game whose
/// author did not think of what may come.
const TALK: &str = r#"
local shots, turn, came = {}, 0, 0
local function pose()
  return {translation = {3 * #shots, 90, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}}
end
local function answer(h, p, e)
  if TRUSTS and type(e.data) == "table" then local _ = e.data[1].x end
  h.net.send("reply", turn)
  h.raycast({0, 50, 0}, {0, 1, 0}, 5)
  h.emit("answered")
  if h.net.owner(h.self) == h.net.id() then h.net.set_value(h.self, "k" .. turn % 9, turn) end
  if #shots < (TRUSTS and 40 or 20) then shots[#shots + 1] = h.net.spawn(p.thing, pose()) end
  if TRUSTS or turn % 50 == 0 then
    h.start_coroutine(function()
      h.wait(TRUSTS and 5 or 0.1)
      if TRUSTS and e.data == true then error("nobody thought of this") end
      h.net.send("later", 1)
    end)
  end
end
return {
  on_start = function(_, p, h)
    h.on("answered", function() end)
    h.on("net:any", function(e, h)
      if TRUSTS then for _ = 1, 200000 do end end
      answer(h, p, e)
    end)
    h.on("net_value", function(e, h)
      if TRUSTS then local _ = "is " .. e.value end
      if e.object.id ~= h.self.id then answer(h, p, {data = e.value}) end
    end)
    h.on("net_peer_joined", function(e, h) came = came + 1 h.net.send_to(h.self, "hello", e.peer) end)
    h.on("net_peer_left", function(e, h) came = came - 1 if TRUSTS then e.peer() end end)
    h.on("net_peer_left", function(e, h) h.log("gone " .. e.peer) end)
  end,
  on_net_message = function(_, p, m, h)
    if m.name ~= "hello" then answer(h, p, m) end
  end,
  on_update = function(_, p, _, h)
    turn = turn + 1
    for _ = 1, 20000 do end
    h.net.send("mine", turn)
    h.emit("answered")
    h.raycast({0, 50, 0}, {0, 1, 0}, 5)
    if h.net.owner(h.self) == h.net.id() then h.net.set_value(h.self, "turn", turn) end
    if turn % 100 == 0 then
      if mine then h.destroy(mine) end
      mine = h.net.spawn(p.thing, pose())
      h.start_coroutine(function() h.wait_frames(5) end)
    end
    if #shots > 20 and not TRUSTS then h.destroy(table.remove(shots, 1)) end
  end,
}"#;

/// The objects a changed game may be given, and those it may name.
const OBJECTS: [&str; 11] = [
    "cart", "crate", "truck", "tube", "ball", "puppet", "bob", "hero", "actor", "near", "talker",
];

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn of<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())].clone()
    }

    /// One of `most`, its opposite, or something small.
    fn end(&mut self, most: f64) -> f64 {
        let nearly = most * 0.9999;
        self.of(&[
            most,
            -most,
            nearly,
            -nearly,
            most * 0.6,
            1.0,
            -1.0,
            1.0e-4,
            0.0,
            0.0,
        ])
    }

    fn vector(&mut self, most: f64) -> [f32; 3] {
        [(); 3].map(|()| self.end(most) as f32)
    }

    fn pose(&mut self, object: &str) -> SyncPose {
        let turns = [
            NO_TURN,
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.383, 0.0, 0.924],
            [0.5, 0.5, 0.5, 0.5],
            [1.0e18, 0.0, 0.0, 1.0e18],
            [0.3, -0.7, 0.2, 0.6],
        ];
        SyncPose {
            object: object.into(),
            translation: self.vector(10_000.0),
            rotation: self.of(&turns),
            velocity: (self.below(2) == 0).then(|| (self.vector(10_000.0), self.vector(10_000.0))),
        }
    }

    fn anim(&mut self, object: &str) -> AnimPose {
        let time = 1.0e9;
        let blend = (
            self.below(4) as u16,
            self.end(time),
            self.end(time),
            self.of(&[1.0e-30, 1.0e-3, time]),
        );
        let numbers = [
            AnimValue::Number(time),
            AnimValue::Number(-time),
            AnimValue::Number(0.5),
            AnimValue::Bool(true),
        ];
        AnimPose {
            object: object.into(),
            state: self.below(4) as u16,
            time: self.end(time),
            layer_time: self.end(time),
            speed: self.end(time),
            blend: (self.below(2) == 0).then_some(blend),
            params: (0..self.below(5) as u16)
                .map(|param| (param, self.of(&numbers)))
                .collect(),
            triggers: vec![self.below(6) as u16],
            full: self.below(2) == 0,
        }
    }

    fn json(&mut self) -> Json {
        let values = [
            json!(null),
            json!(true),
            json!(f64::MAX),
            json!(-f64::MAX),
            json!(i64::MIN),
            json!(u64::MAX),
            json!("x".repeat(200)),
            json!([f64::MAX, 0, -1.5, 5.0e-324]),
        ];
        self.of(&values)
    }
}

fn thing(shape: Json) -> Json {
    let mut thing = collider(shape);
    thing["role"] = json!("blocker");
    thing
}

/// Parents, uneven scales, each collider shape that needs no asset, bodies
/// on a joint, a Character Controller, three kinds of camera and an
/// Animator with Root Motion.
fn everything(trusts: bool) -> ComponentScene {
    let round = json!({"type": "sphere", "radius": 0.5});
    let tube = json!({"type": "capsule", "radius": 0.3, "height": 1.5});
    let wedge = json!({"type": "polygon", "points": [[0, 0], [1, 0], [0, 1]], "depth": 0.5});
    let lamp = json!({"type": "light", "color": [1, 1, 1], "intensity": 1, "kind": {"type": "point", "range": 5}});
    let body = |gravity: f32| json!({"type": "rigid_body", "body_type": "dynamic", "gravity_scale": gravity});
    let hinge = json!({"type": "joint", "kind": "hinge", "connected_body": "puppet", "anchor": [0.0, 1.0, 0.0]});
    let controller = json!({"type": "character_controller", "radius": 0.3, "height": 1.0});
    let animator = json!({"type": "animator",
    "binding": {"clip": "nod", "looping": true, "targets": {"Head": "head"}},
    "root_motion": {"node": "Head", "include_height": true},
    "state_machine": {
        "entry_state": "one",
        "parameters": {"go": {"type": "trigger"}, "mood": {"type": "float"}, "on": {"type": "bool"}},
        "states": [
            {"name": "one", "clip": "nod", "events": [{"name": "bob", "time": 0.5}, {"name": "end", "time": 1.0}]},
            {"name": "two", "clip": "nod", "looping": false, "speed": 3.0},
        ],
        "layers": [{"name": "over", "clip": "nod", "mask_root": "Head", "weight": 0.5, "blending": "additive"}],
        "transitions": [
            {"from": "one", "to": "two", "duration": 0.2, "conditions": [{"op": "triggered", "parameter": "go"}]},
            {"from": "two", "to": "one", "duration": 0.2, "has_exit_time": true, "exit_time": 0.9},
        ]}});
    let orbit = json!({"type": "camera", "view": {
        "anchor": {"type": "follow", "target_id": "truck", "offset": [8.0, 0.0, 0.0]},
        "yaw": 0.0, "pitch": 0.3, "distance": 5.0, "vertical_fov_degrees": 60.0}});
    let chase = json!({"type": "camera", "view": {"type": "third_person_follow", "target": "cart",
        "pivot_height": 1.25, "arm_distance": 4.5, "elevation_degrees": 12.0,
        "vertical_fov_degrees": 55.0, "probe_radius": 0.25, "recovery_speed": 3.0}});
    let look = json!({"type": "camera", "view": {"type": "transform_perspective",
        "vertical_fov_degrees": 46, "clip": {"near": 0.1, "far": 40.0}, "look_at": {"target": "ball"}}});
    let group =
        json!({"type": "target_group", "members": [{"object": "cart"}, {"object": "ball"}]});
    let near = json!({"type": "net_sync", "send_to": "near", "near_distance": 50.0});
    let decided = json!({"type": "net_sync", "host_decides": true});
    let played = json!({"type": "net_sync", "sync_animator": true});
    let uneven = [2.0, 1.0, 1.0];
    let mut scene = scene(vec![
        node("cart", None, 1.0, uneven, &[sync()]),
        node(
            "wheel",
            Some("cart"),
            5.0,
            [0.5, 1.0, 1.0],
            &[thing(round.clone())],
        ),
        node("lamp", Some("wheel"), 5.0, ONE, std::slice::from_ref(&lamp)),
        node("crate", Some("cart"), 2.0, ONE, &[sync(), cube()]),
        node("truck", None, -20.0, ONE, &[sync(), thing(wedge)]),
        node("tube", Some("truck"), 3.0, ONE, &[sync(), thing(tube)]),
        node(
            "ball",
            Some("tube"),
            3.0,
            [2.0; 3],
            &[sync(), thing(round.clone())],
        ),
        node("puppet", None, 40.0, ONE, &[sync(), body(0.0), cube()]),
        node("hat", Some("puppet"), 30.0, ONE, &[cube()]),
        node(
            "bob",
            None,
            42.0,
            ONE,
            &[sync(), body(1.0), thing(round.clone()), hinge],
        ),
        node("rock", None, 44.0, ONE, &[body(0.0), thing(round.clone())]),
        node("hero", None, 60.0, ONE, &[decided, controller.clone()]),
        node("cape", Some("hero"), 7.0, ONE, &[cube()]),
        node("actor", None, 80.0, ONE, &[played, animator, controller]),
        node("head", Some("actor"), 1.0, ONE, &[cube()]),
        node("near", None, 0.0, ONE, &[near]),
        node("pet", Some("near"), 9.0, ONE, &[cube()]),
        node("talker", None, 5.0, ONE, &[sync()]),
        node("floor", None, 0.0, [1000.0, 1.0, 10.0], &[]),
        node("middle", None, 0.0, ONE, &[group, lamp]),
        node("eye", None, 0.0, ONE, &[orbit]),
        node("eye-2", None, 0.0, ONE, &[chase]),
        node("eye-3", None, 0.0, ONE, &[look]),
    ]);
    let action = json!({"kind": {"type": "axis1d", "negative": ["a"], "positive": ["d"], "gamepad": "left_x"}});
    let action = serde_json::from_value(action).unwrap();
    scene.actions.insert("move_x".into(), action);
    script(&mut scene, "hero", "walk", WALK);
    let talk = TALK.replace("TRUSTS", &trusts.to_string());
    script(&mut scene, "talker", "talk", &talk);
    let talker = scene.objects.iter_mut().find(|node| node.id == "talker");
    let talk = talker.unwrap().components.last_mut().unwrap();
    let Component::Script { binding, .. } = &mut talk.kind else {
        unreachable!("a script was just added");
    };
    let shot = PropertyValue::PrefabRef(Some("shot".into()));
    binding.properties.insert("thing".into(), shot);
    let ball = node("shot", None, 0.0, ONE, &[sync(), body(1.0), thing(round)]);
    let stack = vec![
        node("stack", None, 0.0, ONE, &[sync()]),
        node("lid", Some("stack"), 5.0, ONE, &[cube()]),
    ];
    for (id, objects) in [("shot", vec![ball]), ("stack", stack)] {
        let prefab = RuntimePrefab::new(id, read(id, objects)).unwrap();
        scene.runtime_prefabs.insert(id.into(), prefab);
    }
    scene
}

/// Says where a search was when it fails.
struct Place {
    seed: u64,
    step: usize,
    sent: Vec<NetCommand>,
}

impl Drop for Place {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let Self { seed, step, sent } = self;
            println!("seed {seed:#x}, step {step}, last sent: {sent:#?}");
        }
    }
}

/// What a changed game sends in one step. Both kinds send what any player
/// may; a host has more to say.
fn send(random: &mut Random, step: usize, hosts: bool, spawned: &mut u64) -> NetCommand {
    let own = if hosts { 1 } else { 2 };
    let other = 3 - own;
    let mut object = random.of(&OBJECTS).to_owned();
    if *spawned > 0 && random.below(4) == 0 {
        object = net_object_id(own, 1 + random.below(*spawned as usize) as u64);
    }
    let object = object.as_str();
    let tick = step as u64 + 1;
    match random.below(if hosts { 24 } else { 17 }) {
        0..=5 => {
            let mut objects: Vec<_> = OBJECTS.to_vec();
            objects.retain(|_| random.below(3) == 0);
            objects.push(object);
            let poses = objects.iter().map(|object| random.pose(object));
            NetCommand::Sync {
                tick,
                objects: poses.collect(),
            }
        }
        6 | 7 => NetCommand::Anim {
            tick,
            objects: vec![random.anim("actor")],
        },
        8 | 9 => {
            *spawned += 1;
            let scales = [0.001, 1.0, 1.0, 1.0, 1000.0];
            let scale = random.of(&scales);
            NetCommand::Spawn {
                object: net_object_id(own, *spawned),
                asset: random.of(&["shot", "stack"]).into(),
                pose: Transform {
                    translation: random.vector(10_000.0),
                    rotation: random.vector(10_000.0),
                    scale: random.of(&[[scale; 3], [1.0, scale, 1.0]]),
                },
            }
        }
        10 => NetCommand::Despawn {
            object: net_object_id(own, 1 + random.below(*spawned as usize + 1) as u64),
        },
        11 => NetCommand::Value {
            object: object.into(),
            key: random.of(&["a", "b"]).into(),
            value: random.json(),
        },
        12 => NetCommand::SendTo {
            object: object.into(),
            to: None,
            name: "any".into(),
            payload: random.json(),
        },
        13 => NetCommand::Send {
            to: None,
            name: "any".into(),
            payload: random.json(),
        },
        14..=16 if !hosts => {
            let value = random.of(&[
                InputValue::Axis(1.0),
                InputValue::Axis(-1.0),
                InputValue::Axis(f32::MAX),
                InputValue::Axis(-1.0e10),
                InputValue::Axis2([1.0, 0.0]),
            ]);
            NetCommand::Input {
                object: "hero".into(),
                number: tick,
                inputs: vec![PredictInput(vec![(0, value)])],
            }
        }
        14..=16 => {
            let place = random.vector(10_000.0);
            let mut state = PredictState::at(place, random.vector(3.0));
            let ground = Plain::Bool(true);
            state.own.insert("grounded".into(), ground);
            NetCommand::Answer {
                peer: other,
                object: "hero".into(),
                tick,
                used: tick / 2,
                state: Arc::new(state),
            }
        }
        17 | 18 => NetCommand::Owner {
            object: object.into(),
            peer: random.of(&[1, 1, 2]),
        },
        19 | 20 => NetCommand::Hide {
            peer: other,
            objects: vec![object.into()],
        },
        21 | 22 => NetCommand::Show {
            peer: other,
            shown: vec![Shown {
                from: own,
                tick,
                pose: random.pose(object),
                anim: (object == "actor").then(|| {
                    let anim = random.anim(object);
                    (tick, AnimPose { full: true, ..anim })
                }),
            }],
        },
        _ => NetCommand::Decides {
            objects: vec![(object.into(), random.below(2) == 0)],
        },
    }
}

/// As a `built` game its scripts trust what they hear, and many messages
/// come at once: more than they can answer in a tick. In the editor either
/// stops Play to show it, so there they are careful and are not flooded.
fn search(seed: u64, hosts: bool, built: bool) {
    let mut scene = everything(built);
    let mut engine = super::misuse_tests::engine();
    engine.set_play_on_after_peer_faults(built);
    let mut duel = if hosts {
        Duel::join_on(engine, &scene)
    } else {
        Duel::host_on(engine, &scene, &OBJECTS)
    };
    // Somebody else, who comes and goes.
    let mut guest = None::<NetDriver>;
    scene.objects.clear();
    let mut random = Random(seed);
    let mut spawned = 0;
    let mut place = Place {
        seed,
        step: 0,
        sent: Vec::new(),
    };
    let mut heard = BTreeMap::<&str, usize>::new();
    // The floods make these ticks long ones.
    for step in 0..if built { STEPS * 2 / 3 } else { STEPS } {
        place.step = step;
        place.sent = (0..random.below(3))
            .map(|_| send(&mut random, step, hosts, &mut spawned))
            .collect();
        duel.send(place.sent.clone());
        if built && step % 200 == 100 {
            let any = |payload: Json| NetCommand::Send {
                to: None,
                name: "any".into(),
                payload,
            };
            duel.send((0..300).map(|_| any(random.json())).collect());
        }
        if step % 150 == 20 {
            guest = match guest.take() {
                Some(_) => None,
                None => Some(super::message_tests::join(duel.port)),
            };
        }
        if let Some(guest) = &mut guest {
            guest.poll();
        }
        // The host's own game goes on: it moves things and hands them out.
        if !hosts && random.below(8) == 0 {
            let id = random.of(&OBJECTS);
            let orders = [
                json!({"op": "owner", "id": id, "peer": 1}),
                json!({"op": "owner", "id": id, "peer": 2}),
                json!({"op": "owner", "id": id, "peer": 2}),
                json!({"op": "place", "id": "cart", "x": random.end(100.0)}),
                json!({"op": "place", "id": "truck", "x": random.end(100.0)}),
                json!({"op": "show", "id": "near", "peer": 2, "on": random.below(2) == 0}),
            ];
            duel.honest.order(random.of(&orders));
        }
        duel.run(1);
        for event in &duel.honest.events {
            if let NetEvent::Status { error, .. } = event {
                panic!("the session ended: {error:?}");
            }
            let kind = match event {
                NetEvent::Sync { .. } => "sync",
                NetEvent::Anim { .. } => "anim",
                NetEvent::Spawn { .. } => "spawn",
                NetEvent::Despawn { .. } => "despawn",
                NetEvent::Value { .. } => "value",
                NetEvent::ObjectMessage { .. } => "object message",
                NetEvent::Input { .. } => "input",
                NetEvent::Answer { .. } => "answer",
                NetEvent::Owner { .. } => "owner",
                NetEvent::Show(_) => "show",
                NetEvent::Hide { .. } => "hide",
                NetEvent::Message { .. } => "message",
                NetEvent::PeerJoined(_) => "joined",
                NetEvent::PeerLeft(_) => "left",
                _ => continue,
            };
            *heard.entry(kind).or_default() += 1;
        }
    }
    drop(guest.take());
    let deadline = Instant::now() + Duration::from_secs(60);
    while duel.honest.runtime.net_stats().peers > 1 {
        assert!(Instant::now() < deadline, "the guest never left");
        duel.run(1);
    }
    println!("heard {heard:?}; the Console says {:#?}", duel.console);
    let kinds: &[&str] = if hosts {
        &["answer", "owner", "show", "hide"]
    } else {
        &["input"]
    };
    let both = [
        "sync",
        "anim",
        "spawn",
        "despawn",
        "value",
        "object message",
        "message",
    ];
    for kind in both.iter().chain(kinds) {
        assert!(
            heard.get(kind) > Some(&9),
            "{kind} was hardly heard: {heard:?}"
        );
    }
    let left = heard.get("left").copied().unwrap_or(0);
    assert!(left > 5, "nobody came and went: {heard:?}");
    // The script heard of each, whatever failed before it.
    assert_eq!(duel.told("gone "), left);
    let faults = duel.told("A script failed");
    if built {
        assert!(faults > 3, "{:#?}", duel.console);
    } else {
        assert_eq!(faults, 0, "{:#?}", duel.console);
    }
    // The Console was not flooded, and nothing is stuck for good.
    assert!(duel.console.len() < 200, "{} lines", duel.console.len());
    if hosts {
        let shown = Shown {
            from: 1,
            tick: STEPS as u64,
            pose: at("cart", 3.0),
            anim: None,
        };
        let owner = NetCommand::Owner {
            object: "cart".into(),
            peer: 1,
        };
        let show = NetCommand::Show {
            peer: 2,
            shown: vec![shown],
        };
        let decides = NetCommand::Decides {
            objects: vec![("cart".into(), false)],
        };
        duel.send(vec![owner, decides, show]);
    } else {
        let owner = json!({"op": "owner", "id": "cart", "peer": 2});
        duel.honest.order(owner);
        duel.run(5);
    }
    duel.tick = STEPS as u64;
    // Its crate may be where only the old place of the cart let it be.
    duel.poses(&[at("cart", 3.0), at("crate", 1.0)]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while duel.x("cart") != 3.0 {
        assert!(
            Instant::now() < deadline,
            "the cart is stuck at {}",
            duel.x("cart")
        );
        duel.poses(&[at("cart", 3.0), at("crate", 1.0)]);
    }
}

#[test]
fn whatever_a_changed_player_sends_the_host_plays_on() {
    search(0x5EED_0296, false, false);
}

#[test]
fn whatever_a_changed_host_sends_the_player_plays_on() {
    search(0x5EED_0296, true, false);
}

#[test]
fn whatever_a_changed_player_sends_a_built_host_plays_on() {
    search(0x5EED_0296, false, true);
}

#[test]
fn whatever_a_changed_host_sends_a_built_player_plays_on() {
    search(0x5EED_0296, true, true);
}

/// What a game that hears only honest updates sends and ends up with, as
/// one number, to compare two builds with. It is not pinned: the bits of a
/// physics step may differ between machines.
#[test]
#[ignore = "prints a digest of an honest session, to compare builds"]
fn the_digest_of_an_honest_session() {
    use std::hash::{DefaultHasher, Hash, Hasher};
    for id in [1, 2] {
        let mut engine = super::misuse_tests::engine();
        let mut scene = everything(false);
        // Without the script that answers, as in the builds before it.
        scene.objects.retain(|node| node.id != "talker");
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let other = 3 - id;
        let status = if id == 1 {
            NetStatus::Hosting
        } else {
            NetStatus::Connected
        };
        let mut inbox = vec![
            NetEvent::Status {
                status,
                id: Some(id),
                error: None,
            },
            NetEvent::PeerJoined(other),
        ];
        // Half are the other game's, for a host by an order to its script.
        let theirs = ["cart", "tube", "puppet", "actor"];
        inbox.extend(theirs.map(|object| NetEvent::Message {
            from: other,
            name: "do".into(),
            payload: json!({"op": "owner", "id": object, "peer": other}),
        }));
        if id == 2 {
            let mine = ["crate", "truck", "ball", "bob"];
            inbox = inbox.into_iter().take(2).collect();
            inbox.extend(mine.map(|object| NetEvent::Owner {
                object: object.into(),
                peer: 2,
            }));
        }
        let (mut frames, mut state) = (DefaultHasher::new(), DefaultHasher::new());
        let mut sent = 0;
        for tick in 1..=900u64 {
            let turn = tick as f32 * 0.02;
            if tick % 3 == 0 {
                let poses = ["cart", "tube", "puppet"].map(|object| SyncPose {
                    translation: [turn.sin() * 4.0, turn.cos(), turn * 0.5],
                    rotation: [0.0, 0.0, (turn * 0.1).sin(), (turn * 0.1).cos()],
                    velocity: (object == "puppet").then_some(([1.0, 0.0, 0.0], [0.0; 3])),
                    ..at(object, 0.0)
                });
                inbox.push(NetEvent::Sync {
                    from: other,
                    tick,
                    objects: poses.to_vec(),
                });
            }
            if tick % 60 == 5 {
                inbox.push(NetEvent::Anim {
                    from: other,
                    tick,
                    objects: vec![super::misuse_tests::anim("actor", 1.5)],
                });
                inbox.push(NetEvent::Spawn {
                    from: other,
                    object: net_object_id(other, tick),
                    asset: ["shot", "stack"][(tick / 60 % 2) as usize].into(),
                    pose: Transform {
                        translation: [turn, 5.0, 0.0],
                        ..Transform::default()
                    },
                });
            }
            if tick % 60 == 35 && tick > 120 {
                inbox.push(NetEvent::Despawn {
                    from: other,
                    object: net_object_id(other, tick - 150),
                });
            }
            runtime.set_net_inbox(std::mem::take(&mut inbox));
            engine.step(&mut runtime).unwrap();
            for command in runtime.take_net_outbox() {
                format!("{command:?}").hash(&mut frames);
                sent += 1;
            }
            for object in &runtime.component_scene().unwrap().objects {
                let place = runtime.object_translation(&object.id);
                (&object.id, place.map(|place| place.map(f32::to_bits))).hash(&mut state);
            }
        }
        let (frames, state) = (frames.finish(), state.finish());
        println!("DIGEST game {id}: {sent} sent, frames {frames:x}, state {state:x}");
    }
}
