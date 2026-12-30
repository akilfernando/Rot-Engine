//! Net Sync between runtimes on one thread: each tick, one game's committed
//! commands become the other's events, as the driver would deliver them.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, RigidBodyType};
use rot_scene::net_sync::NetSync;
use rot_scene::{ColliderRole, ColliderShape, Transform};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent, NetStatus, SyncPose};
use crate::{Engine, Limits, Runtime};

/// Moves its object one unit along X and turns it a little each tick while
/// this game owns it in a session.
const MOVER: &str = r#"return {
  on_update = function(transform, _, _, h)
    if h.net.status() ~= "offline" and h.net.is_owner(h.self) then
      transform.translation[1] = transform.translation[1] + 1
      transform.rotation[2] = transform.rotation[2] + 0.02
    end
  end,
}"#;

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

fn synced(id: &str, rate: u32, interpolate: bool) -> rot_scene::component_scene::ObjectNode {
    let mut object = simple_object(id, None);
    object.components.push(part(
        &format!("{id}-sync"),
        Component::NetSync(NetSync {
            send_rate: rate,
            interpolate,
            ..NetSync::default()
        }),
    ));
    object
}

/// A scene with a synced "mover"; `script` adds MOVER (or other code) to it.
fn scene(script: Option<&str>, interpolate: bool) -> ComponentScene {
    let mut scene = empty_component_scene("sync");
    scene.objects.push(synced("mover", 20, interpolate));
    if let Some(code) = script {
        attach_file_script(
            &mut scene,
            "mover",
            "mover-script",
            "mover",
            "Assets/mover.lua",
            code,
            BTreeMap::new(),
        );
    }
    scene
}

struct Game {
    engine: Engine,
    runtime: Runtime,
    id: u32,
    inbox: Vec<NetEvent>,
}

impl Game {
    fn new(scene: &ComponentScene, id: u32) -> Self {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime = engine.reset_component(scene, 0).unwrap();
        Self {
            engine,
            runtime,
            id,
            inbox: Vec::new(),
        }
    }

    fn connect(&mut self, peers: &[u32]) {
        self.inbox.push(NetEvent::Status {
            status: if self.id == 1 {
                NetStatus::Hosting
            } else {
                NetStatus::Connected
            },
            id: Some(self.id),
            error: None,
        });
        self.inbox
            .extend(peers.iter().map(|&peer| NetEvent::PeerJoined(peer)));
    }

    fn step(&mut self) -> Vec<NetCommand> {
        self.runtime.set_net_inbox(std::mem::take(&mut self.inbox));
        self.engine.step(&mut self.runtime).unwrap();
        self.runtime.take_net_outbox()
    }

    fn pose(&self, id: &str) -> Transform {
        let scene = self.runtime.component_scene().unwrap();
        let index = scene.objects.iter().position(|o| o.id == id).unwrap();
        self.runtime.component_transforms().unwrap()[index].clone()
    }

    fn x(&self, id: &str) -> f32 {
        self.pose(id).translation[0]
    }
}

/// What `from`'s committed commands become at a peer.
fn deliver(from: u32, commands: &[NetCommand]) -> Vec<NetEvent> {
    commands
        .iter()
        .filter_map(|command| match command {
            NetCommand::Sync { tick, objects } => Some(NetEvent::Sync {
                from,
                tick: *tick,
                objects: objects.clone(),
            }),
            NetCommand::Owner { object, peer } => Some(NetEvent::Owner {
                object: object.clone(),
                peer: *peer,
            }),
            _ => None,
        })
        .collect()
}

fn syncs(commands: &[NetCommand]) -> Vec<&[SyncPose]> {
    commands
        .iter()
        .filter_map(|command| match command {
            NetCommand::Sync { objects, .. } => Some(objects.as_slice()),
            _ => None,
        })
        .collect()
}

/// One tick of a host and a client: both step, then trade commands.
fn tick(host: &mut Game, client: &mut Game) -> (Vec<NetCommand>, Vec<NetCommand>) {
    let sent = host.step();
    let back = client.step();
    client.inbox.extend(deliver(1, &sent));
    host.inbox.extend(deliver(client.id, &back));
    (sent, back)
}

#[test]
fn the_owner_sends_at_its_rate_and_a_scriptless_receiver_smooths_between_sends() {
    let mut host = Game::new(&scene(Some(MOVER), true), 1);
    // The receiver has no script at all.
    let mut client = Game::new(&scene(None, true), 2);
    host.connect(&[2]);
    client.connect(&[1]);
    let mut sent_at = Vec::new();
    for _ in 0..40 {
        let (sent, back) = tick(&mut host, &mut client);
        if !syncs(&sent).is_empty() {
            sent_at.push(host.runtime.tick());
        }
        assert!(back.is_empty(), "the client owns nothing: {back:?}");
        let now = client.runtime.tick();
        // Sent at host tick n (x = n), it arrives at client tick n + 1 and
        // shows two send intervals (6 ticks) later: x trails by 7 ticks.
        if now >= 14 {
            let x = client.x("mover");
            assert!((x - (now as f32 - 7.0)).abs() < 1e-4, "tick {now}: {x}");
            let turn = client.pose("mover").rotation[1];
            assert!(
                (turn - (now as f32 - 7.0) * 0.02).abs() < 1e-4,
                "tick {now}: {turn}"
            );
        }
    }
    // A peer joined on tick 1, then 20 a second is every third tick.
    assert_eq!(sent_at[..5], [1, 4, 7, 10, 13]);
    assert!(sent_at.windows(2).all(|w| w[1] - w[0] == 3), "{sent_at:?}");
}

#[test]
fn a_still_owner_resends_once_a_second_and_snapping_shows_the_newest_pose() {
    let mut host = Game::new(&scene(None, false), 1);
    let mut client = Game::new(&scene(None, false), 2);
    host.connect(&[2]);
    client.connect(&[1]);
    let mut sent_at = Vec::new();
    for _ in 0..130 {
        let (sent, _) = tick(&mut host, &mut client);
        if !syncs(&sent).is_empty() {
            sent_at.push(host.runtime.tick());
        }
    }
    assert_eq!(sent_at, [1, 61, 121]);

    // Interpolate off: the newest pose shows at once.
    let mut host = Game::new(&scene(Some(MOVER), false), 1);
    let mut client = Game::new(&scene(None, false), 2);
    host.connect(&[2]);
    client.connect(&[1]);
    for _ in 0..12 {
        tick(&mut host, &mut client);
    }
    // Host tick 10 sent x = 10; it arrived at client tick 11 and shows at 12.
    assert_eq!(client.x("mover"), 10.0);
}

#[test]
fn poses_from_a_peer_that_does_not_own_the_object_are_ignored() {
    let mut host = Game::new(&scene(None, true), 1);
    let mut client = Game::new(&scene(None, true), 2);
    host.connect(&[2, 3]);
    client.connect(&[1, 3]);
    tick(&mut host, &mut client);
    let forged = NetEvent::Sync {
        from: 3,
        tick: 99,
        objects: vec![SyncPose {
            object: "mover".into(),
            translation: [50.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            velocity: None,
        }],
    };
    // Unknown objects are ignored without error.
    let stranger = NetEvent::Sync {
        from: 1,
        tick: 99,
        objects: vec![SyncPose {
            object: "nobody".into(),
            translation: [5.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            velocity: None,
        }],
    };
    client.inbox.extend([forged.clone(), stranger]);
    host.inbox.push(forged);
    for _ in 0..5 {
        tick(&mut host, &mut client);
    }
    assert_eq!(client.x("mover"), 0.0);
    assert_eq!(host.x("mover"), 0.0);
}

const GIVER: &str = r#"return {
  on_update = function(transform, _, _, h)
    if h.net.status() == "hosting" and h.frame() == 3 then
      assert(h.net.owner(h.self) == 1 and h.net.is_owner(h.self))
      h.net.set_owner(h.self, 2)
    end
    if h.net.status() ~= "offline" and h.net.is_owner(h.self) then
      transform.translation[1] = transform.translation[1] + 1
    end
    h.log(tostring(h.net.owner(h.self)))
  end,
}"#;

#[test]
fn ownership_moves_to_a_peer_and_returns_to_the_host_when_it_leaves() {
    let mut host = Game::new(&scene(Some(GIVER), true), 1);
    let mut client = Game::new(&scene(Some(MOVER), true), 2);
    host.connect(&[2]);
    client.connect(&[1]);
    let mut owner_changes = Vec::new();
    for _ in 0..30 {
        let (sent, _) = tick(&mut host, &mut client);
        owner_changes.extend(
            sent.iter()
                .filter(|command| matches!(command, NetCommand::Owner { .. }))
                .cloned(),
        );
    }
    assert_eq!(
        owner_changes,
        [NetCommand::Owner {
            object: "mover".into(),
            peer: 2
        }]
    );
    // The host moved it for three ticks; the client moves it from there
    // and the host follows, trailing.
    let (host_x, client_x) = (host.x("mover"), client.x("mover"));
    assert!(client_x > 20.0, "{client_x}");
    assert!(host_x > 10.0 && host_x < client_x, "{host_x} {client_x}");
    assert_eq!(host.runtime.script_logs().last().unwrap().message, "2");

    // The client leaves: the host owns the object again and moves it.
    host.inbox.push(NetEvent::PeerLeft(2));
    host.step();
    let held = host.x("mover");
    assert_eq!(host.runtime.script_logs().last().unwrap().message, "1");
    host.step();
    assert_eq!(host.x("mover"), held + 1.0);
}

#[test]
fn a_late_joiner_receives_the_owner_table_and_every_pose() {
    let mut scene = scene(None, true);
    scene.objects.push(synced("crate", 5, true));
    scene.objects[0].transform.translation = [3.0, 0.0, 0.0];
    let mut host_scene = scene.clone();
    attach_file_script(
        &mut host_scene,
        "crate",
        "crate-script",
        "giver",
        "Assets/giver.lua",
        r#"return { on_update = function(_, _, _, h)
          if h.net.status() == "hosting" and h.frame() == 2 then h.net.set_owner(h.self, 2) end
        end }"#,
        BTreeMap::new(),
    );
    let mut host = Game::new(&host_scene, 1);
    host.connect(&[2]);
    for _ in 0..11 {
        host.step();
    }
    host.inbox.push(NetEvent::PeerJoined(3));
    let sent = host.step();
    assert!(sent.contains(&NetCommand::Owner {
        object: "crate".into(),
        peer: 2
    }));
    let poses = syncs(&sent);
    assert_eq!(poses.len(), 1);
    assert_eq!(poses[0].len(), 1, "only the host's own objects");
    assert_eq!(poses[0][0].object, "mover");
    assert_eq!(poses[0][0].translation, [3.0, 0.0, 0.0]);

    let mut late = Game::new(&scene, 3);
    late.connect(&[1, 2]);
    late.inbox.extend(deliver(1, &sent));
    late.step();
    late.step();
    assert_eq!(late.x("mover"), 3.0);
}

#[test]
fn kinematic_bodies_and_character_controllers_follow() {
    let mut scene = empty_component_scene("bodies");
    let mut body = synced("body", 60, false);
    body.components.extend([
        part(
            "body-collider",
            Component::Collider {
                role: ColliderRole::Blocker,
                offset: [0.0; 3],
                shape: ColliderShape::Box {
                    half_extents: [0.5; 3],
                },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        ),
        part(
            "body-rb",
            Component::RigidBody {
                body_type: RigidBodyType::Kinematic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        ),
    ]);
    let mut walker = synced("walker", 60, false);
    walker.transform.translation = [0.0, 0.0, 4.0];
    walker.components.push(part(
        "walker-cc",
        Component::CharacterController {
            radius: 0.4,
            height: 1.8,
            offset: [0.0, 0.9, 0.0],
            slope_limit_degrees: 45.0,
            step_height: 0.35,
            skin_width: 0.02,
            snap_to_ground: 0.2,
        },
    ));
    scene.objects.extend([body, walker]);
    let mut owner_scene = scene.clone();
    for id in ["body", "walker"] {
        attach_file_script(
            &mut owner_scene,
            id,
            &format!("{id}-script"),
            "mover",
            "Assets/mover.lua",
            MOVER,
            BTreeMap::new(),
        );
    }
    let mut host = Game::new(&owner_scene, 1);
    let mut client = Game::new(&scene, 2);
    host.connect(&[2]);
    client.connect(&[1]);
    for _ in 0..20 {
        tick(&mut host, &mut client);
    }
    for id in ["body", "walker"] {
        let (sent, shown) = (host.x(id), client.x(id));
        assert!(sent >= 19.0, "{id} {sent}");
        // Sent at the host's previous tick, shown on arrival.
        assert!((shown - (sent - 1.0)).abs() < 1e-3, "{id} {shown} {sent}");
    }
}

/// `Object:add_component` stays in the game that ran it, on a Net Sync
/// object too: the pose still follows, and a body added in both games is
/// the owner's to move.
#[test]
fn an_added_component_is_local_and_the_object_still_follows() {
    let add = |kind: &str| {
        format!(
            r#"return {{ on_update = function(_, _, _, h)
  if h.frame() == 3 then h.self:add_component("{kind}") end
end }}"#
        )
    };
    let build = |kind: &str| scene(Some(&add(kind)), false);
    let holds = |game: &Game| {
        let scene = game.runtime.component_scene().unwrap();
        scene.objects[0]
            .components
            .iter()
            .filter(|component| crate::is_added_component(&component.id))
            .count()
    };
    // Both games' movers fall once the host's own body is added.
    let mut host = Game::new(&build("RigidBody"), 1);
    let mut plain = Game::new(&scene(None, false), 2);
    host.connect(&[2]);
    plain.connect(&[1]);
    for _ in 0..60 {
        tick(&mut host, &mut plain);
    }
    assert_eq!((holds(&host), holds(&plain)), (1, 0));
    let y = |game: &Game| game.pose("mover").translation[1];
    assert!(y(&host) < -2.0, "{}", y(&host));
    assert!(
        (y(&plain) - y(&host)).abs() < 1.0,
        "{} {}",
        y(&plain),
        y(&host)
    );

    let mut host = Game::new(&build("RigidBody"), 1);
    let mut both = Game::new(&build("RigidBody"), 2);
    host.connect(&[2]);
    both.connect(&[1]);
    for _ in 0..60 {
        tick(&mut host, &mut both);
    }
    assert_eq!((holds(&host), holds(&both)), (1, 1));
    assert!(
        (y(&both) - y(&host)).abs() < 1.0,
        "{} {}",
        y(&both),
        y(&host)
    );
}

#[test]
fn offline_nothing_is_staged_and_the_scene_stays_static() {
    let mut game = Game::new(&scene(None, true), 1);
    for _ in 0..30 {
        assert!(game.step().is_empty());
    }
    assert_eq!(game.x("mover"), 0.0);
    // Hosting alone: still nothing to send.
    game.inbox.push(NetEvent::Status {
        status: NetStatus::Hosting,
        id: Some(1),
        error: None,
    });
    for _ in 0..30 {
        assert!(game.step().is_empty());
    }
    let world = game.runtime.component_world.as_ref().unwrap();
    assert!(world.is_static());
}

#[test]
fn set_owner_is_for_the_host_and_its_net_sync_objects() {
    let run = |id: u32, call: &str| {
        let code = format!("return {{ on_update = function(_, _, _, h) {call} end }}");
        let mut scene = scene(Some(&code), true);
        scene.objects.push(simple_object("plain", None));
        let mut game = Game::new(&scene, id);
        game.connect(&[if id == 1 { 2 } else { 1 }]);
        game.runtime.set_net_inbox(std::mem::take(&mut game.inbox));
        let result = game.engine.step(&mut game.runtime);
        (
            result.map_err(|error| format!("{error:?}")),
            game.runtime.take_net_outbox(),
        )
    };
    let (ok, outbox) = run(1, "h.net.set_owner(h.self, 2)");
    ok.unwrap();
    assert!(outbox.contains(&NetCommand::Owner {
        object: "mover".into(),
        peer: 2
    }));
    for (id, call, expected) in [
        (2, "h.net.set_owner(h.self, 2)", "only the host"),
        (1, "h.net.set_owner(h.find('plain'), 2)", "Net Sync"),
        (1, "h.net.set_owner(h.self, 7)", "not in the session"),
        (1, "h.net.set_owner(h.self, 0)", "peer id"),
        (1, "h.net.set_owner('mover', 2)", "Object"),
        (1, "h.net.owner(nil)", "Object"),
    ] {
        let (result, outbox) = run(id, call);
        let error = result.unwrap_err();
        assert!(error.contains(expected), "{call}: {error}");
        assert!(outbox.is_empty(), "{call}");
    }
    let (ok, _) = run(
        2,
        "assert(h.net.owner(h.self) == 1 and not h.net.is_owner(h.self)) \
         assert(h.net.owner(h.find('plain')) == nil and h.net.is_owner(h.find('plain')))",
    );
    ok.unwrap();
}

#[test]
fn a_failed_tick_keeps_its_net_events_for_the_next() {
    let failing = r#"return {
      on_start = function(_, _, h)
        h.on("net_peer_joined", function(e, h) h.log("joined " .. e.peer) end)
      end,
      on_update = function(_, _, _, h)
        if h.frame() == 1 then error("fail this tick") end
      end,
    }"#;
    let mut game = Game::new(&scene(Some(failing), true), 2);
    game.connect(&[1]);
    game.runtime.set_net_inbox(std::mem::take(&mut game.inbox));
    assert!(game.engine.step(&mut game.runtime).is_err());
    // Nothing was consumed: the events wait for a tick that commits, and
    // the next poll is added after them.
    game.runtime.set_net_inbox(vec![NetEvent::PeerJoined(3)]);
    let view = game.runtime.scene_flow.net.view();
    assert_eq!(view.events.len(), 3);
    assert_eq!(view.state.status, NetStatus::Connected);
    assert_eq!(view.state.peers, [1, 3]);
    assert!(game.runtime.take_net_outbox().is_empty());
}

/// A Dynamic ball with Net Sync over a floor, and with `crate` a local
/// Dynamic box in its path.
fn ball_scene(rate: u32, interpolate: bool, with_crate: bool) -> ComponentScene {
    let collider = |id: &str, shape: ColliderShape| {
        part(
            id,
            Component::Collider {
                role: ColliderRole::Blocker,
                offset: [0.0; 3],
                shape,
                friction: 0.0,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        )
    };
    let body = |id: &str| {
        part(
            id,
            Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.0,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        )
    };
    let mut scene = empty_component_scene("ball");
    let mut floor = simple_object("floor", None);
    floor.transform.translation = [0.0, -0.5, 0.0];
    floor.components.push(collider(
        "floor-collider",
        ColliderShape::Box {
            half_extents: [50.0, 0.5, 50.0],
        },
    ));
    let mut ball = synced("ball", rate, interpolate);
    ball.transform.translation = [0.0, 4.0, 0.0];
    ball.components.extend([
        collider("ball-collider", ColliderShape::Sphere { radius: 0.5 }),
        body("ball-rb"),
    ]);
    scene.objects.extend([floor, ball]);
    if with_crate {
        let mut crate_box = simple_object("crate", None);
        crate_box.transform.translation = [3.0, 0.5, 0.0];
        crate_box.components.extend([
            collider(
                "crate-collider",
                ColliderShape::Box {
                    half_extents: [0.5; 3],
                },
            ),
            body("crate-rb"),
        ]);
        scene.objects.push(crate_box);
    }
    scene
}

/// The ball rolls along the floor without gravity, from the origin.
fn rolling(mut scene: ComponentScene) -> ComponentScene {
    scene.gravity = Some([0.0; 3]);
    scene.objects[1].transform.translation = [0.0, 0.5, 0.0];
    scene
}

fn with_script(mut scene: ComponentScene, object: &str, code: &str) -> ComponentScene {
    attach_file_script(
        &mut scene,
        object,
        &format!("{object}-script"),
        object,
        &format!("Assets/{object}.lua"),
        code,
        BTreeMap::new(),
    );
    scene
}

/// Throws the ball along +X at 6 units a second on the second frame, and
/// with `HAND` replaced by `true` gives it to peer 2 on frame 30.
const THROWER: &str = r#"return {
  on_update = function(_, _, _, h)
    if h.frame() == 2 then h.self:component("RigidBody"):set_velocity({6, 0, 0}) end
    if HAND and h.frame() == 30 then h.net.set_owner(h.self, 2) end
  end,
}"#;

impl Game {
    fn driven(&self, component: &str) -> bool {
        let world = self.runtime.component_world.as_ref().unwrap();
        world
            .physics
            .as_ref()
            .unwrap()
            .borrow()
            .is_driven(component)
    }

    fn velocity(&self, component: &str) -> [f32; 3] {
        let world = self.runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        physics.component_velocities(component).unwrap().0
    }

    fn y(&self, id: &str) -> f32 {
        self.pose(id).translation[1]
    }
}

#[test]
fn a_dynamic_ball_lands_at_the_same_height_in_every_game() {
    // The client's script reports whether its copy is simulated and tries
    // to push it, which is ignored with one warning.
    let client_code = r#"return {
      on_update = function(_, _, _, h)
        local rb = h.self:component("RigidBody")
        h.log("simulated " .. tostring(rb.simulated))
        if h.net.status() ~= "offline" then rb:add_impulse({0, 20, 0}) end
      end,
    }"#;
    let mut host = Game::new(&ball_scene(20, false, false), 1);
    let mut client = Game::new(
        &with_script(ball_scene(20, false, false), "ball", client_code),
        2,
    );
    host.connect(&[2]);
    client.connect(&[1]);
    let mut ignored = 0;
    let mut sent_velocity = false;
    for _ in 0..150 {
        let before = client.y("ball");
        let arrived = client
            .inbox
            .iter()
            .any(|event| matches!(event, NetEvent::Sync { .. }));
        let (sent, _) = tick(&mut host, &mut client);
        sent_velocity |= syncs(&sent)
            .iter()
            .flat_map(|poses| poses.iter())
            .any(|pose| pose.velocity.is_some_and(|(linear, _)| linear[1] < -1.0));
        // Between poses gravity does not move the client's copy.
        if !arrived {
            assert_eq!(client.y("ball"), before, "tick {}", client.runtime.tick());
        }
        ignored += client
            .runtime
            .script_logs()
            .iter()
            .filter(|log| log.message.contains("another game controls it"))
            .count();
    }
    let logs = client.runtime.script_logs();
    assert!(
        logs.iter().any(|log| log.message == "simulated false"),
        "{logs:?}"
    );
    assert!(sent_velocity, "the host sends the falling ball's velocity");
    assert_eq!(ignored, 1, "one warning for the ignored writes");
    assert!(client.driven("ball-rb") && !host.driven("ball-rb"));
    let (landed, shown) = (host.y("ball"), client.y("ball"));
    assert!(
        (landed - 0.5).abs() < 0.02,
        "the host's ball rests: {landed}"
    );
    assert!((shown - landed).abs() < 1e-3, "{shown} {landed}");

    // A late joiner gets every pose and shows the ball where it rests.
    host.inbox.push(NetEvent::PeerJoined(3));
    let sent = host.step();
    let mut late = Game::new(&ball_scene(20, false, false), 3);
    late.connect(&[1, 2]);
    late.inbox.extend(deliver(1, &sent));
    for _ in 0..30 {
        late.step();
    }
    assert!(late.driven("ball-rb"));
    assert!((late.y("ball") - landed).abs() < 1e-3, "{}", late.y("ball"));
}

#[test]
fn a_remote_ball_pushes_a_local_box() {
    let host_scene = with_script(
        rolling(ball_scene(30, true, false)),
        "ball",
        &THROWER.replace("HAND and", "false and"),
    );
    // Only the client has the crate; it is not synced.
    let mut host = Game::new(&host_scene, 1);
    let mut client = Game::new(&rolling(ball_scene(30, true, true)), 2);
    host.connect(&[2]);
    client.connect(&[1]);
    for _ in 0..60 {
        tick(&mut host, &mut client);
    }
    assert!(host.x("ball") > 5.0, "{}", host.x("ball"));
    assert!(client.driven("ball-rb") && !client.driven("crate-rb"));
    let pushed = client.x("crate");
    assert!(
        pushed > 3.5,
        "the remote ball pushed the local crate: {pushed}"
    );
}

#[test]
fn a_handed_over_ball_keeps_moving_at_the_received_velocity() {
    let host_scene = with_script(
        rolling(ball_scene(30, true, false)),
        "ball",
        &THROWER.replace("HAND and", "true and"),
    );
    let mut host = Game::new(&host_scene, 1);
    let mut client = Game::new(&rolling(ball_scene(30, true, false)), 2);
    host.connect(&[2]);
    client.connect(&[1]);
    let mut handed_at = None;
    for _ in 0..90 {
        let (_, back) = tick(&mut host, &mut client);
        if handed_at.is_none() && !client.driven("ball-rb") {
            handed_at = Some((client.runtime.tick(), client.x("ball")));
            let velocity = client.velocity("ball-rb");
            assert!(
                (velocity[0] - 6.0).abs() < 0.05 && velocity[1].abs() < 0.05,
                "the ball keeps the received velocity: {velocity:?}"
            );
        }
        if handed_at.is_some() {
            // The client sends the velocity of the ball it now simulates.
            for pose in syncs(&back).iter().flat_map(|poses| poses.iter()) {
                let (linear, _) = pose.velocity.expect("a Dynamic body's velocity");
                assert!((linear[0] - 6.0).abs() < 0.05, "{linear:?}");
            }
        }
    }
    let (at, x) = handed_at.expect("the client controls the ball");
    assert!(host.driven("ball-rb"), "the host's copy is driven now");
    let elapsed = (client.runtime.tick() - at) as f32 / 60.0;
    let moved = client.x("ball") - x;
    assert!(
        (moved - 6.0 * elapsed).abs() < 0.05,
        "{moved} in {elapsed}s"
    );
    // The host shows the client's ball, trailing it.
    let (shown, simulated) = (host.x("ball"), client.x("ball"));
    assert!(
        shown < simulated && simulated - shown < 1.0,
        "{shown} {simulated}"
    );
}

#[test]
#[ignore = "release performance benchmark: a host and a client with 100 Net Sync movers"]
fn bench_100_net_sync() {
    let mut scene = empty_component_scene("sync");
    for index in 0..100 {
        let id = format!("mover-{index:03}");
        scene.objects.push(synced(&id, 20, true));
        attach_file_script(
            &mut scene,
            &id,
            &format!("{id}-script"),
            "mover",
            "Assets/mover.lua",
            MOVER,
            BTreeMap::new(),
        );
    }
    let mut host = Game::new(&scene, 1);
    let mut client = Game::new(&scene, 2);
    host.connect(&[2]);
    client.connect(&[1]);
    for _ in 0..30 {
        tick(&mut host, &mut client);
    }
    let mut samples = Vec::with_capacity(600);
    for _ in 0..600 {
        let start = std::time::Instant::now();
        tick(&mut host, &mut client);
        samples.push(start.elapsed().as_secs_f64() * 1_000.0);
    }
    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    let p99 = samples[samples.len() * 99 / 100];
    println!(
        "net sync bench: host + client tick with 100 synced movers median {median:.3} ms, p99 {p99:.3} ms"
    );
    assert!(client.x("mover-099") > 600.0, "the client follows");
}
