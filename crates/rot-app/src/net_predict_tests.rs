//! **Host Decides** through real drivers: whole games on loopback, on a
//! clock the test moves, with the delay and loss of the test conditions.
//! What the steps themselves do is tested in `rot-behavior`
//! (`predict_play_tests.rs`).
use super::fast::tests::Time;
use super::session_tests::{read, script, Game};
use super::*;
use rot_behavior::net_predict::{InputValue, PredictInput};
use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{ActionFrame, ActionValue};
use serde_json::json;

const WALK: &str = r#"return { on_predict = function(state, input, dt, host)
  local moved = host.move(state, {input.move_x * 6 * dt, state.grounded and 0 or -4 * dt, 0})
  state.grounded = moved.grounded
end }"#;

/// The host gives the player to the first game that joins, and again in the
/// next scene.
const GIVE: &str = r#"return { on_start = function(_, _, h)
  local function give(e, h)
    if h.net.id() == 1 and e.peer == 2 then h.net.set_owner(h.find("player"), 2) end
  end
  h.on("net_peer_joined", give)
  h.on("net_scene_ready", give)
  h.on("net:do", function(e, h) h.net.set_visible(h.find("player"), 3, e.data.show) end)
end }"#;

fn walk_scene(decides: bool) -> ComponentScene {
    let object = |id: &str, place: [f32; 3], components: Json| {
        json!({
            "id": id, "name": id, "enabled": true, "parent": null,
            "transform": {"translation": place, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
            "components": components,
        })
    };
    let blocker = |id: &str, half: [f32; 3]| {
        json!([{"id": format!("{id}-collider"), "enabled": true, "type": "collider", "role": "blocker",
            "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": half}}])
    };
    let mut scene = read(
        "walk",
        vec![
            object("game", [0.0, 0.0, 30.0], json!([])),
            object(
                "player",
                [0.0, 0.52, 0.0],
                json!([
                    {"id": "player-body", "enabled": true, "type": "character_controller",
                        "radius": 0.3, "height": 1.0, "offset": [0.0, 0.0, 0.0],
                        "slope_limit_degrees": 45.0, "step_height": 0.25, "skin_width": 0.02,
                        "snap_to_ground": 0.2},
                    {"id": "player-sync", "enabled": true, "type": "net_sync", "host_decides": decides},
                ]),
            ),
            object(
                "floor",
                [0.0, -0.5, 0.0],
                blocker("floor", [500.0, 0.5, 5.0]),
            ),
            object("wall", [8.0, 1.0, 0.0], blocker("wall", [0.5, 1.0, 5.0])),
        ],
    );
    let kind = json!({"type": "axis1d", "negative": ["a"], "positive": ["d"], "gamepad": "left_x"});
    let action = serde_json::from_value(json!({ "kind": kind })).unwrap();
    scene.actions.insert("move_x".into(), action);
    script(&mut scene, "game", "give", GIVE);
    script(&mut scene, "player", "walk", WALK);
    scene
}

fn right(value: f64) -> ActionFrame {
    ActionFrame(BTreeMap::from([(
        "move_x".into(),
        ActionValue::Axis1d { value },
    )]))
}

/// A host and the game that plays its player.
struct Pair {
    time: Time,
    port: u16,
    host: Game,
    own: Game,
}

impl Pair {
    /// Joined, with the player handed over; by TCP alone without `fast`.
    fn new(line: NetConditions, fast: bool) -> Self {
        Self::with(line, fast, true)
    }

    fn with(line: NetConditions, fast: bool, decides: bool) -> Self {
        Self::of(&walk_scene(decides), line, fast)
    }

    fn of(scene: &ComponentScene, line: NetConditions, fast: bool) -> Self {
        let time = Time::new();
        let mut driver = time.driver().with_conditions(line.with_seed(1));
        driver.apply(vec![NetCommand::Host {
            address: "127.0.0.1".into(),
            port: 0,
        }]);
        let port = driver.local_port().unwrap();
        if let (false, Role::Host(host)) = (fast, &mut driver.role) {
            host.socket = None;
        }
        let host = Game::new(scene, driver);
        let mut driver = time.driver().with_conditions(line.with_seed(2));
        driver.apply(vec![NetCommand::Join {
            address: "127.0.0.1".into(),
            port,
        }]);
        let own = Game::new(scene, driver);
        let mut pair = Self {
            time,
            port,
            host,
            own,
        };
        // Joining happens on a thread of its own, in real time.
        let deadline = Instant::now() + Duration::from_secs(60);
        while !pair.own.plays("player") {
            assert!(
                Instant::now() < deadline,
                "the player was never handed over"
            );
            pair.run(1, 0.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        // Until the paths are open.
        pair.run(240, 0.0);
        pair
    }

    /// Ticks both games with the player's stick at `value`.
    fn run(&mut self, ticks: usize, value: f64) {
        for _ in 0..ticks {
            self.time.advance(rot_behavior::DEFAULT_FIXED_TICK);
            self.host.step();
            self.own.step_with(&right(value));
            // Loopback needs a moment of real time.
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// A third game, joined.
    fn third(&mut self) -> Game {
        let mut driver = self.time.driver();
        driver.apply(vec![NetCommand::Join {
            address: "127.0.0.1".into(),
            port: self.port,
        }]);
        let mut third = Game::new(&walk_scene(true), driver);
        let deadline = Instant::now() + Duration::from_secs(60);
        while third.runtime.net_stats().peers < 2 {
            assert!(Instant::now() < deadline, "the third game never joined");
            third.step();
            self.run(1, 0.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        third
    }

    /// [`Self::run`] with a third game.
    fn run_with(&mut self, third: &mut Game, ticks: usize, value: f64) {
        for _ in 0..ticks {
            self.run(1, value);
            third.step();
        }
    }

    fn apart(&self) -> f32 {
        (self.host.x("player") - self.own.x("player")).abs()
    }

    /// Lets go of the stick until both games have the player in one place
    /// and the host has it standing still.
    fn rest(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(60);
        let (mut still, mut at) = (0, self.host.x("player"));
        while still < 30 {
            let apart = self.apart();
            assert!(Instant::now() < deadline, "still {apart} apart");
            self.run(1, 0.0);
            let now = self.host.x("player");
            let rests = apart < 0.006 && (now - at).abs() < 1.0e-6;
            still = if rests { still + 1 } else { 0 };
            at = now;
        }
    }
}

/// 150 ms each way, uneven, and one datagram in twenty lost and one late.
fn far() -> NetConditions {
    let line = NetConditions::new(150, 10, 0.0).unwrap();
    line.with_loss(5.0, 5.0).unwrap()
}

#[test]
fn a_player_moves_at_once_at_150_ms_and_both_games_end_in_one_place() {
    let mut pair = Pair::new(far(), true);
    assert_eq!(pair.own.path(), Some("udp"));
    pair.run(1, 1.0);
    assert!((pair.own.x("player") - 0.1).abs() < 1.0e-3);
    assert!(pair.host.x("player").abs() < 1.0e-6);
    pair.run(8, 1.0);
    assert!((pair.own.x("player") - 0.9).abs() < 1.0e-2);
    assert!(pair.host.x("player").abs() < 1.0e-6, "150 ms are not over");
    for value in [1.0, -0.5, 1.0, -1.0, 0.25] {
        pair.run(60, value);
    }
    // Into the wall, whose face is at 7.5.
    pair.run(120, 1.0);
    pair.rest();
    let x = pair.host.x("player");
    assert!((7.1..7.21).contains(&x), "{x}");
}

#[test]
fn without_udp_the_same_frames_go_by_tcp() {
    let mut pair = Pair::new(NetConditions::new(75, 10, 0.0).unwrap(), false);
    assert_eq!(pair.own.path(), Some("tcp"));
    pair.run(1, 1.0);
    assert!((pair.own.x("player") - 0.1).abs() < 1.0e-3);
    pair.run(60, 1.0);
    pair.rest();
    assert!((pair.host.x("player") - 6.1).abs() < 0.02);
}

#[test]
fn a_changed_game_is_not_believed_and_ends_nothing() {
    let mut pair = Pair::new(NetConditions::new(20, 0, 0.0).unwrap(), true);
    // A third game sees where the host says the player is.
    let mut third = pair.third();
    let input = |object: &str, k: u64, i: Json| Wire::Input {
        o: object.into(),
        k,
        i,
    };
    for tick in 0..120u64 {
        let k = 1_000_000 + tick * 500;
        let driver = &mut pair.own.driver;
        // Changed places, by both paths.
        driver.apply(vec![NetCommand::Sync {
            tick: 10_000 + tick,
            objects: vec![SyncPose {
                object: "player".into(),
                translation: [5.0, 0.52, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                velocity: None,
            }],
        }]);
        for wire in [
            input("player", k, json!("nonsense")),
            input("player", k, json!([[17, [0, 1.0]]])),
            input("player", k, json!([[1, [0, 9.0]]])),
            input("player", k, json!([[1, [3, 1.0]]])),
            input("player", 0, json!([[1, [0, 1.0]]])),
            input("wall", k, json!([[1, [0, 1.0]]])),
            input("no such object", k, json!([[1, [0, 1.0]]])),
        ] {
            driver.send_to_host(&wire);
            driver.message_host(&wire);
        }
        for _ in 0..200 {
            driver.message_host(&input("player", k, json!([[1, [0, "7"]]])));
        }
        let _ = driver.poll();
        pair.host.step();
        third.step();
        pair.time.advance(rot_behavior::DEFAULT_FIXED_TICK);
        std::thread::sleep(Duration::from_micros(200));
        assert!(pair.host.x("player").abs() < 1.0e-6, "tick {tick}");
        assert!(third.x("player").abs() < 1.0e-6, "tick {tick}");
    }
    // It is still in the session, and may play on honestly.
    assert_eq!(pair.host.runtime.net_stats().peers, 2);
    pair.run_with(&mut third, 120, 1.0);
    pair.rest();
    assert!(pair.host.x("player") > 5.0);
}

/// A walker that turns with the mouse, as any game's would.
const LOOK: &str = r#"return { on_predict = function(state, input, dt, host)
  state.rotation[2] = state.rotation[2] - input.look[1] * 0.003
  state.translation[1] = state.translation[1] + input.move_x * 6 * dt
end }"#;

/// `walk_scene` with only a collider and `LOOK` on the player, and on
/// `extra` more players.
fn look_scene(extra: usize) -> ComponentScene {
    let mut scene = walk_scene(true);
    let look = json!({"kind": {"type": "axis2d", "up": [], "down": [], "left": [], "right": [], "mouse": true}});
    let look = serde_json::from_value(look).unwrap();
    scene.actions.insert("look".into(), look);
    let at = scene.objects.iter().position(|node| node.id == "player");
    let player = &mut scene.objects[at.unwrap()];
    let collider = json!({"id": "player-body", "enabled": true, "type": "collider", "role": "blocker",
        "offset": [0.0, 0.0, 0.0], "shape": {"type": "box", "half_extents": [0.3, 0.5, 0.3]}});
    player.components[0] = serde_json::from_value(collider).unwrap();
    player.components.truncate(2);
    let model = player.clone();
    for n in 0..extra {
        let id = format!("extra-{n}");
        let mut node = model.clone();
        node.id.clone_from(&id);
        node.name.clone_from(&id);
        node.transform.translation[2] = 10.0 + n as f32;
        for (component, name) in node.components.iter_mut().zip(["body", "sync"]) {
            component.id = format!("{id}-{name}");
        }
        scene.objects.push(node);
        script(&mut scene, &id, "look", LOOK);
    }
    script(&mut scene, "player", "look", LOOK);
    if extra > 0 {
        let code = format!(
            r#"return {{ on_start = function(_, _, h)
  h.on("net_peer_joined", function(e, h)
    if h.net.id() ~= 1 then return end
    for n = 0, {extra} - 1 do h.net.set_owner(h.find("extra-" .. n), e.peer) end
    h.net.set_owner(h.find("player"), e.peer)
  end)
end }}"#
        );
        scene.script_files.get_mut("give").unwrap().text = code;
    }
    scene
}

#[test]
fn a_changed_games_huge_look_ends_nothing() {
    let line = NetConditions::new(20, 0, 0.0).unwrap();
    let mut pair = Pair::of(&look_scene(0), line, true);
    // The changed game numbers its inputs on from the honest ones.
    let mut last = None;
    while last.is_none() {
        pair.run(1, 0.0);
        last = pair.own.sent.iter().find_map(|command| match command {
            NetCommand::Input { number, .. } => Some(*number),
            _ => None,
        });
    }
    for tick in 0..60u64 {
        for (n, look) in (1..).zip([1.0e10, -3.0e38, 4.0e6]) {
            let wire = Wire::Input {
                o: "player".into(),
                k: last.unwrap() + tick * 3 + n,
                i: json!([[1, [0, [look, 0.0]], [1, 1.0]]]),
            };
            pair.own.driver.send_to_host(&wire);
            pair.own.driver.message_host(&wire);
        }
        pair.time.advance(rot_behavior::DEFAULT_FIXED_TICK);
        // Sends what the line held back.
        let _ = pair.own.driver.poll();
        pair.host.step();
        std::thread::sleep(Duration::from_micros(200));
    }
    // The whole step was left out, its walk included, and told once.
    assert_eq!(pair.host.x("player"), 0.0);
    let logs = pair.host.take_logs();
    assert_eq!(logs.len(), 1, "{logs:?}");
    let left_out = "player: a step of peer 2 was left out: ";
    assert!(logs[0].starts_with(left_out), "{logs:?}");
    assert!(logs[0].contains("rotation must stay within"), "{logs:?}");
    pair.run(180, 1.0);
    pair.rest();
    let x = pair.host.x("player");
    assert!(x > 5.0, "{x}");
}

#[test]
fn a_game_may_play_more_than_64_objects() {
    let line = NetConditions::new(20, 0, 0.0).unwrap();
    let mut pair = Pair::of(&look_scene(100), line, true);
    pair.run(60, 1.0);
    pair.rest();
    let x = pair.host.x("player");
    assert!((x - 6.0).abs() < 0.02, "{x}");
    for n in 0..100 {
        let id = format!("extra-{n}");
        let [host, own] = [&pair.host, &pair.own].map(|game| game.x(&id));
        assert!(
            (host - x).abs() < 0.02 && (own - x).abs() < 0.02,
            "{id}: {host}, {own}"
        );
    }
}

#[test]
fn a_late_joiner_a_hidden_object_and_a_leaving_player_follow_the_host() {
    let mut pair = Pair::new(NetConditions::new(30, 0, 0.0).unwrap(), true);
    pair.run(20, 1.0);
    pair.rest();
    let mut third = pair.third();
    pair.run_with(&mut third, 60, 0.0);
    let close = |third: &Game, x: f32| (third.x("player") - x).abs() < 1.0e-4;
    assert!((pair.host.x("player") - 2.0).abs() < 0.01);
    assert!(close(&third, pair.host.x("player")), "it joined late");
    // Hidden from the third game, the other two play on.
    pair.host.order(json!({"show": false}));
    pair.run_with(&mut third, 60, 0.0);
    pair.run_with(&mut third, 20, 1.0);
    pair.run_with(&mut third, 60, 0.0);
    assert!(close(&third, 2.0), "{}", third.x("player"));
    assert!((pair.host.x("player") - 4.0).abs() < 0.02);
    assert!(pair.apart() < 0.006);
    pair.host.order(json!({"show": true}));
    pair.run_with(&mut third, 90, 0.0);
    assert!(close(&third, pair.host.x("player")), "it shows again");
    // The player leaves in mid-step: the host has the character, still.
    pair.run_with(&mut third, 10, 1.0);
    pair.own.driver.apply(vec![NetCommand::Leave]);
    pair.run_with(&mut third, 120, 0.0);
    let x = pair.host.x("player");
    assert!((4.0..5.1).contains(&x), "{x}");
    assert!(close(&third, x));
    let owners = pair.host.runtime.net_owners().unwrap();
    assert_eq!(owners["player"], (1, true));
}

#[test]
fn a_new_scene_for_everyone_starts_the_steps_anew() {
    let mut pair = Pair::new(NetConditions::new(40, 0, 0.0).unwrap(), true);
    pair.run(60, 1.0);
    pair.host.driver.apply(vec![NetCommand::LoadScene {
        scene: "walk".into(),
    }]);
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut left = 2;
    while left > 0 {
        assert!(Instant::now() < deadline, "a game never heard of the load");
        pair.run(1, 1.0);
        for game in [&mut pair.host, &mut pair.own] {
            let mut events = game.events.iter();
            if events.any(|event| matches!(event, NetEvent::LoadScene { .. })) {
                game.start_again(&walk_scene(true));
                left -= 1;
            }
        }
    }
    while !pair.own.plays("player") {
        assert!(Instant::now() < deadline, "the player was not handed over");
        pair.run(1, 0.0);
    }
    pair.run(60, 0.0);
    assert!(pair.host.x("player").abs() < 1.0e-6, "nothing old ran");
    pair.run(1, 1.0);
    assert!((pair.own.x("player") - 0.1).abs() < 1.0e-3);
    pair.run(29, 1.0);
    pair.rest();
    assert!((pair.host.x("player") - 3.0).abs() < 0.02);
}

#[test]
fn an_input_reads_as_it_was_written() {
    let value = PredictInput(vec![(0, InputValue::Axis(-0.5))]);
    let wire = Wire::Input {
        o: "player".into(),
        k: 12,
        i: serde_json::to_value(InputRuns(vec![value; 9])).unwrap(),
    };
    assert_eq!(
        serde_json::to_string(&wire).unwrap(),
        r#"{"t":"input","o":"player","k":12,"i":[[9,[0,-0.5]]]}"#
    );
    let wire = Wire::Answer {
        o: "player".into(),
        k: 600,
        u: 12,
        s: serde_json::from_str(r#"[[1.5,0.52,0],[0,0,0],{"grounded":true}]"#).unwrap(),
    };
    assert_eq!(
        serde_json::to_string(&wire).unwrap(),
        r#"{"t":"answer","o":"player","k":600,"u":12,"s":[[1.5,0.52,0],[0,0,0],{"grounded":true}]}"#
    );
}

#[test]
#[ignore = "prints bytes a second for a player with and without Host Decides"]
fn bytes_of_a_player() {
    for decides in [false, true] {
        let mut pair = Pair::with(NetConditions::new(1, 0, 0.0).unwrap(), true, decides);
        // Small steps, so that it stays clear of the wall. A held stick or key
        // is one run of equal ticks; one that moves is new in every tick.
        let held = |_: usize| 0.01;
        let moving = |tick: usize| 0.01 * [1.0, -0.71, 0.53, -0.82][tick % 4];
        let inputs: [(&str, &dyn Fn(usize) -> f64); 3] = [
            ("a held stick", &held),
            ("a moving stick", &moving),
            ("no input", &|_| 0.0),
        ];
        for (what, value) in inputs {
            for tick in 0..180 {
                pair.run(1, value(tick));
            }
            let mut sums = [0.0; 2];
            for tick in 0..600 {
                pair.run(1, value(tick));
                let stats = pair.own.runtime.net_stats();
                sums[0] += stats.sent_per_second / 600.0;
                sums[1] += stats.received_per_second / 600.0;
            }
            println!(
                "Host Decides {decides}, {what}: the player's game sends {:.0} B/s, gets {:.0} B/s",
                sums[0], sums[1]
            );
        }
    }
}
