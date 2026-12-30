//! Whole games in a session on one thread: each has an engine, the scene
//! below and a driver, joined over loopback. Hosts listen on 127.0.0.1
//! port 0; nothing announces or searches.
use super::*;
use rot_behavior::{Engine, Limits, Runtime};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, RuntimePrefab, ScriptFile, ScriptMovement,
};
use rot_scene::input::ActionFrame;
use rot_scene::{BehaviorBinding, BindingTarget, PropertyValue};
use serde_json::json;

/// Acts on `net:do` messages a test puts in its game's inbox.
const GAME: &str = r#"
local ball
local ops = {
  place = function(h, e)
    h.find(e.id):set_transform({translation = {e.x, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}})
  end,
  enable = function(h, e) h.find(e.id):set_enabled(e.on) end,
  owner = function(h, e) h.net.set_owner(h.find(e.id), e.peer) end,
  visible = function(h, e) h.net.set_visible(h.find(e.id), e.peer, e.on) end,
  value = function(h, e) h.net.set_value(h.find(e.id), "hp", e.hp) end,
  spawn = function(h, e)
    h.net.spawn(ball, {translation = {e.x, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1}})
  end,
  destroy = function(h, e) h.destroy(h.find(e.id)) end,
  tell = function(h, e) h.net.send_to(h.find(e.id), "hit") end,
  ask = function(h, e)
    local o = h.find(e.id)
    h.log("asked " .. e.id .. " " .. tostring(o.enabled) .. " " .. tostring(h.net.value(o, "hp")))
  end,
  ray = function(h, e)
    h.log("ray " .. tostring(h.raycast({e.x, 5, 0}, {0, -1, 0}, 10) ~= nil))
  end,
}
return {
  properties = { ball = "prefab" },
  on_start = function(_, props, h)
    ball = props.ball
    h.on("net:do", function(e, h) ops[e.data.op](h, e.data) end)
  end,
}"#;

/// On every shared object: says when it switches and what it is sent.
const WATCH: &str = r#"return {
  on_enable = function(_, _, h) h.log("on " .. h.self.id) end,
  on_disable = function(_, _, h) h.log("off " .. h.self.id) end,
  on_net_message = function(_, _, m, h) h.log("got " .. m.name .. " " .. h.self.id) end,
}"#;

fn object(id: &str, x: f32, net_sync: Json) -> Json {
    let mut sync = json!({"id": format!("{id}-sync"), "enabled": true, "type": "net_sync"});
    let fields = sync.as_object_mut().unwrap();
    fields.extend(net_sync.as_object().unwrap().clone());
    json!({
        "id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": [x, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": [sync, {
            "id": format!("{id}-collider"), "enabled": true, "type": "collider", "role": "blocker",
            "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]},
        }],
    })
}

pub(super) fn read(id: &str, objects: Vec<Json>) -> ComponentScene {
    let scene = json!({
        "format": "rot-scene", "format_version": 23, "scene": {"id": id, "objects": objects},
    });
    ComponentScene::read_json(serde_json::to_vec(&scene).unwrap().as_slice()).unwrap()
}

pub(super) fn script(scene: &mut ComponentScene, object: &str, source: &str, code: &str) {
    let file = ScriptFile {
        asset_id: format!("asset-{source}"),
        path: format!("Assets/{source}.lua"),
        text: code.into(),
    };
    scene.script_files.insert(source.into(), file);
    let properties = match source {
        "game" => BTreeMap::from([("ball".into(), PropertyValue::PrefabRef(Some("ball".into())))]),
        _ => BTreeMap::new(),
    };
    let node = scene.objects.iter_mut().find(|node| node.id == object);
    node.unwrap().components.push(ComponentInstance {
        id: format!("{object}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(object.into()),
                source_id: source.into(),
                enabled: true,
                properties,
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

/// Two heroes to hand out at 0 and 100, a crate sent within 10 units at 30,
/// a secret for its owner only, and a ball prefab sent within 10 units.
/// `near` off sends everything to everyone.
pub(super) fn scene(near: bool) -> ComponentScene {
    let to = |send_to: Json| if near { send_to } else { json!({}) };
    let near = to(json!({"send_to": "near", "near_distance": 10.0}));
    let mut scene = read(
        "session",
        vec![
            json!({
                "id": "game", "name": "game", "enabled": true, "parent": null,
                "transform": {"translation": [0.0, 0.0, 50.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
                "components": [],
            }),
            object("hero-a", 0.0, json!({})),
            object("hero-b", 100.0, json!({})),
            object("crate", 30.0, near.clone()),
            object("secret", 0.0, to(json!({"send_to": "owner_only"}))),
        ],
    );
    script(&mut scene, "game", "game", GAME);
    script(&mut scene, "crate", "watch", WATCH);
    let mut ball = read("ball", vec![object("ball", 0.0, near)]);
    script(&mut ball, "ball", "watch", WATCH);
    let ball = RuntimePrefab::new("ball", ball).unwrap();
    scene.runtime_prefabs.insert("ball".into(), ball);
    scene
}

pub(super) struct Game {
    engine: Engine,
    pub(super) runtime: Runtime,
    pub(super) driver: NetDriver,
    orders: Vec<NetEvent>,
    /// What the last tick was handed and sent.
    pub(super) events: Vec<NetEvent>,
    pub(super) sent: Vec<NetCommand>,
    logs: Vec<String>,
}

impl Game {
    pub(super) fn new(scene: &ComponentScene, driver: NetDriver) -> Self {
        Self::on(Engine::new(Limits::default()).unwrap(), scene, driver)
    }

    pub(super) fn on(mut engine: Engine, scene: &ComponentScene, driver: NetDriver) -> Self {
        let runtime = engine.reset_component(scene, 0).unwrap();
        Self {
            engine,
            runtime,
            driver,
            orders: Vec::new(),
            events: Vec::new(),
            sent: Vec::new(),
            logs: Vec::new(),
        }
    }

    /// Puts the scene the host chose in place of this one.
    pub(super) fn start_again(&mut self, scene: &ComponentScene) {
        let session = self.runtime.net_scene_session_for(scene.id.clone());
        let next = self
            .engine
            .reset_component_with_session(scene, 0, false, session);
        self.runtime = next.unwrap();
        self.driver.scene_ready();
    }

    pub(super) fn order(&mut self, data: Json) {
        self.orders.push(NetEvent::Message {
            from: 9,
            name: "do".into(),
            payload: data,
        });
    }

    /// Events for the next tick, after what the driver brings.
    pub(super) fn hear(&mut self, events: Vec<NetEvent>) {
        self.orders.extend(events);
    }

    pub(super) fn step(&mut self) {
        self.step_with(&ActionFrame::default());
    }

    /// Whether this game controls the object in its session.
    pub(super) fn plays(&self, id: &str) -> bool {
        let owners = self.runtime.net_owners().unwrap_or_default();
        owners.get(id).is_some_and(|(_, own)| *own) && self.runtime.net_stats().role() == "client"
    }

    pub(super) fn path(&self) -> Option<&'static str> {
        self.runtime.net_stats().path
    }

    pub(super) fn step_with(&mut self, input: &ActionFrame) {
        self.try_step(input).unwrap();
    }

    /// The tick's error, after which Play or the built game would end.
    pub(super) fn try_step(&mut self, input: &ActionFrame) -> Result<(), rot_behavior::Diagnostic> {
        let mut events = self.driver.poll();
        events.append(&mut self.orders);
        self.runtime.set_net_inbox(events.clone());
        self.events = events;
        self.engine.step_with_input(&mut self.runtime, input)?;
        self.logs.extend(
            self.runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message),
        );
        self.sent = self.runtime.take_net_outbox();
        self.driver.apply(self.sent.clone());
        Ok(())
    }

    /// Whether the object is here and switched on.
    fn shows(&self, id: &str) -> bool {
        let scene = self.runtime.component_scene().unwrap();
        scene
            .objects
            .iter()
            .any(|object| object.id == id && object.enabled)
    }

    fn has(&self, id: &str) -> bool {
        self.runtime.object_translation(id).is_some()
    }

    pub(super) fn x(&self, id: &str) -> f32 {
        self.runtime.object_translation(id).unwrap()[0]
    }

    /// The script log so far, which is then forgotten.
    pub(super) fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }
}

/// Steps every game until `done`.
pub(super) fn until<const N: usize>(
    what: &str,
    mut games: [&mut Game; N],
    done: impl Fn(&[&mut Game; N]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(&games) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        for game in &mut games {
            game.step();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Steps until each game has heard `order`'s mark from every other, so that
/// everything sent before it has arrived.
fn settle<const N: usize>(mut games: [&mut Game; N]) {
    for _ in 0..3 {
        for game in &mut games {
            game.driver.apply(vec![NetCommand::Send {
                to: None,
                name: "mark".into(),
                payload: Json::Null,
            }]);
        }
        let mut heard = [0; N];
        let deadline = Instant::now() + Duration::from_secs(60);
        while heard.iter().any(|count| *count < N - 1) {
            assert!(Instant::now() < deadline, "a mark went missing");
            for (game, heard) in games.iter_mut().zip(&mut heard) {
                game.step();
                *heard += game
                    .events
                    .iter()
                    .filter(
                        |event| matches!(event, NetEvent::Message { name, .. } if name == "mark"),
                    )
                    .count();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// `count` crates 20 apart, all moving every tick, around a hero to hand
/// out; with `near`, each goes to games within 50.
pub(super) fn crowd_scene(count: usize, near: bool) -> ComponentScene {
    let to = if near {
        json!({"send_to": "near", "near_distance": 50.0})
    } else {
        json!({})
    };
    let mut objects = vec![json!({
        "id": "game", "name": "game", "enabled": true, "parent": null,
        "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": [],
    })];
    objects.push(object("hero", 250.0, json!({})));
    objects[1]["transform"]["translation"][2] = json!(200.0);
    for n in 0..count {
        let mut crate_ = object(&format!("crate-{n}"), (n % 25) as f32 * 20.0, to.clone());
        crate_["transform"]["translation"][2] = json!((n / 25) as f32 * 20.0);
        objects.push(crate_);
    }
    let mut scene = read("crowd", objects);
    let code = format!(
        r#"local crates, time = {{}}, 0
return {{
  on_start = function(_, _, h)
    for n = 0, {count} - 1 do
      local object = h.find("crate-" .. n)
      crates[n + 1] = {{object = object, x = object.transform.translation[1]}}
    end
    h.on("net:do", function(e, h) h.net.set_owner(h.find(e.data.id), e.data.peer) end)
  end,
  on_update = function(_, _, dt, h)
    if h.net.status() ~= "hosting" then return end
    time = time + dt
    for _, crate in ipairs(crates) do
      local pose = crate.object.transform
      pose.translation[1] = crate.x + math.sin(time)
      crate.object:set_transform(pose)
    end
  end,
}}"#
    );
    script(&mut scene, "game", "crowd", &code);
    scene
}

/// A game that hosts `scene` with `driver`.
pub(super) fn hosting(scene: &ComponentScene, driver: NetDriver) -> (Game, u16) {
    hosting_on(Engine::new(Limits::default()).unwrap(), scene, driver)
}

pub(super) fn hosting_on(
    engine: Engine,
    scene: &ComponentScene,
    mut driver: NetDriver,
) -> (Game, u16) {
    driver.apply(vec![NetCommand::Host {
        address: "127.0.0.1".into(),
        port: 0,
    }]);
    assert_eq!(driver.poll().len(), 1);
    let port = driver.local_port().unwrap();
    // The engine sends these along when a script hosts.
    let prefabs = scene.runtime_prefabs.keys().cloned().collect();
    driver.apply(vec![NetCommand::Prefabs(Arc::new(prefabs))]);
    let mut h = Game::on(engine, scene, driver);
    // The driver's first status went to the helper above.
    h.orders.push(NetEvent::Status {
        status: NetStatus::Hosting,
        id: Some(HOST_ID),
        error: None,
    });
    h.step();
    (h, port)
}

/// A host, and games 2 and 3 with heroes a and b.
fn session(near: bool) -> (Game, Game, Game, u16) {
    let scene = scene(near);
    let (mut h, port) = hosting(&scene, NetDriver::default());
    let mut a = Game::new(&scene, super::message_tests::join(port));
    until("a joins", [&mut h, &mut a], |[_, a]| {
        a.runtime.net_stats().peers == 1
    });
    let mut b = Game::new(&scene, super::message_tests::join(port));
    until("b joins", [&mut h, &mut a, &mut b], |[h, _, b]| {
        h.runtime.net_stats().peers == 2 && b.runtime.net_stats().peers == 2
    });
    h.order(json!({"op": "owner", "id": "hero-a", "peer": 2}));
    h.order(json!({"op": "owner", "id": "hero-b", "peer": 3}));
    settle([&mut h, &mut a, &mut b]);
    for game in [&mut h, &mut a, &mut b] {
        game.take_logs();
    }
    (h, a, b, port)
}

/// The poses, Animators, values and object messages about `id` in what a
/// game was handed last tick.
fn hears(game: &Game, id: &str) -> bool {
    game.events.iter().any(|event| match event {
        NetEvent::Sync { objects, .. } => objects.iter().any(|pose| pose.object == id),
        NetEvent::Value { object, .. } | NetEvent::ObjectMessage { object, .. } => object == id,
        _ => false,
    })
}

#[test]
fn near_shows_an_object_to_the_games_beside_it_with_a_margin() {
    let (mut h, mut a, mut b, _) = session(true);
    // Nobody is within 10 units of the crate at 30.
    assert!(h.shows("crate") && !a.shows("crate") && !b.shows("crate"));
    // It is no invisible wall either.
    for (game, hit) in [(&mut h, "ray true"), (&mut a, "ray false")] {
        game.order(json!({"op": "ray", "x": 30.0}));
        game.step();
        assert_eq!(game.take_logs(), [hit]);
    }
    // It moves and changes while a has it hidden: a hears none of it.
    h.order(json!({"op": "place", "id": "crate", "x": 40.0}));
    h.order(json!({"op": "value", "id": "crate", "hp": 7}));
    h.order(json!({"op": "tell", "id": "crate"}));
    for _ in 0..3 {
        settle([&mut h, &mut a, &mut b]);
        assert!(!hears(&a, "crate") && !hears(&b, "crate"));
    }
    assert_eq!(a.take_logs(), [""; 0]);
    // Coming near: whole, and where it is now from its first tick here.
    a.order(json!({"op": "place", "id": "hero-a", "x": 31.0}));
    until("the crate shows", [&mut h, &mut a, &mut b], |[_, a, _]| {
        a.shows("crate")
    });
    assert_eq!(a.x("crate"), 40.0);
    assert_eq!(a.take_logs(), ["on crate"]);
    a.order(json!({"op": "ask", "id": "crate"}));
    settle([&mut h, &mut a, &mut b]);
    assert_eq!(a.take_logs(), ["asked crate true 7"]);
    assert!(!b.shows("crate"), "only for the game beside it");
    // Messages reach it again.
    h.order(json!({"op": "tell", "id": "crate"}));
    settle([&mut h, &mut a, &mut b]);
    assert_eq!(a.take_logs(), ["got hit crate"]);
    assert_eq!(b.take_logs(), [""; 0]);
    // Within a tenth past the distance it stays; further out it goes.
    a.order(json!({"op": "place", "id": "hero-a", "x": 29.1}));
    until("the host moves a", [&mut h, &mut a, &mut b], |[h, ..]| {
        h.x("hero-a") < 29.2
    });
    for _ in 0..30 {
        settle([&mut h, &mut a, &mut b]);
        assert!(a.shows("crate"), "inside the margin");
    }
    a.order(json!({"op": "place", "id": "hero-a", "x": 28.5}));
    until("the crate hides", [&mut h, &mut a, &mut b], |[_, a, _]| {
        !a.shows("crate")
    });
    assert_eq!(a.take_logs(), ["off crate"]);
    // From outside, the margin does not count.
    a.order(json!({"op": "place", "id": "hero-a", "x": 29.1}));
    for _ in 0..30 {
        settle([&mut h, &mut a, &mut b]);
        assert!(!a.shows("crate"));
    }
}

#[test]
fn a_script_switch_on_a_hidden_object_applies_when_it_comes_back() {
    let (mut h, mut a, mut b, _) = session(true);
    let saved = |game: &Game| {
        let scene = game.runtime.updated_component_scene().unwrap();
        let object = scene.objects.iter().find(|object| object.id == "crate");
        object.unwrap().enabled
    };
    assert!(!a.shows("crate") && saved(&a));
    a.order(json!({"op": "enable", "id": "crate", "on": false}));
    a.order(json!({"op": "ask", "id": "crate"}));
    a.step();
    a.order(json!({"op": "ask", "id": "crate"}));
    a.step();
    // Its own flag reads as scripts set it, not as hidden.
    assert_eq!(
        a.take_logs(),
        ["asked crate true nil", "asked crate false nil"]
    );
    assert!(!saved(&a));
    a.order(json!({"op": "place", "id": "hero-a", "x": 30.0}));
    until("the crate is sent", [&mut h, &mut a, &mut b], |[_, a, _]| {
        hears(a, "crate")
    });
    assert!(!a.shows("crate"));
    a.order(json!({"op": "enable", "id": "crate", "on": true}));
    a.step();
    assert!(a.shows("crate"));
    assert_eq!(a.take_logs(), ["on crate"]);
}

#[test]
fn a_late_joiner_gets_only_what_it_should_and_all_of_it() {
    let (mut h, mut a, mut b, port) = session(true);
    h.order(json!({"op": "value", "id": "crate", "hp": 3}));
    h.order(json!({"op": "value", "id": "secret", "hp": 4}));
    h.order(json!({"op": "spawn", "x": 60.0}));
    settle([&mut h, &mut a, &mut b]);
    let mut c = Game::new(&scene(true), super::message_tests::join(port));
    until("c joins", [&mut h, &mut a, &mut b, &mut c], |[h, .., c]| {
        assert!(!c.shows("secret") || c.runtime.net_stats().peers == 0);
        h.runtime.net_stats().peers == 3 && c.shows("rot-net-1-1")
    });
    settle([&mut h, &mut a, &mut b, &mut c]);
    // It controls nothing, so everything Near is sent; the secret is not.
    assert!(c.shows("crate") && c.shows("rot-net-1-1") && !c.shows("secret"));
    c.take_logs();
    c.order(json!({"op": "ask", "id": "crate"}));
    c.order(json!({"op": "ask", "id": "secret"}));
    c.step();
    assert_eq!(
        c.take_logs(),
        ["asked crate true 3", "asked secret true nil"]
    );
}

#[test]
fn control_of_a_hidden_object_starts_from_where_it_is() {
    let (mut h, mut a, mut b, _) = session(true);
    h.order(json!({"op": "place", "id": "crate", "x": 55.0}));
    h.order(json!({"op": "value", "id": "crate", "hp": 5}));
    settle([&mut h, &mut a, &mut b]);
    assert_eq!(a.x("crate"), 30.0);
    h.order(json!({"op": "owner", "id": "crate", "peer": 2}));
    until("a has it", [&mut h, &mut a, &mut b], |[_, a, _]| {
        // It never controls the pose it last had.
        assert!(!a.shows("crate") || a.x("crate") == 55.0);
        a.shows("crate")
    });
    settle([&mut h, &mut a, &mut b]);
    for game in [&h, &a] {
        assert_eq!(game.x("crate"), 55.0);
    }
    // The owner's crate, relayed by the host, follows the same rule in b.
    assert!(!b.shows("crate"));
    a.order(json!({"op": "place", "id": "crate", "x": 95.0}));
    until("b sees it", [&mut h, &mut a, &mut b], |[_, _, b]| {
        b.shows("crate")
    });
    assert_eq!(b.x("crate"), 95.0);
    // Handed back, it goes from a, which is far from it.
    h.order(json!({"op": "owner", "id": "crate", "peer": 1}));
    until("a lets go", [&mut h, &mut a, &mut b], |[_, a, _]| {
        !a.shows("crate")
    });
    settle([&mut h, &mut a, &mut b]);
    assert!(h.shows("crate") && b.shows("crate"));
    // The secret goes only to the game that controls it.
    assert!(!a.shows("secret") && !b.shows("secret"));
    h.order(json!({"op": "owner", "id": "secret", "peer": 3}));
    until("b has the secret", [&mut h, &mut a, &mut b], |[_, _, b]| {
        b.shows("secret")
    });
    settle([&mut h, &mut a, &mut b]);
    assert!(h.shows("secret") && !a.shows("secret"));
}

#[test]
fn an_object_shown_and_handed_over_at_once_follows_its_new_owner() {
    let scene = scene(false);
    let (mut h, port) = hosting(&scene, NetDriver::default());
    // The host has played alone for long, so the others' ticks are far
    // behind its own.
    for _ in 0..2000 {
        h.step();
    }
    let mut a = Game::new(&scene, super::message_tests::join(port));
    until("a joins", [&mut h, &mut a], |[_, a]| {
        a.runtime.net_stats().peers == 1
    });
    let mut b = Game::new(&scene, super::message_tests::join(port));
    until("b joins", [&mut h, &mut a, &mut b], |[h, _, b]| {
        h.runtime.net_stats().peers == 2 && b.runtime.net_stats().peers == 2
    });
    h.order(json!({"op": "visible", "id": "hero-a", "peer": 2, "on": false}));
    until("it hides", [&mut h, &mut a, &mut b], |[_, a, _]| {
        !a.shows("hero-a")
    });
    h.order(json!({"op": "owner", "id": "hero-a", "peer": 3}));
    h.order(json!({"op": "visible", "id": "hero-a", "peer": 2, "on": true}));
    until("it shows", [&mut h, &mut a, &mut b], |[_, a, b]| {
        a.shows("hero-a") && b.plays("hero-a")
    });
    b.order(json!({"op": "place", "id": "hero-a", "x": 5.0}));
    // Far fewer ticks than the host is ahead.
    for _ in 0..10 {
        settle([&mut h, &mut a, &mut b]);
    }
    assert_eq!([h.x("hero-a"), a.x("hero-a")], [5.0, 5.0]);
}

#[test]
fn spawns_out_of_range_are_hidden_and_a_despawn_removes_them() {
    let (mut h, mut a, mut b, _) = session(true);
    a.order(json!({"op": "spawn", "x": 5.0}));
    h.order(json!({"op": "spawn", "x": 95.0}));
    until("the spawns arrive", [&mut h, &mut a, &mut b], |[h, a, b]| {
        // Never seen, not even for a tick.
        assert!(!b.shows("rot-net-2-1") && !a.shows("rot-net-1-1"));
        h.has("rot-net-2-1") && b.has("rot-net-2-1") && a.has("rot-net-1-1")
    });
    settle([&mut h, &mut a, &mut b]);
    // The spawner always has its own, the host has both.
    assert!(a.shows("rot-net-2-1") && b.shows("rot-net-1-1"));
    assert!(h.shows("rot-net-2-1") && h.shows("rot-net-1-1"));
    assert!(!b.shows("rot-net-2-1") && !a.shows("rot-net-1-1"));
    assert!(!b.take_logs().contains(&"on rot-net-2-1".to_owned()));
    // One comes into range, then both are destroyed, one while hidden.
    b.order(json!({"op": "place", "id": "hero-b", "x": 12.0}));
    until("b sees a's ball", [&mut h, &mut a, &mut b], |[_, _, b]| {
        b.shows("rot-net-2-1")
    });
    assert_eq!(b.x("rot-net-2-1"), 5.0);
    a.order(json!({"op": "destroy", "id": "rot-net-2-1"}));
    h.order(json!({"op": "destroy", "id": "rot-net-1-1"}));
    until("they go", [&mut h, &mut a, &mut b], |games| {
        games
            .iter()
            .all(|game| !game.has("rot-net-2-1") && !game.has("rot-net-1-1"))
    });
}

#[test]
fn a_script_can_always_send_an_object_or_leave_it_out() {
    let (mut h, mut a, mut b, _) = session(true);
    h.order(json!({"op": "visible", "id": "crate", "peer": 2, "on": true}));
    h.order(json!({"op": "visible", "id": "hero-b", "peer": 2, "on": false}));
    until("a sees the crate", [&mut h, &mut a, &mut b], |[_, a, _]| {
        a.shows("crate") && !a.shows("hero-b")
    });
    settle([&mut h, &mut a, &mut b]);
    assert!(!b.shows("crate") && b.shows("hero-b") && h.shows("hero-b"));
    // Back to Near and Everyone.
    h.order(json!({"op": "visible", "id": "crate", "peer": 2}));
    h.order(json!({"op": "visible", "id": "hero-b", "peer": 2}));
    until("the rule is back", [&mut h, &mut a, &mut b], |[_, a, _]| {
        !a.shows("crate") && a.shows("hero-b")
    });
}

#[test]
fn a_game_shows_everything_again_after_the_session() {
    let (mut h, mut a, mut b, _) = session(true);
    a.driver.apply(vec![NetCommand::Leave]);
    until("a is alone", [&mut h, &mut a, &mut b], |[h, a, _]| {
        h.runtime.net_stats().peers == 1 && a.runtime.net_stats().peers == 0
    });
    assert!(a.shows("crate") && a.shows("secret"));
}

#[test]
fn games_without_send_to_send_the_frames_they_did() {
    let (mut h, mut a, mut b, _) = session(false);
    h.order(json!({"op": "place", "id": "crate", "x": 80.0}));
    for _ in 0..20 {
        for game in [&mut h, &mut a, &mut b] {
            game.step();
            assert!(
                !game.sent.iter().any(|command| matches!(
                    command,
                    NetCommand::Limit { .. }
                        | NetCommand::Show { .. }
                        | NetCommand::Hide { .. }
                        | NetCommand::Decides { .. }
                        | NetCommand::Input { .. }
                        | NetCommand::Answer { .. }
                )),
                "{:?}",
                game.sent
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    settle([&mut h, &mut a, &mut b]);
    assert!(a.shows("crate") && b.shows("secret"));
    // The bytes of a pose frame, as protocol 7 had them.
    let pose = SyncPose {
        object: "crate".into(),
        translation: [80.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        velocity: None,
    };
    let bytes = frame(&sync_wire(Some(1), 12, &[pose])).unwrap();
    assert_eq!(
        std::str::from_utf8(&bytes[4..]).unwrap(),
        r#"{"t":"sync","from":1,"tick":12,"objects":[["crate",[80.0,0.0,0.0],[0.0,0.0,0.0,1.0]]]}"#
    );
}

#[test]
fn a_host_with_bad_show_or_hide_frames_ends_the_session() {
    let good = json!({"t": "show", "objects": [
        {"from": 1, "k": 3, "o": "crate", "p": [0.0, 0.0, 0.0], "r": [0.0, 0.0, 0.0, 1.0]},
    ]});
    let mut bad = vec![
        json!({"t": "show", "objects": []}),
        json!({"t": "hide", "objects": []}),
        json!({"t": "hide", "objects": ["a b"]}),
    ];
    for (field, value) in [
        ("from", json!(0)),
        ("o", json!("a b")),
        ("p", json!([1.0e9, 0.0, 0.0])),
        ("r", json!([0.0, 0.0, 0.0, 0.0])),
        ("v", json!([[1.0e9, 0.0, 0.0], [0.0, 0.0, 0.0]])),
        // An Animator of another object, and one without its parameters.
        (
            "a",
            json!([3, {"o": "x", "s": 0, "t": 0.0, "l": 0.0, "v": 1.0, "f": true}]),
        ),
        (
            "a",
            json!([3, {"o": "crate", "s": 0, "t": 0.0, "l": 0.0, "v": 1.0}]),
        ),
    ] {
        let mut frame = good.clone();
        frame["objects"][0][field] = value;
        bad.push(frame);
    }
    for (body, ends) in std::iter::once((good, false)).chain(bad.into_iter().map(|b| (b, true))) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut a = super::message_tests::join(port);
        let (mut raw, _) = listener.accept().unwrap();
        let mut bytes = frame(&Wire::Welcome { v: PROTOCOL, id: 2 }).unwrap();
        let text = serde_json::to_vec(&body).unwrap();
        bytes.extend((text.len() as u32).to_be_bytes());
        bytes.extend(text);
        raw.write_all(&bytes).unwrap();
        let [events] = super::tests::pump([&mut a], |[a]| a.len() == 3);
        assert_eq!(
            matches!(
                &events[2],
                NetEvent::Status {
                    status: NetStatus::Offline,
                    ..
                }
            ),
            ends,
            "{body}"
        );
    }
}
