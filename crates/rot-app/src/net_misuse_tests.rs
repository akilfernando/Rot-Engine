//! What a changed game may send within every rule of the protocol, and must
//! not end the other games with. Whole games on 127.0.0.1 only: one plays
//! the scene honestly, the other is a driver that sends what a test says.
use super::session_tests::{hosting_on, read, script, Game};
use super::*;
use rot_behavior::net::Shown;
use rot_behavior::{Engine, Limits};
use rot_scene::component_scene::{ComponentScene, RuntimePrefab};
use rot_scene::input::ActionFrame;
use serde_json::json;

pub(super) const NO_TURN: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Hands objects out and puts them in place, by `net:do` messages the test
/// puts in the inbox of its own game.
const BOSS: &str = r#"
local ops = {
  owner = function(h, e) h.net.set_owner(h.find(e.id), e.peer) end,
  place = function(h, e)
    local object = h.find(e.id)
    local pose = object.transform
    pose.translation = {e.x, 0, 0}
    object:set_transform(pose)
  end,
  push = function(h, e)
    h.find(e.id):component("RigidBody"):set_velocity({e.x, 0, 0})
  end,
  show = function(h, e) h.net.set_visible(h.find(e.id), e.peer, e.on) end,
}
return {
  properties = { thing = "prefab" },
  on_start = function(_, _, h)
    h.on("net:do", function(e, h) ops[e.data.op](h, e.data) end)
  end,
}"#;

pub(super) fn sync() -> Json {
    json!({"type": "net_sync"})
}

pub(super) fn collider(shape: Json) -> Json {
    json!({"type": "collider", "role": "blocker", "offset": [0.0, 0.0, 0.0], "shape": shape})
}

pub(super) fn cube() -> Json {
    collider(json!({"type": "box", "half_extents": [0.5, 0.5, 0.5]}))
}

pub(super) fn ball() -> Json {
    collider(json!({"type": "sphere", "radius": 0.5}))
}

/// An object at `x` on `parent`, with `components` that need no IDs.
pub(super) fn node(
    id: &str,
    parent: Option<&str>,
    x: f32,
    scale: [f32; 3],
    components: &[Json],
) -> Json {
    let components: Vec<Json> = components
        .iter()
        .enumerate()
        .map(|(at, component)| {
            let mut component = component.clone();
            let fields = component.as_object_mut().unwrap();
            fields
                .entry("id")
                .or_insert_with(|| json!(format!("{id}-{at}")));
            fields.insert("enabled".into(), json!(true));
            component
        })
        .collect();
    json!({
        "id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": [x, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": scale},
        "components": components,
    })
}

/// The honest game's engine, with a clip of one second that lifts "Head".
pub(super) fn engine() -> Engine {
    let clip = json!({"format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
        {"node": "Head", "property": "translation", "interpolation": "linear",
            "times": [0.0, 1.0], "values": [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]}]});
    let clip = rot_scene::Clip::decode(&serde_json::to_vec(&clip).unwrap()).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips([("nod".to_owned(), Arc::new(clip))].into());
    engine
}

pub(super) const ONE: [f32; 3] = [1.0; 3];

/// `objects` beside the script that hands them out.
pub(super) fn scene(mut objects: Vec<Json>) -> ComponentScene {
    objects.insert(0, node("game", None, 0.0, ONE, &[]));
    let mut scene = read("misuse", objects);
    script(&mut scene, "game", "boss", BOSS);
    scene
}

pub(super) fn at(object: &str, x: f32) -> SyncPose {
    SyncPose {
        object: object.into(),
        translation: [x, 0.0, 0.0],
        rotation: NO_TURN,
        velocity: None,
    }
}

pub(super) fn anim(object: &str, speed: f64) -> AnimPose {
    AnimPose {
        object: object.into(),
        state: 0,
        time: 0.1,
        layer_time: 0.0,
        speed,
        blend: None,
        params: Vec::new(),
        triggers: Vec::new(),
        full: true,
    }
}

/// Runs both until `done`, with a third game that only listens.
fn until(what: &str, duel: &mut Duel, other: &mut NetDriver, done: impl Fn(&Duel) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(duel) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        other.poll();
        duel.run(1);
    }
}

/// An honest game and the driver of a changed one, in a session.
pub(super) struct Duel {
    pub(super) port: u16,
    pub(super) honest: Game,
    pub(super) changed: NetDriver,
    /// The changed game's tick, which its updates carry.
    pub(super) tick: u64,
    /// The honest game's warnings and errors so far.
    pub(super) console: Vec<String>,
}

impl Duel {
    /// The honest game hosts, and gives the changed player `objects`.
    pub(super) fn host(scene: &ComponentScene, objects: &[&str]) -> Self {
        Self::host_on(engine(), scene, objects)
    }

    pub(super) fn host_on(engine: Engine, scene: &ComponentScene, objects: &[&str]) -> Self {
        let (mut honest, port) = hosting_on(engine, scene, NetDriver::default());
        let mut changed = super::message_tests::join(port);
        meet(&mut honest, &mut changed);
        for object in objects {
            honest.order(json!({"op": "owner", "id": object, "peer": 2}));
        }
        honest.step();
        let mut duel = Self {
            port,
            honest,
            changed,
            tick: 0,
            console: Vec::new(),
        };
        duel.run(2);
        duel
    }

    /// The honest game joins one whose host is changed.
    pub(super) fn join(scene: &ComponentScene) -> Self {
        Self::join_on(engine(), scene)
    }

    pub(super) fn join_on(engine: Engine, scene: &ComponentScene) -> Self {
        let mut changed = NetDriver::default();
        changed.apply(vec![NetCommand::Host {
            address: "127.0.0.1".into(),
            port: 0,
        }]);
        changed.poll();
        let port = changed.local_port().unwrap();
        let prefabs = scene.runtime_prefabs.keys().cloned().collect();
        changed.apply(vec![NetCommand::Prefabs(Arc::new(prefabs))]);
        let mut honest = Game::on(engine, scene, super::message_tests::join(port));
        meet(&mut honest, &mut changed);
        Self {
            port,
            honest,
            changed,
            tick: 0,
            console: Vec::new(),
        }
    }

    pub(super) fn send(&mut self, commands: Vec<NetCommand>) {
        self.changed.apply(commands);
    }

    /// Sends poses until the honest game has had one of them.
    pub(super) fn poses(&mut self, objects: &[SyncPose]) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            assert!(Instant::now() < deadline, "no pose arrived");
            self.tick += 1;
            self.send(vec![NetCommand::Sync {
                tick: self.tick,
                objects: objects.to_vec(),
            }]);
            self.run(1);
            let heard = self.honest.events.iter().any(
                |event| matches!(event, NetEvent::Sync { tick, .. } if *tick <= self.tick && *tick > 0),
            );
            if heard {
                return;
            }
        }
    }

    /// Ticks the honest game, which must not fail.
    pub(super) fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.changed.poll();
            if let Err(error) = self.honest.try_step(&ActionFrame::default()) {
                panic!("the honest game ended: {}", error.message);
            }
            self.console.extend(self.honest.take_logs());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn x(&self, id: &str) -> f32 {
        self.honest.x(id)
    }

    pub(super) fn told(&self, what: &str) -> usize {
        self.console
            .iter()
            .filter(|line| line.contains(what))
            .count()
    }
}

fn meet(honest: &mut Game, changed: &mut NetDriver) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while honest.runtime.net_stats().peers == 0 {
        assert!(Instant::now() < deadline, "the games never met");
        changed.poll();
        honest.step();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_parent_at_the_end_of_the_world_takes_nothing_below_it_out() {
    let lamp = json!({"type": "light", "color": [1, 1, 1], "intensity": 1, "kind": {"type": "point", "range": 5}});
    for below in [cube(), lamp] {
        let scene = scene(vec![
            node("cart", None, 1.0, ONE, &[sync()]),
            node("load", Some("cart"), 5.0, ONE, &[below]),
        ]);
        let mut duel = Duel::host(&scene, &["cart"]);
        duel.poses(&[at("cart", 2.0)]);
        duel.run(20);
        assert_eq!(duel.x("cart"), 2.0);
        duel.poses(&[at("cart", 9_999.0)]);
        duel.run(20);
        assert_eq!(duel.x("cart"), 2.0, "it stays where it was");
        // And goes on from there with the next pose that stands.
        duel.poses(&[at("cart", 3.0)]);
        duel.run(20);
        assert_eq!(duel.x("cart"), 3.0);
    }
}

#[test]
fn a_turned_ball_below_an_uneven_parent_is_left_out() {
    let scene = scene(vec![
        node("cart", None, 1.0, [1.0, 2.0, 1.0], &[]),
        node(
            "ball",
            Some("cart"),
            5.0,
            [2.0, 1.0, 2.0],
            &[sync(), ball()],
        ),
    ]);
    let mut duel = Duel::host(&scene, &["ball"]);
    let turned = SyncPose {
        rotation: [0.0, 0.0, 0.5f32.sqrt(), 0.5f32.sqrt()],
        ..at("ball", 6.0)
    };
    duel.poses(&[turned]);
    duel.run(20);
    assert_eq!(duel.x("ball"), 5.0);
}

#[test]
fn a_ball_that_would_be_squashed_on_the_way_goes_there_at_once() {
    // Square to its parent the ball is round; half way round it is not.
    let scene = scene(vec![
        node("cart", None, 1.0, [2.0, 1.0, 1.0], &[]),
        node(
            "ball",
            Some("cart"),
            1.0,
            [1.0, 2.0, 2.0],
            &[sync(), ball()],
        ),
    ]);
    let mut duel = Duel::host(&scene, &["ball"]);
    duel.poses(&[at("ball", 1.0)]);
    duel.run(10);
    let turned = SyncPose {
        rotation: [0.0, 0.0, 1.0, 0.0],
        ..at("ball", 3.0)
    };
    duel.poses(&[turned]);
    duel.run(20);
    assert_eq!(duel.x("ball"), 3.0);
}

#[test]
fn poses_that_are_fine_alone_and_not_together_are_left_out() {
    let scene = scene(vec![
        node("cart", None, 1.0, ONE, &[sync()]),
        node("load", Some("cart"), 5.0, ONE, &[sync(), cube()]),
    ]);
    // Both in one update.
    let mut duel = Duel::host(&scene, &["cart", "load"]);
    duel.poses(&[at("cart", 6_000.0), at("load", 6_000.0)]);
    duel.run(20);
    // From two games, each of which has done nothing wrong by itself.
    let mut duel = Duel::host(&scene, &["cart"]);
    let mut other = super::message_tests::join(duel.port);
    until("the other joins", &mut duel, &mut other, |duel| {
        duel.honest.runtime.net_stats().peers == 2
    });
    duel.honest
        .order(json!({"op": "owner", "id": "load", "peer": 3}));
    duel.poses(&[at("cart", 6_000.0)]);
    duel.run(20);
    let deadline = Instant::now() + Duration::from_secs(60);
    for tick in 1.. {
        assert!(Instant::now() < deadline, "the load's pose never came");
        other.apply(vec![NetCommand::Sync {
            tick,
            objects: vec![at("load", 6_000.0)],
        }]);
        other.poll();
        duel.run(1);
        let mut events = duel.honest.events.iter();
        if events.any(|event| matches!(event, NetEvent::Sync { from: 3, .. })) {
            break;
        }
    }
    duel.run(20);
    assert_eq!((duel.x("cart"), duel.x("load")), (6_000.0, 5.0));
}

#[test]
fn a_pose_that_stood_until_its_parent_moved_does_not_end_the_tick() {
    let scene = scene(vec![
        node("cart", None, 1.0, ONE, &[]),
        node("load", Some("cart"), 5.0, ONE, &[sync(), cube()]),
    ]);
    let mut duel = Duel::host(&scene, &["load"]);
    duel.poses(&[at("load", 9_500.0)]);
    duel.run(20);
    assert_eq!(duel.x("load"), 9_500.0);
    // The host's own script moves the cart, as it may.
    duel.honest
        .order(json!({"op": "place", "id": "cart", "x": 1_000.0}));
    duel.run(20);
    assert_eq!((duel.x("cart"), duel.x("load")), (1_000.0, 5.0));
    duel.poses(&[at("load", 7.0)]);
    duel.run(20);
    assert_eq!(duel.x("load"), 7.0);
    // The same after the player who put it there has left.
    duel.honest
        .order(json!({"op": "place", "id": "cart", "x": 1.0}));
    duel.poses(&[at("load", 9_600.0)]);
    duel.run(20);
    duel.send(vec![NetCommand::Leave]);
    duel.run(40);
    assert_eq!(duel.honest.runtime.net_stats().peers, 0);
    duel.honest
        .order(json!({"op": "place", "id": "cart", "x": 1_000.0}));
    duel.run(20);
    assert_eq!(duel.x("cart"), 1_000.0);
}

/// The host has the crate back where a player left it, and nobody moves it.
/// It must not hold the cart it is on for good.
#[test]
fn a_child_left_at_the_end_of_the_world_makes_way_for_its_parent() {
    let scene = scene(vec![
        node("cart", None, 0.0, ONE, &[sync()]),
        node("load", Some("cart"), 5.0, ONE, &[sync(), cube()]),
    ]);
    let mut duel = Duel::host(&scene, &["cart", "load"]);
    duel.poses(&[at("load", 9_999.0)]);
    duel.run(20);
    assert_eq!(duel.x("load"), 9_999.0);
    duel.honest
        .order(json!({"op": "owner", "id": "load", "peer": 1}));
    // Two seconds later it counts as left there.
    duel.run(140);
    assert_eq!(duel.x("load"), 9_999.0);
    duel.poses(&[at("cart", 3.0)]);
    duel.run(20);
    assert_eq!((duel.x("cart"), duel.x("load")), (3.0, 5.0));
}

#[test]
fn a_pose_an_object_is_shown_at_is_checked_too() {
    let hidden = json!({"type": "net_sync", "send_to": "near", "near_distance": 5.0});
    let scene = scene(vec![
        node("cart", None, 1.0, ONE, &[hidden]),
        node("load", Some("cart"), 5.0, ONE, &[cube()]),
    ]);
    let mut duel = Duel::join(&scene);
    let show = |x: f32| NetCommand::Show {
        peer: 2,
        shown: vec![Shown {
            from: 1,
            tick: 5,
            pose: at("cart", x),
            anim: None,
        }],
    };
    duel.send(vec![NetCommand::Hide {
        peer: 2,
        objects: vec!["cart".into()],
    }]);
    duel.run(10);
    duel.send(vec![show(9_999.0)]);
    duel.run(20);
    assert_eq!(duel.x("cart"), 1.0);
}

#[test]
fn an_animator_sent_at_any_speed_does_not_end_the_tick() {
    let animator = json!({"type": "animator",
        "binding": {"clip": "nod", "looping": true, "targets": {"Head": "head"}},
        "state_machine": {"entry_state": "nod", "states": [
            {"name": "nod", "clip": "nod", "events": [{"name": "bob", "time": 0.5}]}]}});
    let synced = json!({"type": "net_sync", "sync_animator": true});
    let scene = scene(vec![
        node("hero", None, 1.0, ONE, &[synced, animator]),
        node("head", Some("hero"), 1.0, ONE, &[cube()]),
    ]);
    let mut duel = Duel::host(&scene, &["hero"]);
    duel.send(vec![NetCommand::Anim {
        tick: 1,
        objects: vec![AnimPose {
            time: 1.0e9,
            ..anim("hero", 1.0e9)
        }],
    }]);
    duel.run(60);
    // The host has it back and sends it on: its clock still runs past what
    // another game may be sent, which would end the session there.
    duel.honest
        .order(json!({"op": "owner", "id": "hero", "peer": 1}));
    duel.run(200);
    assert_eq!(duel.honest.runtime.net_stats().peers, 1);
    duel.send(vec![NetCommand::Leave]);
    duel.run(60);
    assert_eq!(duel.honest.runtime.net_stats().peers, 0);
}

/// Its Root Motion takes it up a unit a second, and on past the end of the
/// world once the player who left it there has gone.
#[test]
fn an_animator_left_at_the_end_of_the_world_stops_there() {
    let animator = json!({"type": "animator",
        "binding": {"clip": "nod", "looping": true, "targets": {"Head": "head"}},
        "root_motion": {"node": "Head", "include_height": true},
        "state_machine": {"entry_state": "nod", "states": [{"name": "nod", "clip": "nod"}]}});
    let scene = scene(vec![
        node("hero", None, 1.0, ONE, &[sync(), animator]),
        node("head", Some("hero"), 1.0, ONE, &[]),
    ]);
    let mut duel = Duel::host(&scene, &["hero"]);
    duel.poses(&[SyncPose {
        translation: [0.0, 9_999.8, 0.0],
        ..at("hero", 0.0)
    }]);
    duel.run(20);
    duel.send(vec![NetCommand::Leave]);
    duel.run(120);
    assert_eq!(duel.honest.runtime.net_stats().peers, 0);
    let height = duel.honest.runtime.object_translation("hero").unwrap()[1];
    assert!((9_999.8..=10_000.0).contains(&height), "{height}");
}

/// Hidden, an object has no controller. It gets it back at the end of the
/// tick it is shown in, which its Root Motion must wait for.
#[test]
fn an_animator_handed_over_as_it_is_shown_moves_from_the_next_tick() {
    let animator = json!({"type": "animator",
        "binding": {"clip": "nod", "looping": true, "targets": {"Head": "head"}},
        "root_motion": {"node": "Head", "include_height": true},
        "state_machine": {"entry_state": "nod", "states": [{"name": "nod", "clip": "nod"}]}});
    let controller = json!({"type": "character_controller", "radius": 0.3, "height": 1.0});
    let near = json!({"type": "net_sync", "send_to": "near", "near_distance": 5.0});
    let scene = scene(vec![
        node("hero", None, 1.0, ONE, &[near, animator, controller]),
        node("head", Some("hero"), 1.0, ONE, &[]),
        node("rock", None, 90.0, ONE, &[cube()]),
    ]);
    let mut duel = Duel::join(&scene);
    duel.send(vec![NetCommand::Hide {
        peer: 2,
        objects: vec!["hero".into()],
    }]);
    duel.run(20);
    duel.send(vec![
        NetCommand::Owner {
            object: "hero".into(),
            peer: 2,
        },
        NetCommand::Show {
            peer: 2,
            shown: vec![Shown {
                from: 1,
                tick: 5,
                pose: at("hero", 2.0),
                anim: None,
            }],
        },
    ]);
    duel.run(40);
    let place = duel.honest.runtime.object_translation("hero").unwrap();
    assert!(place[0] == 2.0 && place[1] > 0.1, "{place:?}");
}

#[test]
fn a_spawn_that_cannot_stand_is_left_out() {
    let mut scene = scene(vec![node("sun", None, 0.0, ONE, &[])]);
    let thing = read(
        "thing",
        vec![node("thing", None, 0.0, ONE, &[sync(), ball()])],
    );
    let crate_ = read(
        "crate",
        vec![
            node("crate", None, 0.0, ONE, &[sync()]),
            node("lid", Some("crate"), 5.0, ONE, &[cube()]),
        ],
    );
    for (id, prefab) in [("thing", thing), ("crate", crate_)] {
        let prefab = RuntimePrefab::new(id, prefab).unwrap();
        scene.runtime_prefabs.insert(id.into(), prefab);
    }
    let mut duel = Duel::host(&scene, &[]);
    let spawn = |number: u64, asset: &str, x: f32, scale: [f32; 3]| NetCommand::Spawn {
        object: rot_behavior::net::net_object_id(2, number),
        asset: asset.into(),
        pose: Transform {
            translation: [x, 0.0, 0.0],
            scale,
            ..Transform::default()
        },
    };
    duel.send(vec![
        spawn(1, "thing", 1.0, [1.0, 2.0, 1.0]),
        spawn(2, "crate", 9_999.0, ONE),
        spawn(3, "thing", 1.0, [2.0; 3]),
        spawn(4, "crate", 7.0, ONE),
    ]);
    duel.run(40);
    let has = |number| {
        let id = rot_behavior::net::net_object_id(2, number);
        duel.honest.runtime.object_translation(&id).is_some()
    };
    assert_eq!([1, 2, 3, 4].map(has), [false, false, true, true]);
}

/// The objects a peer spawns are numbered again when one goes. A pose for a
/// later one, come in the same tick, is still for that one.
#[test]
fn a_pose_that_comes_as_another_object_goes_finds_its_own() {
    let mut scene = scene(vec![node("sun", None, 0.0, ONE, &[])]);
    let animator = json!({"type": "animator",
        "binding": {"clip": "nod", "looping": true, "targets": {"Head": "head"}},
        "state_machine": {"entry_state": "nod", "states": [{"name": "nod", "clip": "nod"}]}});
    let synced = json!({"type": "net_sync", "interpolate": false, "sync_animator": true});
    let thing = read(
        "thing",
        vec![
            node("thing", None, 0.0, ONE, &[synced, animator]),
            node("head", Some("thing"), 0.0, ONE, &[]),
        ],
    );
    let prefab = RuntimePrefab::new("thing", thing).unwrap();
    scene.runtime_prefabs.insert("thing".into(), prefab);
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let id = |number| rot_behavior::net::net_object_id(2, number);
    let mut inbox = vec![
        NetEvent::Status {
            status: NetStatus::Hosting,
            id: Some(1),
            error: None,
        },
        NetEvent::PeerJoined(2),
    ];
    inbox.extend((1..=3).map(|number| NetEvent::Spawn {
        from: 2,
        object: id(number),
        asset: "thing".into(),
        pose: Transform::default(),
    }));
    let last = vec![
        NetEvent::Despawn {
            from: 2,
            object: id(1),
        },
        NetEvent::Sync {
            from: 2,
            tick: 9,
            objects: vec![at(&id(3), 6.0)],
        },
        NetEvent::Anim {
            from: 2,
            tick: 9,
            objects: vec![anim(&id(3), 1.0)],
        },
    ];
    for events in [inbox, vec![], last, vec![], vec![]] {
        runtime.set_net_inbox(events);
        engine.step(&mut runtime).unwrap();
    }
    let x = |number| Some(runtime.object_translation(&id(number))?[0]);
    assert_eq!([1, 2, 3].map(x), [None, Some(0.0), Some(6.0)]);
}

/// It rests where its object is, not where it flew: a push from there
/// moves the object at once.
#[test]
fn a_body_that_left_the_world_can_be_pushed_back_in() {
    let body = json!({"type": "rigid_body", "body_type": "dynamic", "gravity_scale": 0.0});
    let scene = scene(vec![node("ball", None, 1.0, ONE, &[sync(), ball(), body])]);
    let mut duel = Duel::host(&scene, &["ball"]);
    let fast = SyncPose {
        velocity: Some(([10_000.0, 0.0, 0.0], [0.0; 3])),
        ..at("ball", 9_990.0)
    };
    duel.poses(&[fast]);
    duel.run(10);
    duel.send(vec![NetCommand::Leave]);
    let deadline = Instant::now() + Duration::from_secs(60);
    while duel.told("ball: stopped at the end of the world") == 0 {
        assert!(Instant::now() < deadline, "it never left");
        duel.run(1);
    }
    duel.run(60);
    let left = duel.x("ball");
    duel.honest
        .order(json!({"op": "push", "id": "ball", "x": -60.0}));
    duel.run(12);
    let moved = left - duel.x("ball");
    assert!((5.0..15.0).contains(&moved), "it moved {moved} from {left}");
}

/// Other games may move the members of a Target Group. Where their middle
/// would take what is on the group out of the world, it stays.
#[test]
fn a_target_group_follows_its_members_only_where_all_of_it_can_be() {
    let group = json!({"type": "target_group", "members": [{"object": "cart"}]});
    let scene = scene(vec![
        node("cart", None, 1.0, ONE, &[sync()]),
        node("middle", None, 0.0, ONE, &[group]),
        node("post", Some("middle"), 5.0, ONE, &[cube()]),
    ]);
    let mut duel = Duel::host(&scene, &["cart"]);
    duel.poses(&[at("cart", 50.0)]);
    duel.run(20);
    assert_eq!(duel.x("middle"), 50.0);
    duel.poses(&[at("cart", 9_998.0)]);
    duel.run(20);
    assert_eq!(duel.x("cart"), 9_998.0);
    assert!(duel.x("middle") < 9_995.0, "{}", duel.x("middle"));
    duel.poses(&[at("cart", 60.0)]);
    duel.run(20);
    assert_eq!(duel.x("middle"), 60.0);
}

#[test]
fn a_body_handed_back_at_full_speed_stays_in_the_world() {
    let body = json!({"type": "rigid_body", "body_type": "dynamic"});
    let scene = scene(vec![node("ball", None, 1.0, ONE, &[sync(), ball(), body])]);
    let mut duel = Duel::host(&scene, &["ball"]);
    let fast = SyncPose {
        velocity: Some(([10_000.0, 0.0, 0.0], [0.0; 3])),
        ..at("ball", 9_990.0)
    };
    duel.poses(&[fast]);
    duel.run(10);
    // The changed player leaves, and the ball is the host's again.
    duel.send(vec![NetCommand::Leave]);
    duel.run(120);
    assert!(duel.x("ball").abs() <= 10_000.0);
}

/// Scripts that trip over what a player sends: a number where a table was
/// meant, and a loop as long as the player asked for.
const TRIPS: &str = r#"return {
  on_start = function(_, _, h)
    h.on("net:trip", function(e) local _ = e.data.a.b end)
    h.on("net:long", function(e) for _ = 1, e.data do end end)
    h.on("net_value", function(e) local _ = e.value.a.b end)
  end,
  on_net_message = function(_, _, m) local _ = m.data.a.b end,
  on_update = function(pose) pose.translation[2] = pose.translation[2] + 0.001 end,
}"#;

/// An honest host whose script trips, and which plays on or not.
fn tripping(plays_on: bool) -> Duel {
    let mut scene = scene(vec![node("hero", None, 1.0, ONE, &[sync()])]);
    script(&mut scene, "hero", "trips", TRIPS);
    let mut engine = engine();
    engine.set_play_on_after_peer_faults(plays_on);
    Duel::host_on(engine, &scene, &["hero"])
}

fn trips() -> Vec<(&'static str, NetCommand)> {
    let send = |name: &str, payload| NetCommand::Send {
        to: None,
        name: name.into(),
        payload,
    };
    vec![
        ("net:trip", send("trip", json!(1))),
        ("net:long", send("long", json!(1.0e12))),
        (
            "net_value",
            NetCommand::Value {
                object: "hero".into(),
                key: "hat".into(),
                value: json!(true),
            },
        ),
        (
            "hello",
            NetCommand::SendTo {
                object: "hero".into(),
                to: None,
                name: "hello".into(),
                payload: json!(1),
            },
        ),
    ]
}

#[test]
fn a_built_game_plays_on_when_its_script_trips_over_a_message() {
    let mut duel = tripping(true);
    for (name, command) in trips() {
        // Many times over, and the Console hears of each handler once.
        for _ in 0..5 {
            duel.send(vec![command.clone()]);
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        while duel.told(&format!("on {name}")) == 0 {
            assert!(Instant::now() < deadline, "{name} was never told");
            duel.run(1);
        }
        duel.run(20);
    }
    for (name, _) in trips() {
        let line = format!("A script failed on {name} from peer 2");
        assert_eq!(duel.told(&line), 1, "{:?}", duel.console);
    }
    assert_eq!(duel.told("A script failed"), 4);
    let object = |at: usize| duel.honest.runtime.object_translation("hero").unwrap()[at];
    assert!(object(1) > 0.05, "its own scripts ran on");
    // The session goes on too.
    duel.poses(&[at("hero", 4.0)]);
    duel.run(20);
    assert_eq!(duel.x("hero"), 4.0);
}

#[test]
fn play_in_the_editor_stops_where_a_script_trips_over_a_message() {
    for (name, command) in trips() {
        let mut duel = tripping(false);
        duel.send(vec![command]);
        let deadline = Instant::now() + Duration::from_secs(60);
        let error = loop {
            assert!(Instant::now() < deadline, "{name} did not stop Play");
            duel.changed.poll();
            if let Err(error) = duel.honest.try_step(&ActionFrame::default()) {
                break error.message.to_string();
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let why = if name == "net:long" {
            "budget"
        } else {
            "index"
        };
        assert!(error.contains(why), "{name}: {error}");
    }
}

/// A script's own fault ends the tick in a built game as it always did,
/// also while others play.
#[test]
fn a_fault_of_the_hosts_own_still_ends_the_tick() {
    let mut scene = scene(vec![
        node("cart", None, 1.0, ONE, &[]),
        node("load", Some("cart"), 5.0, ONE, &[cube()]),
        node("hero", None, 1.0, ONE, &[sync()]),
    ]);
    script(
        &mut scene,
        "hero",
        "own",
        r#"return { on_update = function(_, _, _, h)
            if h.net.owner(h.self) == 2 then h.find("cart").transform = nil end
        end }"#,
    );
    let ends = |scene: &ComponentScene, order: Json| {
        let mut engine = engine();
        engine.set_play_on_after_peer_faults(true);
        let mut duel = Duel::host_on(engine, scene, &[]);
        duel.honest.order(order);
        (0..20).any(|_| {
            duel.changed.poll();
            duel.honest.try_step(&ActionFrame::default()).is_err()
        })
    };
    assert!(ends(
        &scene,
        json!({"op": "owner", "id": "hero", "peer": 2})
    ));
    // Nothing a player sent put the cart there.
    assert!(ends(
        &scene,
        json!({"op": "place", "id": "cart", "x": 9_999.0})
    ));
    assert!(!ends(
        &scene,
        json!({"op": "place", "id": "cart", "x": 99.0})
    ));
}

/// A game that spawns an object gives it its values in the same tick, so
/// both often come together. One for an object that never appeared, or has
/// gone, has nobody to tell.
#[test]
fn a_value_that_comes_with_its_object_is_heard_and_one_without_is_not() {
    let mut scene = scene(vec![node("ear", None, 0.0, ONE, &[])]);
    let thing = read(
        "thing",
        vec![node("thing", None, 0.0, ONE, &[sync(), ball()])],
    );
    let prefab = RuntimePrefab::new("thing", thing).unwrap();
    scene.runtime_prefabs.insert("thing".into(), prefab);
    let ear = r#"return { on_start = function(_, _, h)
        h.on("net_value", function(e, h) h.log(e.object.id .. " heard " .. e.value) end)
    end }"#;
    script(&mut scene, "ear", "ear", ear);
    let mut duel = Duel::host(&scene, &[]);
    let id = |number| rot_behavior::net::net_object_id(2, number);
    let spawn = |number, scale| NetCommand::Spawn {
        object: id(number),
        asset: "thing".into(),
        pose: Transform {
            scale,
            ..Transform::default()
        },
    };
    let value = |number, value: i32| NetCommand::Value {
        object: id(number),
        key: "hat".into(),
        value: json!(value),
    };
    duel.send(vec![
        spawn(1, ONE),
        value(1, 5),
        spawn(2, [1.0, 2.0, 1.0]),
        value(2, 6),
    ]);
    duel.run(40);
    // Again, when the second has been left out for some time.
    duel.send(vec![value(2, 7), value(1, 8)]);
    duel.run(40);
    let heard: Vec<_> = duel
        .console
        .iter()
        .filter(|line| line.contains("heard"))
        .collect();
    assert_eq!(
        heard,
        [&format!("{} heard 5", id(1)), &format!("{} heard 8", id(1))]
    );
}

#[test]
fn a_player_is_named_once_for_each_kind_of_misuse() {
    let mut scene = scene(vec![
        node("cart", None, 1.0, ONE, &[sync()]),
        node("load", Some("cart"), 5.0, ONE, &[cube()]),
    ]);
    let thing = read(
        "thing",
        vec![node("thing", None, 0.0, ONE, &[sync(), ball()])],
    );
    let prefab = RuntimePrefab::new("thing", thing).unwrap();
    scene.runtime_prefabs.insert("thing".into(), prefab);
    let mut duel = Duel::host(&scene, &["cart"]);
    for number in 1..10 {
        duel.poses(&[at("cart", 9_999.0)]);
        duel.send(vec![NetCommand::Spawn {
            object: rot_behavior::net::net_object_id(2, number),
            asset: "thing".into(),
            pose: Transform {
                scale: [1.0, 2.0, 1.0],
                ..Transform::default()
            },
        }]);
        duel.run(5);
    }
    duel.run(40);
    assert_eq!(
        duel.told("Left out a pose of peer 2: cart cannot be there"),
        1
    );
    assert_eq!(duel.told("Left out a spawn of peer 2, prefab \"thing\""), 1);
    assert_eq!(duel.console.len(), 2, "{:?}", duel.console);
}

/// Poses that stand are followed to the bit, wherever the object is, and
/// one that does not costs the object no more than a lost update.
#[test]
fn an_object_goes_on_smoothly_after_a_pose_that_was_left_out() {
    let scene = scene(vec![
        node("cart", None, 0.0, ONE, &[sync()]),
        node("load", Some("cart"), 5.0, ONE, &[cube()]),
    ]);
    let track = |bad: bool| {
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        runtime.set_net_inbox(vec![
            NetEvent::Status {
                status: NetStatus::Connected,
                id: Some(2),
                error: None,
            },
            NetEvent::PeerJoined(1),
        ]);
        engine.step(&mut runtime).unwrap();
        let mut places = Vec::new();
        for tick in 1..=120u64 {
            // One update in three, as by the default send rate; the ones in
            // the middle are lost, or cannot be used.
            let lost = (50..60).contains(&tick);
            let x = if lost { 9_999.0 } else { tick as f32 * 0.1 };
            if tick % 3 == 0 && (bad || !lost) {
                runtime.set_net_inbox(vec![NetEvent::Sync {
                    from: 1,
                    tick,
                    objects: vec![at("cart", x)],
                }]);
            }
            engine.step(&mut runtime).unwrap();
            places.push(runtime.object_translation("cart").unwrap()[0]);
        }
        places
    };
    let (lost, refused) = (track(false), track(true));
    assert_eq!(lost, refused);
    let step = |places: &[f32]| {
        places
            .windows(2)
            .map(|two| two[1] - two[0])
            .fold(0.0, f32::max)
    };
    assert!(step(&refused) < 0.5, "it never snaps: {}", step(&refused));
    assert!(refused[119] > 11.0, "it does not stay behind");
}

/// Milliseconds a tick with 256 objects another game moves in every tick,
/// each alone or a cart with a load on it; without a session they rest.
fn tick_cost(loaded: bool, in_session: bool) -> (f64, f64) {
    let mut objects = Vec::new();
    for n in 0..256 {
        let id = format!("cart-{n}");
        let mut cart = node(&id, None, 0.0, ONE, &[sync(), cube()]);
        cart["transform"]["translation"] = json!([(n % 16) * 4, 0, (n / 16) * 4]);
        objects.push(cart);
        if loaded {
            let load = format!("load-{n}");
            objects.push(node(&load, Some(&id), 1.5, ONE, &[ball()]));
        }
    }
    let scene = scene(objects);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    if in_session {
        runtime.set_net_inbox(vec![
            NetEvent::Status {
                status: NetStatus::Connected,
                id: Some(2),
                error: None,
            },
            NetEvent::PeerJoined(1),
        ]);
    }
    let mut times = Vec::new();
    for tick in 1..=1200u64 {
        if in_session && tick > 1 {
            let poses = (0..256).map(|n| SyncPose {
                object: format!("cart-{n}"),
                translation: [
                    (n % 16) as f32 * 4.0 + (tick as f32 * 0.05).sin(),
                    0.0,
                    (n / 16) as f32 * 4.0,
                ],
                rotation: NO_TURN,
                velocity: None,
            });
            runtime.set_net_inbox(vec![NetEvent::Sync {
                from: 1,
                tick,
                objects: poses.collect(),
            }]);
        }
        let start = Instant::now();
        engine
            .step_with_input(&mut runtime, &ActionFrame::default())
            .unwrap();
        if tick > 200 {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        runtime.take_net_outbox();
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    (times[times.len() / 2], mean)
}

#[test]
#[ignore = "prints what a tick costs with 256 synced objects"]
fn tick_cost_with_256_synced_objects() {
    for (loaded, in_session) in [(false, false), (true, false), (false, true), (true, true)] {
        let (median, mean) = tick_cost(loaded, in_session);
        println!("loads {loaded}, session {in_session}: median {median:.3} ms, mean {mean:.3} ms");
    }
}
