//! `host.net.spawn` between runtimes on one thread: each tick, one game's
//! committed commands become the other's events, as the driver would
//! deliver them.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, Geometry, RuntimePrefab,
};
use rot_scene::net_sync::NetSync;
use rot_scene::{PropertyValue, Transform};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::net::{NetCommand, NetEvent, NetStatus, MAX_SPAWNED, MAX_SPAWNS_PER_TICK};
use crate::{Engine, Limits, Runtime};

/// Acts on `net:do` messages the test injects.
const GAME: &str = r#"
local ball
local function pose(x)
  return {translation = {x or 0, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}}
end
return {
  properties = { ball = "prefab" },
  on_start = function(_, props, h)
    ball = props.ball
    h.on("net:do", function(e, h)
      local op = e.data.op
      if op == "spawn" then
        h.net.spawn(ball, pose(e.data.x))
      elseif op == "many" then
        for _ = 1, e.data.n do h.net.spawn(ball, pose()) end
      elseif op == "destroy" then
        h.destroy(h.find(e.data.id))
        h.log("destroyed")
      elseif op == "owner" then
        h.net.set_owner(h.find(e.data.id), e.data.peer)
      elseif op == "fail" then
        h.net.spawn(ball, pose())
        error("this tick fails")
      end
    end)
  end,
}"#;

/// Moves the ball one unit along X each tick while this game controls it.
const MOVER: &str = r#"return {
  on_update = function(transform, _, _, h)
    if h.net.status() ~= "offline" and h.net.is_owner(h.self) then
      transform.translation[1] = transform.translation[1] + 1
    end
  end,
}"#;

/// The ball prefab: a root and a child with a mesh; `synced` adds Net Sync
/// and MOVER to the root.
fn ball(synced: bool) -> RuntimePrefab {
    let mut prefab = empty_component_scene("ball");
    prefab.objects.extend([
        simple_object("ball", None),
        simple_object("ball-mesh", Some("ball")),
    ]);
    prefab.objects[1].components.push(ComponentInstance {
        id: "mesh".into(),
        enabled: true,
        kind: Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [1.0; 4],
            material: None,
            lod_levels: Vec::new(),
            cross_fade: false,
            shapes: Default::default(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    });
    if synced {
        prefab.objects[0].components.push(ComponentInstance {
            id: "ball-sync".into(),
            enabled: true,
            kind: Component::NetSync(NetSync::default()),
        });
        attach_file_script(
            &mut prefab,
            "ball",
            "ball-mover",
            "mover",
            "Assets/mover.lua",
            MOVER,
            BTreeMap::new(),
        );
    }
    RuntimePrefab::new("ball", prefab).unwrap()
}

fn scene(synced: bool) -> ComponentScene {
    let mut scene = empty_component_scene("spawn");
    scene.objects.push(simple_object("game", None));
    attach_file_script(
        &mut scene,
        "game",
        "game-script",
        "game",
        "Assets/game.lua",
        GAME,
        BTreeMap::from([("ball".into(), PropertyValue::PrefabRef(Some("ball".into())))]),
    );
    scene.runtime_prefabs.insert("ball".into(), ball(synced));
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    ComponentScene::read_json(bytes.as_slice()).unwrap()
}

pub(crate) struct Game {
    pub(crate) engine: Engine,
    pub(crate) runtime: Runtime,
    pub(crate) id: u32,
    pub(crate) inbox: Vec<NetEvent>,
}

impl Game {
    pub(crate) fn new(scene: &ComponentScene, id: u32) -> Self {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime = engine.reset_component(scene, 0).unwrap();
        Self {
            engine,
            runtime,
            id,
            inbox: Vec::new(),
        }
    }

    pub(crate) fn connect(&mut self, peers: &[u32]) {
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

    /// Queues an instruction for GAME.
    pub(crate) fn order(&mut self, data: serde_json::Value) {
        self.inbox.push(NetEvent::Message {
            from: 1,
            name: "do".into(),
            payload: data,
        });
    }

    pub(crate) fn try_step(&mut self) -> Result<Vec<NetCommand>, crate::Diagnostic> {
        self.runtime.set_net_inbox(std::mem::take(&mut self.inbox));
        self.engine.step(&mut self.runtime)?;
        Ok(self.runtime.take_net_outbox())
    }

    pub(crate) fn step(&mut self) -> Vec<NetCommand> {
        self.try_step().unwrap()
    }

    /// Every object and component ID, sorted.
    fn ids(&self) -> Vec<String> {
        let scene = self.runtime.component_scene().unwrap();
        let mut ids: Vec<String> = scene
            .objects
            .iter()
            .flat_map(|object| {
                std::iter::once(object.id.clone())
                    .chain(object.components.iter().map(|c| c.id.clone()))
            })
            .collect();
        ids.sort();
        ids
    }

    pub(crate) fn has(&self, id: &str) -> bool {
        self.runtime.object_translation(id).is_some()
    }

    fn x(&self, id: &str) -> f32 {
        self.runtime.object_translation(id).unwrap()[0]
    }

    pub(crate) fn logs(&self) -> Vec<String> {
        self.runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    }
}

/// What `from`'s committed commands become at a peer.
pub(crate) fn deliver(from: u32, commands: &[NetCommand]) -> Vec<NetEvent> {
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
            NetCommand::Spawn {
                object,
                asset,
                pose,
            } => Some(NetEvent::Spawn {
                from,
                object: object.clone(),
                asset: asset.clone(),
                pose: pose.clone(),
            }),
            NetCommand::Despawn { object } => Some(NetEvent::Despawn {
                from,
                object: object.clone(),
            }),
            NetCommand::Value { object, key, value } => Some(NetEvent::Value {
                from,
                object: object.clone(),
                key: key.clone(),
                value: value.clone(),
            }),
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

fn session(synced: bool) -> (Game, Game) {
    let scene = scene(synced);
    let mut host = Game::new(&scene, 1);
    let mut client = Game::new(&scene, 2);
    host.connect(&[2]);
    client.connect(&[1]);
    tick(&mut host, &mut client);
    (host, client)
}

fn spawns(commands: &[NetCommand]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| match command {
            NetCommand::Spawn { object, .. } => Some(object.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_spawn_has_the_same_ids_everywhere_and_only_its_controller_or_the_host_removes_it() {
    let (mut host, mut client) = session(false);
    let authored = host.ids();
    host.order(json!({"op": "spawn", "x": 3}));
    client.order(json!({"op": "spawn", "x": -2}));
    let (sent, back) = tick(&mut host, &mut client);
    assert_eq!(spawns(&sent), ["rot-net-1-1"]);
    assert_eq!(spawns(&back), ["rot-net-2-1"]);
    tick(&mut host, &mut client);
    // The root, its child and the child's mesh have one ID in both games.
    assert_eq!(host.ids(), client.ids());
    assert_eq!(host.ids().len(), authored.len() + 6);
    assert_eq!(client.x("rot-net-1-1"), 3.0);
    assert_eq!(host.x("rot-net-2-1"), -2.0);

    // The host removes anything, everywhere.
    host.order(json!({"op": "destroy", "id": "rot-net-2-1"}));
    tick(&mut host, &mut client);
    tick(&mut host, &mut client);
    assert!(!host.has("rot-net-2-1") && !client.has("rot-net-2-1"));

    // Handed to the client, the host's object is the client's to remove.
    host.order(json!({"op": "spawn", "x": 5}));
    host.order(json!({"op": "owner", "id": "rot-net-1-1", "peer": 2}));
    tick(&mut host, &mut client);
    client.order(json!({"op": "destroy", "id": "rot-net-1-1"}));
    tick(&mut host, &mut client);
    assert_eq!(client.logs(), ["destroyed"]);
    tick(&mut host, &mut client);
    assert!(!host.has("rot-net-1-1") && !client.has("rot-net-1-1"));
    assert_eq!(host.ids(), client.ids());
    assert_eq!(client.x("rot-net-1-2"), 5.0);

    // The client cannot remove the host's other object: its tick fails,
    // naming who controls it, and sends nothing.
    client.order(json!({"op": "destroy", "id": "rot-net-1-2"}));
    let error = client.try_step().unwrap_err();
    assert!(
        error
            .message
            .contains("peer 1 controls this network object"),
        "{error:?}"
    );
    assert!(client.runtime.take_net_outbox().is_empty());
    assert!(client.has("rot-net-1-2"));
}

#[test]
fn a_failed_tick_spawns_and_sends_nothing_and_keeps_its_events() {
    let (mut host, mut client) = session(false);
    host.order(json!({"op": "fail"}));
    assert!(host.try_step().is_err());
    assert!(host.runtime.take_net_outbox().is_empty());
    assert!(!host.has("rot-net-1-1"));
    // Neither the spawn counter nor the table moved.
    let state = host.runtime.scene_flow.net.state();
    assert_eq!(state.next_spawn, 0);
    assert!(state.spawned.is_empty());
    assert!(host.ids().iter().all(|id| !id.starts_with("rot-net")));

    // A client whose tick fails as a spawn arrives creates nothing and
    // keeps the spawn for its next tick.
    let spawn = NetEvent::Spawn {
        from: 1,
        object: "rot-net-1-1".into(),
        asset: "ball".into(),
        pose: Transform::default(),
    };
    client.inbox.push(spawn.clone());
    client.order(json!({"op": "fail"}));
    assert!(client.try_step().is_err());
    assert!(!client.has("rot-net-1-1"));
    assert!(client.runtime.take_net_outbox().is_empty());
    assert!(client.runtime.scene_flow.net.state().spawned.is_empty());
    let view = client.runtime.scene_flow.net.view();
    assert!(view.events.contains(&spawn));
    assert_eq!(view.spawns.len(), 1);
}

#[test]
fn a_spawned_prefab_with_net_sync_moves_in_the_other_game() {
    let (mut host, mut client) = session(true);
    client.order(json!({"op": "spawn", "x": 0}));
    tick(&mut host, &mut client);
    tick(&mut host, &mut client);
    assert!(host.has("rot-net-2-1"));
    let start = host.x("rot-net-2-1");
    for _ in 0..30 {
        tick(&mut host, &mut client);
    }
    // The client controls it and moves it; the host follows, a little
    // behind, and its own copy of the script leaves it alone.
    let owner = client.x("rot-net-2-1");
    let copy = host.x("rot-net-2-1");
    assert!(owner >= 30.0, "{owner}");
    assert!(
        copy > start + 15.0 && copy < owner,
        "{start} {copy} {owner}"
    );
    assert_eq!(
        host.runtime.net_owners().unwrap().get("rot-net-2-1"),
        Some(&(2, false))
    );
}

#[test]
fn spawns_a_game_cannot_take_are_ignored_with_one_warning_each() {
    let (mut host, mut client) = session(false);
    let pose = |scale: f32| Transform {
        scale: [scale; 3],
        ..Transform::default()
    };
    let spawn = |from: u32, object: &str, asset: &str, scale: f32| NetEvent::Spawn {
        from,
        object: object.into(),
        asset: asset.into(),
        pose: pose(scale),
    };
    let forged = vec![
        spawn(1, "rot-net-3-1", "ball", 1.0),
        spawn(1, "rot-net-1-1", "rocket", 1.0),
        spawn(1, "rot-net-1-2", "ball", 0.0),
        spawn(2, "rot-net-2-9", "ball", 1.0),
        spawn(1, "rot-net-1-3", "ball", 1.0),
        spawn(1, "rot-net-1-3", "ball", 1.0),
        NetEvent::Despawn {
            from: 3,
            object: "rot-net-1-3".into(),
        },
    ];
    client.inbox.extend(forged.clone());
    client.step();
    let created: Vec<_> = client
        .ids()
        .into_iter()
        .filter(|id| id.starts_with("rot-net"))
        .collect();
    assert_eq!(created, ["rot-net-1-3"]);
    let logs = client.logs();
    assert_eq!(logs.len(), 6, "{logs:?}");
    assert!(logs.iter().any(|log| log.contains("\"rocket\"")));
    // The same again only repeats what is already known.
    client.inbox.extend(forged);
    client.step();
    assert!(client.logs().is_empty(), "{:?}", client.logs());
    // The host is unaffected.
    assert!(!host
        .step()
        .iter()
        .any(|c| matches!(c, NetCommand::Spawn { .. })));
}

#[test]
fn spawns_are_limited_per_tick_and_per_session() {
    let scene = scene(false);
    let mut host = Game::new(&scene, 1);
    host.connect(&[]);
    host.step();
    for _ in 0..MAX_SPAWNED / MAX_SPAWNS_PER_TICK {
        host.order(json!({"op": "many", "n": MAX_SPAWNS_PER_TICK}));
        assert_eq!(spawns(&host.step()).len(), MAX_SPAWNS_PER_TICK);
    }
    let last = format!("rot-net-1-{MAX_SPAWNED}");
    assert!(host.has(&last));
    host.order(json!({"op": "many", "n": 1}));
    let error = host.try_step().unwrap_err();
    assert!(error.message.contains("at most 1024 objects"), "{error:?}");
    assert!(host.runtime.take_net_outbox().is_empty());

    let mut host = Game::new(&scene, 1);
    host.connect(&[]);
    host.step();
    host.order(json!({"op": "many", "n": MAX_SPAWNS_PER_TICK + 1}));
    let error = host.try_step().unwrap_err();
    assert!(
        error.message.contains("at most 64 objects a tick"),
        "{error:?}"
    );
    assert!(host.runtime.take_net_outbox().is_empty());
    assert!(!host.has("rot-net-1-1"));
}

#[test]
fn a_session_ending_removes_its_objects_and_ids_are_never_reused() {
    let scene = scene(false);
    let mut host = Game::new(&scene, 1);
    // Outside a session it is host.spawn.
    host.order(json!({"op": "spawn"}));
    assert!(spawns(&host.step()).is_empty());
    assert!(host.has("rot-prefab-1"));
    host.connect(&[2]);
    host.order(json!({"op": "spawn"}));
    host.step();
    assert!(host.has("rot-net-1-1"));
    host.inbox.extend([
        NetEvent::Spawn {
            from: 2,
            object: "rot-net-2-1".into(),
            asset: "ball".into(),
            pose: Transform::default(),
        },
        NetEvent::Status {
            status: NetStatus::Offline,
            id: None,
            error: None,
        },
    ]);
    host.step();
    assert!(!host.has("rot-net-1-1") && !host.has("rot-net-2-1"));
    assert!(host.has("rot-prefab-1"));
    host.connect(&[]);
    host.order(json!({"op": "spawn"}));
    assert_eq!(spawns(&host.step()), ["rot-net-1-2"]);
}

#[test]
fn a_pose_that_arrives_with_its_spawn_counts() {
    let (mut host, mut client) = session(true);
    host.order(json!({"op": "spawn"}));
    let mut events = Vec::new();
    // The ball moves one unit a tick; its poses wait for the same delivery.
    for _ in 0..6 {
        events.extend(deliver(1, &host.step()));
    }
    client.inbox.extend(events);
    client.step();
    for _ in 0..12 {
        client.step();
    }
    assert!(
        client.x("rot-net-1-1") >= 3.0,
        "{}",
        client.x("rot-net-1-1")
    );
}
