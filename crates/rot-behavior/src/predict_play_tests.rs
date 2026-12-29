//! **Host Decides** between whole games: each has an engine and the same
//! scene, and a wire in memory that delays, loses and reorders what may be
//! lost. The drivers and real sockets are tested in `rot-app`.
use std::sync::Arc;

use rot_scene::component_scene::ComponentScene;
use rot_scene::input::ActionFrame;
use serde_json::{json, Value};

use crate::net::{NetCommand, NetEvent, NetStatus, SyncPose};
use crate::net_predict::{InputValue, PredictInput, PredictState};
use crate::predict_net::ALLOWANCE;
use crate::predict_tests::{attach, block, logs, node, play, right};
use crate::{Engine, Runtime};

/// Walks, jumps and falls, and counts its steps.
const WALK: &str = r#"return {
  properties = { speed = 6.0 },
  on_predict = function(state, input, dt, host)
    state.vy = state.grounded and 0 or (state.vy or 0) - 20 * dt
    if state.grounded and input.jump.pressed then state.vy = 7 end
    local moved = host.move(state, {input.move_x * host.properties.speed * dt, state.vy * dt, 0})
    state.grounded = moved.grounded
  end,
}"#;

/// Does what a test tells the game it runs in.
const GAME: &str = r#"return {
  on_start = function(_, _, h)
    h.on("net:do", function(e, h)
      local player = h.find("player")
      if e.data.owner then h.net.set_owner(player, e.data.owner) end
      if e.data.push then
        local pose = player.transform
        pose.translation[1] = pose.translation[1] + e.data.push
        player:set_transform(pose)
      end
      if e.data.scale then h.set_time_scale(e.data.scale) end
      if e.data.enable ~= nil then player:set_enabled(e.data.enable) end
      if e.data.destroy then h.destroy(player) end
    end)
  end,
}"#;

/// The player with Host Decides on a floor, a wall at 20 and `more`.
fn scene_with(sync: Value, walk: &str, more: Vec<Value>) -> ComponentScene {
    let mut objects = vec![
        node("game", [0.0, 0.0, 30.0], json!([])),
        block("wall", [20.5, 2.0, 0.0], [0.5, 2.0, 5.0], "blocker"),
    ];
    objects.extend(more);
    let mut scene = crate::predict_tests::scene(objects);
    let mut component = json!({"id": "player-sync", "enabled": true, "type": "net_sync"});
    let fields = component.as_object_mut().unwrap();
    fields.extend(sync.as_object().unwrap().clone());
    let component = serde_json::from_value(component).unwrap();
    scene.objects[0].components.push(component);
    attach(&mut scene, "game", "game", GAME);
    attach(&mut scene, "player", "walk", walk);
    scene
}

fn decided() -> ComponentScene {
    scene_with(json!({"host_decides": true}), WALK, Vec::new())
}

struct Game {
    engine: Engine,
    runtime: Runtime,
    inbox: Vec<NetEvent>,
    sent: Vec<NetCommand>,
    logs: Vec<String>,
}

impl Game {
    fn new(scene: &ComponentScene, id: u32, peers: &[u32]) -> Self {
        let (engine, runtime) = play(scene);
        let status = match id {
            1 => NetStatus::Hosting,
            _ => NetStatus::Connected,
        };
        let mut inbox = vec![NetEvent::Status {
            status,
            id: Some(id),
            error: None,
        }];
        inbox.extend(peers.iter().map(|peer| NetEvent::PeerJoined(*peer)));
        Self {
            engine,
            runtime,
            inbox,
            sent: Vec::new(),
            logs: Vec::new(),
        }
    }

    fn tell(&mut self, data: Value) {
        self.inbox.push(NetEvent::Message {
            from: 9,
            name: "do".into(),
            payload: data,
        });
    }

    fn step(&mut self, input: &ActionFrame) {
        let inbox = std::mem::take(&mut self.inbox);
        self.runtime.set_net_inbox(inbox);
        self.engine
            .step_with_input(&mut self.runtime, input)
            .unwrap();
        self.logs.extend(logs(&self.runtime));
        self.sent = self.runtime.take_net_outbox();
    }

    fn place(&self) -> [f32; 3] {
        self.runtime.object_translation("player").unwrap()
    }

    fn x(&self) -> f32 {
        self.place()[0]
    }

    fn corrections(&self) -> Option<u32> {
        self.runtime.net_stats().corrections
    }
}

/// A line that may lose and reorder, the same in every run.
#[derive(Clone, Copy)]
struct Line {
    /// Ticks one way.
    delay: u64,
    /// Of a hundred.
    lost: u64,
    late: u64,
}

struct Session {
    /// The host is peer 1, the first here.
    games: Vec<Game>,
    line: Line,
    now: u64,
    random: u64,
    wire: Vec<(u64, usize, NetEvent)>,
}

impl Session {
    fn new(scene: &ComponentScene, games: u32, line: Line) -> Self {
        let ids: Vec<u32> = (1..=games).collect();
        let others = |id: u32| {
            ids.iter()
                .copied()
                .filter(|to| *to != id)
                .collect::<Vec<_>>()
        };
        Self {
            games: ids
                .iter()
                .map(|id| Game::new(scene, *id, &others(*id)))
                .collect(),
            line,
            now: 0,
            random: 0x9e37_79b9_7f4a_7c15,
            wire: Vec::new(),
        }
    }

    /// With the player handed to peer 2, and settled.
    fn played(scene: &ComponentScene, games: u32, line: Line) -> Self {
        let mut session = Self::new(scene, games, line);
        session.games[0].tell(json!({"owner": 2}));
        session.run(60, |_| ActionFrame::default());
        session
    }

    fn chance(&mut self, of_hundred: u64) -> bool {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random % 100 < of_hundred
    }

    fn send(&mut self, from: usize, command: NetCommand) {
        let peer = from as u32 + 1;
        let everyone: Vec<usize> = (0..self.games.len()).filter(|to| *to != from).collect();
        let (to, event, sure) = match command {
            NetCommand::Owner { object, peer } => {
                (everyone, NetEvent::Owner { object, peer }, true)
            }
            NetCommand::Sync { tick, objects } => {
                let from = peer;
                (
                    everyone,
                    NetEvent::Sync {
                        from,
                        tick,
                        objects,
                    },
                    false,
                )
            }
            NetCommand::Input {
                object,
                number,
                inputs,
            } => {
                let inputs = inputs.into_iter().map(Arc::new).collect();
                let from = peer;
                let event = NetEvent::Input {
                    from,
                    object,
                    number,
                    inputs,
                };
                (vec![0], event, false)
            }
            NetCommand::Answer {
                peer,
                object,
                tick,
                used,
                state,
            } => {
                let event = NetEvent::Answer {
                    object,
                    tick,
                    used,
                    state,
                };
                (vec![peer as usize - 1], event, false)
            }
            _ => return,
        };
        for to in to {
            let mut at = self.now + self.line.delay;
            if !sure {
                if self.chance(self.line.lost) {
                    continue;
                }
                if self.chance(self.line.late) {
                    at += 4;
                }
            }
            self.wire.push((at, to, event.clone()));
        }
    }

    /// One tick of every game; `input` is the second's.
    fn tick(&mut self, input: &ActionFrame) {
        self.tick_from(0, input);
    }

    /// One tick of every game but the host, which only hears.
    fn tick_without_host(&mut self, input: &ActionFrame) {
        self.tick_from(1, input);
    }

    fn tick_from(&mut self, first: usize, input: &ActionFrame) {
        self.now += 1;
        let now = self.now;
        for (_, to, event) in self.wire.extract_if(.., |(at, _, _)| *at <= now) {
            self.games[to].inbox.push(event);
        }
        for (index, game) in self.games.iter_mut().enumerate().skip(first) {
            let rest = ActionFrame::default();
            game.step(if index == 1 { input } else { &rest });
        }
        for index in first..self.games.len() {
            for command in self.games[index].sent.clone() {
                self.send(index, command);
            }
        }
    }

    fn run(&mut self, ticks: u64, input: impl Fn(u64) -> ActionFrame) {
        for tick in 0..ticks {
            self.tick(&input(tick));
        }
    }

    fn apart(&self) -> f32 {
        let [a, b] = [0, 1].map(|index| self.games[index].place());
        (0..3)
            .map(|axis| (a[axis] - b[axis]).abs())
            .fold(0.0, f32::max)
    }
}

const PERFECT: Line = Line {
    delay: 1,
    lost: 0,
    late: 0,
};
/// 150 ms each way.
const FAR: Line = Line {
    delay: 9,
    lost: 0,
    late: 0,
};
/// 150 ms each way, and a message in twenty lost and one late.
const BAD: Line = Line {
    delay: 9,
    lost: 5,
    late: 5,
};

fn jump() -> ActionFrame {
    let mut frame = right(1.0);
    let button = rot_scene::input::ButtonState {
        held: true,
        pressed: true,
        released: false,
    };
    let button = rot_scene::input::ActionValue::Button(button);
    frame.0.insert("jump".into(), button);
    frame
}

fn rest(_: u64) -> ActionFrame {
    ActionFrame::default()
}

#[test]
fn a_key_moves_the_character_in_its_own_tick_at_150_ms() {
    let mut session = Session::played(&decided(), 3, FAR);
    assert_eq!(session.apart(), 0.0);
    session.run(1, |_| right(1.0));
    assert!((session.games[1].x() - 0.1).abs() < 1.0e-3);
    assert!(session.games[0].x().abs() < 1.0e-6);
    let mut heard = None;
    for tick in 2..120_u64 {
        session.run(1, |_| right(1.0));
        let moved = 0.1 * tick as f32;
        assert!((session.games[1].x() - moved).abs() < 1.0e-2, "tick {tick}");
        if heard.is_none() && session.games[0].x() > 1.0e-3 {
            heard = Some(tick);
        }
    }
    // The delay, and up to two ticks until the next message leaves.
    assert!((10..=13).contains(&heard.unwrap()), "{heard:?}");
    // Nothing had to be corrected, and all three end in one place.
    assert_eq!(session.games[1].corrections(), Some(0));
    session.run(120, rest);
    assert_eq!(session.apart(), 0.0);
    let third = session.games[2].x();
    assert!((third - session.games[0].x()).abs() < 1.0e-5);
    assert_eq!(session.games[2].corrections(), None);
    assert_eq!(session.games[0].corrections(), None);
}

#[test]
fn both_games_end_in_the_same_place_at_5_per_cent_loss_and_reordering() {
    let mut session = Session::played(&decided(), 2, BAD);
    let mut steps = 0;
    for _ in 0..40 {
        let way = if session.chance(50) { 1.0 } else { -0.6 };
        let jumps = session.chance(40);
        session.run(20, |tick| match tick {
            3 if jumps => jump(),
            _ => right(way),
        });
        steps += 20;
    }
    assert_eq!(steps, 800);
    let [host, own] = [0, 1].map(|index| session.games[index].x());
    assert!(host != 0.0 && own != 0.0);
    session.run(120, rest);
    assert!(session.apart() < 0.006, "{}", session.apart());
    // Three messages in a row are rarely lost, so little was corrected.
    let logs = &session.games[1].logs;
    assert!(logs.is_empty(), "{logs:?}");
}

#[test]
fn a_push_from_the_host_is_taken_over_and_glides() {
    let mut session = Session::played(&decided(), 2, FAR);
    session.run(30, |_| right(1.0));
    session.games[0].tell(json!({"push": -2.0}));
    let mut before = session.games[1].x();
    let (mut corrected, mut longest) = (0, 0.0_f32);
    for _ in 0..60 {
        session.run(1, |_| right(1.0));
        let now = session.games[1].x();
        longest = longest.max((now - before).abs());
        before = now;
        corrected = corrected.max(session.games[1].corrections().unwrap());
    }
    assert_eq!(corrected, 1, "one push, one correction");
    // Two units in nine ticks, less the 0.1 it walks the other way.
    assert!((0.1..0.24).contains(&longest), "{longest}");
    session.run(60, rest);
    assert_eq!(session.apart(), 0.0);
    // The host's word on a far place is taken at once.
    session.games[0].tell(json!({"push": 8.0}));
    let mut longest = 0.0_f32;
    before = session.games[1].x();
    for _ in 0..40 {
        session.run(1, rest);
        longest = longest.max(session.games[1].x() - before);
        before = session.games[1].x();
    }
    assert!((longest - 8.0).abs() < 1.0e-3, "{longest}");
    assert_eq!(session.apart(), 0.0);
}

/// What the host makes of messages a changed game makes up: with `forge`'s
/// events in every tick for two seconds, how far the player goes.
fn forged(forge: impl Fn(u64) -> Vec<NetEvent>) -> f32 {
    let mut host = Game::new(&decided(), 1, &[2]);
    host.tell(json!({"owner": 2}));
    for _ in 0..30 {
        host.step(&ActionFrame::default());
    }
    assert!(host.x().abs() < 1.0e-6);
    for tick in 1..=120 {
        host.inbox.extend(forge(tick));
        host.step(&ActionFrame::default());
        // The most honest steps so far would give, and the allowance.
        let most = 0.1 * (tick as f32 + ALLOWANCE as f32) + 0.01;
        assert!(host.x().abs() <= most, "tick {tick}: {}", host.x());
    }
    host.x()
}

fn walk(from: u32, number: u64, ticks: usize, value: f32) -> NetEvent {
    let input = Arc::new(PredictInput(vec![(2, InputValue::Axis(value))]));
    NetEvent::Input {
        from,
        object: "player".into(),
        number,
        inputs: vec![input; ticks],
    }
}

#[test]
fn a_changed_game_moves_no_further_than_the_script_allows() {
    // Honest: one step a tick.
    let honest = forged(|tick| vec![walk(2, tick, 1, 1.0)]);
    assert!((honest - 12.0).abs() < 0.02, "{honest}");
    // Sixteen ticks of input in each of eight messages a tick.
    let many = forged(|tick| {
        let first = (tick - 1) * 128;
        (1..=8).map(|n| walk(2, first + n * 16, 16, 1.0)).collect()
    });
    assert!((12.0..=13.6).contains(&many), "{many}");
    // The same numbers over and over.
    let again = forged(|_| vec![walk(2, 16, 16, 1.0), walk(2, 16, 16, 1.0)]);
    assert!((again - 1.6).abs() < 0.02, "{again}");
}

#[test]
fn nonsense_and_what_is_not_the_senders_moves_nothing() {
    let nothing = |what: &str, forge: &dyn Fn(u64) -> Vec<NetEvent>| {
        let moved = forged(forge);
        assert!(moved.abs() < 1.0e-6, "{what}: {moved}");
    };
    nothing("a changed place", &|tick| {
        vec![NetEvent::Sync {
            from: 2,
            tick,
            objects: vec![SyncPose {
                object: "player".into(),
                translation: [15.0, 0.5, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                velocity: None,
            }],
        }]
    });
    nothing("another peer", &|tick| vec![walk(3, tick, 1, 1.0)]);
    nothing("past the axis", &|tick| vec![walk(2, tick, 1, 40.0)]);
    nothing("not a number", &|tick| vec![walk(2, tick, 1, f32::NAN)]);
    nothing("no such number", &|_| {
        vec![walk(2, 0, 1, 1.0), walk(2, 3, 16, 1.0)]
    });
    let input = |values: Vec<(u16, InputValue)>, object: &str, tick| {
        vec![NetEvent::Input {
            from: 2,
            object: object.into(),
            number: tick,
            inputs: vec![Arc::new(PredictInput(values))],
        }]
    };
    let axis = InputValue::Axis(1.0);
    nothing("no such object", &|tick| {
        input(vec![(2, axis)], "ghost", tick)
    });
    nothing("not a player", &|tick| input(vec![(2, axis)], "wall", tick));
    nothing("no such action", &|tick| {
        input(vec![(9, axis)], "player", tick)
    });
    nothing("another kind", &|tick| {
        input(vec![(0, axis)], "player", tick)
    });
    nothing("twice the same", &|tick| {
        input(vec![(2, axis), (2, axis)], "player", tick)
    });
    let long = InputValue::Axis2([f32::INFINITY, 0.0]);
    nothing("an endless look", &|tick| {
        input(vec![(1, long)], "player", tick)
    });
    // One far ahead moves it one step, and the rest of the numbers are gone.
    let ahead = forged(|tick| vec![walk(2, u64::MAX - 200 + tick, 1, 1.0)]);
    assert!(ahead <= 12.01, "{ahead}");
    let ahead = forged(|tick| vec![walk(2, 1 + tick * 1000, 1, 1.0)]);
    assert!((ahead - 0.1).abs() < 0.01, "{ahead}");
}

/// A platform that a script moves to and fro along x under the player.
fn platform() -> Value {
    let mut platform = block("platform", [0.0, 0.1, 0.0], [1.5, 0.1, 1.0], "blocker");
    platform["components"].as_array_mut().unwrap().push(json!({
        "id": "platform-rb", "enabled": true, "type": "rigid_body",
        "body_type": "kinematic", "mass": 1.0}));
    platform
}

#[test]
fn a_moving_wall_that_is_elsewhere_in_each_game_is_corrected() {
    let mut mover = platform();
    mover["id"] = json!("mover");
    mover["transform"]["translation"] = json!([6.0, 1.0, 0.0]);
    mover["components"][0]["shape"]["half_extents"] = json!([0.3, 1.0, 1.0]);
    mover["components"].as_array_mut().unwrap().push(json!({
        "id": "mover-sync", "enabled": true, "type": "net_sync"}));
    let mut scene = scene_with(json!({"host_decides": true}), WALK, vec![mover]);
    attach(
        &mut scene,
        "mover",
        "mover",
        r#"local time = 0
        return { on_update = function(t, _, dt, h)
          if not h.net.is_owner(h.self) then return end
          time = time + dt
          t.translation[1] = 6 + 2 * math.sin(2 * time)
        end }"#,
    );
    let mut session = Session::played(&scene, 2, FAR);
    let mut corrected = 0;
    for _ in 0..240 {
        session.run(1, |_| right(1.0));
        corrected = corrected.max(session.games[1].corrections().unwrap());
    }
    // It was blocked at different times in the two games.
    assert!(corrected > 0);
    // Clear of it both agree again.
    session.run(150, |_| right(-1.0));
    session.run(60, rest);
    assert!(session.games[0].x() < -2.0, "{}", session.games[0].x());
    assert!(session.apart() < 0.006, "{}", session.apart());
}

#[test]
fn control_passes_on_and_back_without_old_inputs_running() {
    let mut session = Session::played(&decided(), 3, FAR);
    session.run(60, |_| right(1.0));
    // The host takes it; what is still under way counts no more.
    session.games[0].tell(json!({"owner": 1}));
    session.run(1, |_| right(1.0));
    let taken = session.games[0].x();
    session.run(60, |_| right(1.0));
    assert!((session.games[0].x() - taken).abs() < 0.11);
    assert!((session.games[1].x() - session.games[0].x()).abs() < 1.0e-4);
    assert_eq!(session.games[1].corrections(), None);
    // And back: it goes on from there, at once.
    session.games[0].tell(json!({"owner": 2}));
    session.run(30, rest);
    let start = session.games[1].x();
    session.run(1, |_| right(1.0));
    assert!((session.games[1].x() - start - 0.1).abs() < 1.0e-3);
    session.run(29, |_| right(1.0));
    session.run(60, rest);
    assert_eq!(session.apart(), 0.0);
    assert!((session.games[0].x() - start - 3.0).abs() < 0.01);
    // The third game takes over; the second follows like any other.
    session.games[0].tell(json!({"owner": 3}));
    session.run(60, |_| right(1.0));
    assert!((session.games[1].x() - start - 3.0).abs() < 0.01);
    assert!(session.games[2].corrections().is_some());
}

#[test]
fn a_game_without_answers_stands_still_after_two_seconds_and_recovers() {
    let mut session = Session::played(&decided(), 2, FAR);
    session.line.lost = 100;
    session.run(200, |_| right(1.0));
    // It walked 120 ticks, less the few on their way when the line broke.
    let x = session.games[1].x();
    assert!((9.0..=12.2).contains(&x), "{x}");
    session.line.lost = 0;
    session.run(120, rest);
    assert!(session.apart() < 0.006, "{}", session.apart());
    // The host never saw most of it, and decides.
    assert!(session.games[0].x() < 3.0, "{}", session.games[0].x());
}

#[test]
fn pause_disabling_and_destroying_have_their_results() {
    let mut session = Session::played(&decided(), 2, FAR);
    session.run(30, |_| right(1.0));
    session.run(30, rest);
    let x = session.games[0].x();
    // The playing game pauses: nothing runs, nothing is sent.
    session.games[1].tell(json!({"scale": 0.0}));
    session.run(1, rest);
    for _ in 0..40 {
        session.run(1, |_| right(1.0));
        let sends = |command: &NetCommand| matches!(command, NetCommand::Input { .. });
        assert!(!session.games[1].sent.iter().any(sends));
    }
    assert_eq!([session.games[0].x(), session.games[1].x()], [x, x]);
    session.games[1].tell(json!({"scale": 1.0}));
    session.run(1, rest);
    session.run(1, |_| right(1.0));
    assert!((session.games[1].x() - x - 0.1).abs() < 1.0e-3);
    session.run(60, rest);
    assert_eq!(session.apart(), 0.0);
    // At half speed two games still agree: a tick is a whole tick.
    session.games[1].tell(json!({"scale": 0.5}));
    session.run(31, |_| right(1.0));
    session.run(60, rest);
    assert_eq!(session.apart(), 0.0);
    assert!((session.games[0].x() - x - 3.2).abs() < 0.02);
    // The host pauses: the player goes on for two seconds, then waits.
    session.games[0].tell(json!({"scale": 0.0}));
    session.run(200, |_| right(-1.0));
    let stopped = session.games[1].x();
    session.run(5, |_| right(-1.0));
    assert_eq!(session.games[1].x(), stopped);
    session.games[0].tell(json!({"scale": 1.0}));
    session.run(90, rest);
    assert!(session.apart() < 0.006, "{}", session.apart());
    // Switched off on the host: no step runs there, and it comes back.
    session.games[0].tell(json!({"enable": false}));
    session.run(60, |_| right(1.0));
    session.games[0].tell(json!({"enable": true}));
    session.run(90, rest);
    assert!(session.apart() < 0.006, "{}", session.apart());
    // Destroyed on the host: its inputs are dropped, and Play goes on.
    session.games[0].tell(json!({"destroy": true}));
    session.run(20, |_| right(1.0));
    assert!(session.games[0]
        .runtime
        .object_translation("player")
        .is_none());
}

#[test]
fn a_game_whose_host_is_gone_goes_on_by_itself() {
    let mut session = Session::played(&decided(), 2, FAR);
    session.run(30, |_| right(1.0));
    let x = session.games[1].x();
    session.games[1].inbox.push(NetEvent::Status {
        status: NetStatus::Offline,
        id: None,
        error: Some("the host closed the session".into()),
    });
    let game = &mut session.games[1];
    game.step(&right(1.0));
    assert!((game.x() - x - 0.1).abs() < 1.0e-3);
    assert_eq!(game.corrections(), None);
    assert!(!game
        .sent
        .iter()
        .any(|command| matches!(command, NetCommand::Input { .. })));
}

#[test]
fn an_error_in_another_games_step_ends_nobodys_tick() {
    // It fails in the host's game only.
    let walk = WALK.replace(
        "state.vy = state.grounded",
        "if input.jump.held then error('no jumping') end\n    state.vy = state.grounded",
    );
    let scene = scene_with(json!({"host_decides": true}), &walk, Vec::new());
    let mut session = Session::new(&scene, 2, FAR);
    session.games[1] = Game::new(&decided(), 2, &[1]);
    session.games[0].tell(json!({"owner": 2}));
    session.run(60, rest);
    session.run(30, |_| jump());
    session.run(60, rest);
    let logs = &session.games[0].logs;
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(
        logs[0].starts_with("player: a step of peer 2 was left out: "),
        "{logs:?}"
    );
    assert!(logs[0].contains("no jumping"), "{logs:?}");
    assert!(session.apart() < 0.006, "{}", session.apart());
}

#[test]
fn a_hitch_of_the_host_costs_one_correction_and_no_lasting_delay() {
    let mut session = Session::played(&decided(), 2, PERFECT);
    // How far the player's game is ahead while it walks, in ticks.
    let ahead = |session: &mut Session, way: f64| {
        session.run(30, |_| right(way));
        (session.apart() / 0.1).round() as i32
    };
    let before = ahead(&mut session, 1.0);
    for hitch in 0..4 {
        let way = if hitch % 2 == 0 { -1.0 } else { 1.0 };
        // 300 ms in which the host does not tick, but hears.
        for _ in 0..18 {
            session.tick_without_host(&right(way));
        }
        assert!(ahead(&mut session, way) >= before + 10, "hitch {hitch}");
        session.run(60, |_| right(way));
        let after = ahead(&mut session, way);
        assert!(after <= before + 6, "hitch {hitch}: {before}, then {after}");
        session.run(60, rest);
        assert!(session.apart() < 0.006, "hitch {hitch}");
    }
}

/// A hat on the player whose collider is 5 units to its right.
fn hat() -> Value {
    let mut hat = block("hat", [5.0, 3.0, 0.0], [0.1, 0.1, 0.1], "sensor");
    hat["parent"] = json!("player");
    hat
}

/// Turns and goes as far as the mouse says.
const LOOK: &str = r#"return {
  on_predict = function(state, input, dt, host)
    state.vx = (state.vx or 0) + input.look[2]
    state.rotation[2] = state.rotation[2] - input.look[1] * 0.003
    state.translation[1] = state.translation[1] + state.vx
  end,
}"#;

fn look(number: u64, by: [f32; 2]) -> NetEvent {
    NetEvent::Input {
        from: 2,
        object: "player".into(),
        number,
        inputs: vec![Arc::new(PredictInput(vec![(1, InputValue::Axis2(by))]))],
    }
}

#[test]
fn no_look_of_another_game_ends_the_hosts_play() {
    let mut scene = scene_with(json!({"host_decides": true}), LOOK, vec![hat()]);
    // A camera that looks at a point eight units beside the player.
    let camera = json!({"id": "orbit", "enabled": true, "type": "camera", "view": {
        "anchor": {"type": "follow", "target_id": "player", "offset": [8.0, 0.0, 0.0]},
        "yaw": 0.0, "pitch": 0.3, "distance": 5.0, "vertical_fov_degrees": 60.0}});
    let camera = serde_json::from_value(camera).unwrap();
    scene.objects[0].components.push(camera);
    let mut host = Game::new(&scene, 1, &[2]);
    host.tell(json!({"owner": 2}));
    for _ in 0..30 {
        host.step(&ActionFrame::default());
    }
    let mut number = 0;
    let mut send = |host: &mut Game, by: [f32; 2]| {
        number += 1;
        host.inbox.push(look(number, by));
        host.step(&ActionFrame::default());
    };
    for by in [1.0e10, -1.0e10, f32::MAX, 1.0e7, 4.0e6] {
        send(&mut host, [by, 0.0]);
        send(&mut host, [0.0, by]);
    }
    assert_eq!(host.x(), 0.0);
    // The player itself would be inside the world, its hat would not, or
    // only what its camera looks at.
    send(&mut host, [0.0, 9_997.0]);
    send(&mut host, [0.0, 9_994.0]);
    assert_eq!(host.x(), 0.0);
    // Far, but all of it inside; then its speed takes it out.
    send(&mut host, [0.0, 4_000.0]);
    send(&mut host, [0.0, 0.0]);
    assert_eq!(host.x(), 8_000.0);
    for _ in 0..5 {
        send(&mut host, [0.0, 0.0]);
    }
    assert_eq!(host.x(), 8_000.0);
    let told = |host: &Game| host.logs.iter().all(|log| log.contains("was left out"));
    assert!(told(&host) && host.logs.len() < 6, "{:?}", host.logs);
    // The game goes, and what it left in the state is the host's to run.
    host.inbox.push(NetEvent::Owner {
        object: "player".into(),
        peer: 1,
    });
    for _ in 0..5 {
        host.step(&ActionFrame::default());
    }
    assert_eq!(host.x(), 8_000.0);
    assert!(told(&host), "{:?}", host.logs);
}

#[test]
fn no_answer_of_a_changed_host_ends_the_players_play() {
    let scene = scene_with(json!({"host_decides": true}), WALK, vec![hat()]);
    let mut session = Session::played(&scene, 2, PERFECT);
    session.run(30, |_| right(1.0));
    let mut tick = 1_000_000;
    let mut answer = |game: &mut Game, state: PredictState| {
        tick += 1;
        game.inbox.push(NetEvent::Answer {
            object: "player".into(),
            tick,
            used: 0,
            state: Arc::new(state),
        });
        game.step(&right(1.0));
    };
    let game = &mut session.games[1];
    let x = game.x();
    // Outside the world, by itself or with its hat.
    for (translation, rotation) in [
        ([20_000.0, 0.0, 0.0], [0.0; 3]),
        ([9_998.0, 0.52, 0.0], [0.0; 3]),
        ([0.0; 3], [0.0, 1.0e10, 0.0]),
    ] {
        answer(game, PredictState::at(translation, rotation));
    }
    assert!((game.x() - x - 0.3).abs() < 0.01, "none was taken");
    // At the end of the world: the player's own steps go no further.
    answer(game, PredictState::at([9_994.95, 0.52, 0.0], [0.0; 3]));
    for _ in 0..30 {
        game.step(&right(1.0));
    }
    assert!((9_990.0..=9_995.0).contains(&game.x()), "{}", game.x());
    // Fields of another type than the script's.
    let mut state = PredictState::at([0.0, 0.52, 0.0], [0.0; 3]);
    let text = crate::net_predict::Plain::Text("fast".into());
    state.own.insert("vy".into(), text);
    answer(game, state);
    for _ in 0..10 {
        game.step(&right(1.0));
    }
    // The host is gone, and the player goes on from a new state.
    game.inbox.push(NetEvent::Status {
        status: NetStatus::Offline,
        id: None,
        error: None,
    });
    let x = game.x();
    for _ in 0..30 {
        game.step(&right(1.0));
    }
    assert!(game.x() > x + 2.0, "{x}, then {}", game.x());
    let logs = &game.logs;
    assert!(logs
        .iter()
        .all(|log| log.contains("left out") || log.contains("a correction stopped")));
}

#[test]
fn a_push_never_makes_a_state_too_large_to_answer() {
    let walk = WALK.replace(
        "state.vy = state.grounded",
        "state.text = {}\n    for i = 1, 7 do state.text[i] = ('x'):rep(61) end\n    state.vy = state.grounded",
    );
    let scene = scene_with(json!({"host_decides": true}), &walk, Vec::new());
    let mut session = Session::played(&scene, 2, PERFECT);
    session.run(20, |_| right(0.37));
    session.games[0].tell(json!({"push": -1.234_567_9}));
    session.run(60, |_| right(0.37));
    session.run(30, rest);
    assert!(session.apart() < 0.006, "{}", session.apart());
    let mut state = PredictState::at([-9_999.123, 1.0e-30, 0.1], [-1.234_567_8e-20; 3]);
    let field = |bytes: usize| crate::net_predict::Plain::Text("x".repeat(bytes));
    for (index, bytes) in [64, 64, 64, 64, 64, 64, 58].into_iter().enumerate() {
        state.own.insert(format!("k{index}"), field(bytes));
    }
    let bytes = serde_json::to_vec(&state).unwrap();
    assert!((560..=600).contains(&bytes.len()), "{}", bytes.len());
    assert_eq!(
        serde_json::from_slice::<PredictState>(&bytes).unwrap(),
        state
    );
}

#[test]
fn a_correction_that_takes_too_long_stops_and_the_next_answer_mends_it() {
    // About 30,000 instructions a run, so forty runs pass the limit.
    let walk = WALK.replace(
        "state.vy = state.grounded",
        "for i = 1, 15000 do local x = i * i end\n    state.vy = state.grounded",
    );
    let scene = scene_with(json!({"host_decides": true}), &walk, Vec::new());
    let line = Line {
        delay: 30,
        ..PERFECT
    };
    let mut session = Session::played(&scene, 2, line);
    session.run(120, |_| right(0.5));
    session.games[0].tell(json!({"push": -2.0}));
    session.run(120, |_| right(0.5));
    let logs = &session.games[1].logs;
    assert_eq!(
        *logs,
        ["player: a correction stopped: running the ticks again took too long"]
    );
    session.run(200, rest);
    assert!(session.apart() < 0.006, "{}", session.apart());
}

#[test]
fn without_host_decides_the_controlling_game_is_still_believed() {
    let scene = scene_with(json!({}), WALK, Vec::new());
    let mut session = Session::played(&scene, 2, PERFECT);
    session.run(30, |_| right(1.0));
    let commands = session.games.iter().flat_map(|game| &game.sent);
    for command in commands {
        assert!(!matches!(
            command,
            NetCommand::Input { .. } | NetCommand::Answer { .. } | NetCommand::Decides { .. }
        ));
    }
    session.run(60, rest);
    assert!((session.games[1].x() - 3.0).abs() < 0.01);
    assert!((session.games[0].x() - session.games[1].x()).abs() < 1.0e-5);
}

#[test]
fn a_state_reads_back_what_it_wrote_and_nothing_else() {
    let read = |text: &str| serde_json::from_str::<PredictState>(text);
    let text = r#"[[1,2.5,0],[0,0,0],{"a":[1,"x",true],"b":{"c":0.1}}]"#;
    assert_eq!(serde_json::to_string(&read(text).unwrap()).unwrap(), text);
    let long = format!(r#"[[0,0,0],[0,0,0],{{"a":"{}"}}]"#, "x".repeat(65));
    let many = format!("[[0,0,0],[0,0,0],{{\"a\":[{}1]}}]", "1,".repeat(32));
    for bad in [
        "[]",
        "[[0,0,0]]",
        "[[0,0],[0,0,0]]",
        "[[0,0,1e99],[0,0,0]]",
        "[[0,0,20000],[0,0,0]]",
        "[[0,0,0],[0,20000,0]]",
        r#"[[0,0,0],[0,0,0],{"a":null}]"#,
        r#"[[0,0,0],[0,0,0],{"a":{"b":{"c":{"d":1}}}}]"#,
        r#"[[0,0,0],[0,0,0],{"rotation":1}]"#,
        r#"[[0,0,0],[0,0,0],{},1]"#,
        &long,
        &many,
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

#[test]
fn input_runs_read_back_what_they_wrote_and_nothing_else() {
    use crate::net_predict::InputRuns;
    let button = InputValue::Button {
        held: true,
        pressed: true,
        released: false,
    };
    let walk = PredictInput(vec![(2, InputValue::Axis(-0.25))]);
    let jump = PredictInput(vec![(0, button), (1, InputValue::Axis2([3.0, 0.5]))]);
    let runs = InputRuns(vec![walk.clone(), walk, jump, PredictInput::default()]);
    let text = serde_json::to_string(&runs).unwrap();
    assert_eq!(text, r#"[[2,[2,-0.25]],[1,[0,"3"],[1,[3,0.5]]],[1]]"#);
    let read = |text: &str| InputRuns::read(&serde_json::from_str(text).unwrap());
    assert_eq!(read(&text), Some(runs));
    for bad in [
        "[]",
        "{}",
        "[[0]]",
        "[[17]]",
        "[[9],[8]]",
        "[1]",
        "[[1,[2]]]",
        "[[1,[2,\"8\"]]]",
        "[[1,[-1,1]]]",
        "[[1,[2,1e99]]]",
        "[[1,[2,[1]]]]",
        "[[1,[70000,1]]]",
        "[[-1]]",
    ] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
#[ignore = "prints the time to run 10 and 30 ticks again"]
fn cost_of_running_ticks_again() {
    let mut session = Session::played(&decided(), 2, PERFECT);
    session.run(10, |_| right(1.0));
    let game = &session.games[1];
    let input = PredictInput(vec![(2, InputValue::Axis(1.0))]);
    game.engine.with_step(&game.runtime, "player", |step| {
        for ticks in [10, 30] {
            let mut times: Vec<f64> = (0..400)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let mut state = PredictState::at([0.0, 0.52, 0.0], [0.0; 3]);
                    for _ in 0..ticks {
                        state = step(&state, &input).state;
                    }
                    start.elapsed().as_secs_f64() * 1.0e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "{ticks} ticks: median {:.3} ms, 95% {:.3} ms",
                times[200], times[380]
            );
        }
    });
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!("debug build: {}, load {load}", cfg!(debug_assertions));
}
