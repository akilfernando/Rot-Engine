//! Net Sync's Sync Animator between runtimes on one thread: each tick, one
//! game's committed commands become the other's events, as the driver
//! would deliver them.
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::net_sync::NetSync;

use crate::animation_tests::build_sm_scene;
use crate::animator::RuntimeParamValue;
use crate::net::{AnimPose, NetCommand, NetEvent, NetStatus};
use crate::{Engine, Runtime};

/// The owner's script: on its own ticks it changes the Animator's
/// parameters, sets a trigger, plays a state and changes the speed. Where
/// another game owns the rig it writes nothing, or, with `meddle`, tries.
const DRIVER: &str = r#"
local t = 0
return {
  properties = { meddle = false },
  on_update = function(_, props, _, h)
    t = t + 1
    local anim = h.self:component("Animator")
    if h.net.status() == "offline" then return end
    if not h.net.is_owner(h.self) then
      if props.meddle and t % 5 == 0 then anim:set_float("speed", 9.0) end
      return
    end
    if t == 6 then anim:set_float("speed", 1.0) end
    if t == 16 then anim:set_float("speed", 0.0) end
    if t == 22 then anim:set_int("combo", 2); anim:set_trigger("attack") end
    if t == 36 then anim:play("Run", 0.25) end
    if t == 40 then anim.speed = 2.0 end
    if t == 44 then anim:set_bool("crouching", true) end
    if t == 50 then anim:set_trigger("dash") end
  end,
}"#;

/// The state machine sample with Net Sync on the rig, sending its Animator
/// four times a second: every other tick at 0.125 s a tick.
fn scene(meddle: bool) -> (ComponentScene, Engine) {
    let (mut scene, engine) = build_sm_scene(Some(DRIVER), false);
    let rig = &mut scene.objects[0];
    rig.components.push(ComponentInstance {
        id: "rig-sync".into(),
        enabled: true,
        kind: Component::NetSync(NetSync {
            send_rate: 4,
            interpolate: true,
            sync_animator: true,
            ..Default::default()
        }),
    });
    if meddle {
        for component in &mut rig.components {
            if let Component::Script { binding, .. } = &mut component.kind {
                binding
                    .properties
                    .insert("meddle".into(), rot_scene::PropertyValue::Bool(true));
            }
        }
    }
    (scene, engine)
}

struct Game {
    engine: Engine,
    runtime: Runtime,
    id: u32,
    inbox: Vec<NetEvent>,
}

impl Game {
    fn new(id: u32, meddle: bool) -> Self {
        let (scene, mut engine) = scene(meddle);
        let runtime = engine.reset_component(&scene, 0).unwrap();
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

    /// State, normalized time, transitioning, speed, the arm's X and the
    /// parameters.
    fn animator(&self) -> Seen {
        let snapshot = &self.runtime.animator_snapshots()[0];
        Seen {
            state: snapshot.current_state.clone(),
            time: snapshot.normalized_time,
            blending: snapshot.is_transitioning,
            speed: snapshot.playback_speed,
            arm: self.runtime.component_transforms().unwrap()[1].translation[0],
            params: snapshot
                .params
                .iter()
                .filter(|(_, value)| !matches!(value, RuntimeParamValue::Trigger(_)))
                .map(|(name, value)| (name.clone(), *value))
                .collect(),
            triggers: snapshot
                .params
                .iter()
                .filter(|(_, value)| matches!(value, RuntimeParamValue::Trigger(true)))
                .map(|(name, _)| name.clone())
                .collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Seen {
    state: String,
    time: f32,
    blending: bool,
    speed: f32,
    arm: f32,
    params: Vec<(String, RuntimeParamValue)>,
    triggers: Vec<String>,
}

fn anims(commands: &[NetCommand]) -> Vec<&AnimPose> {
    commands
        .iter()
        .filter_map(|command| match command {
            NetCommand::Anim { objects, .. } => Some(objects),
            _ => None,
        })
        .flatten()
        .collect()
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
            NetCommand::Anim { tick, objects } => Some(NetEvent::Anim {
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

/// Steps a host and a client `ticks` times in a fixed order, trading
/// commands; returns each tick's Animator in both and the host's sends.
fn run(meddle: bool, ticks: usize) -> (Vec<Seen>, Vec<Seen>, Vec<Vec<NetCommand>>, Vec<String>) {
    let mut host = Game::new(1, false);
    let mut client = Game::new(2, meddle);
    host.connect(&[2]);
    client.connect(&[1]);
    let (mut owner, mut follower, mut sends) = (Vec::new(), Vec::new(), Vec::new());
    let mut logs = Vec::new();
    for _ in 0..ticks {
        let sent = host.step();
        let back = client.step();
        logs.extend(
            client
                .runtime
                .take_script_logs()
                .into_iter()
                .map(|log| log.message),
        );
        client.inbox.extend(deliver(1, &sent));
        host.inbox.extend(deliver(2, &back));
        owner.push(host.animator());
        follower.push(client.animator());
        sends.push(sent);
    }
    (owner, follower, sends, logs)
}

/// Sent at the owner's tick n, an update arrives for the follower's tick
/// n + 1 and is taken over two send intervals (4 ticks) later, then runs
/// on: the follower shows the owner as it was 4 ticks before.
const LAG: usize = 4;

/// The follower's ticks that differ from the owner's `LAG` ticks earlier:
/// state, transition, speed, parameters, normalized time within 1e-5 and
/// the arm within 1e-4. No two follow each other: a difference lasts less
/// than one send interval (2 ticks).
fn compare(owner: &[Seen], follower: &[Seen]) -> Vec<usize> {
    let mut off = Vec::new();
    for (tick, seen) in follower.iter().enumerate().skip(LAG + 2) {
        let then = &owner[tick - LAG];
        let close = seen.state == then.state
            && seen.blending == then.blending
            && seen.speed == then.speed
            && seen.params == then.params
            && (seen.time - then.time).abs() <= 1e-5
            && (seen.arm - then.arm).abs() <= 1e-4;
        if !close {
            off.push(tick + 1);
        }
    }
    assert!(off.windows(2).all(|w| w[1] - w[0] > 1), "{off:?}");
    off
}

#[test]
fn a_follower_shows_the_owners_animator_two_send_intervals_behind() {
    let (owner, follower, _, logs) = run(false, 72);
    // The owner went through Run, Idle, Attack, Run at speed 2 and Dash.
    let states: Vec<&str> = owner.iter().map(|seen| seen.state.as_str()).collect();
    for state in ["Run", "Idle", "Attack", "Dash"] {
        assert!(states.contains(&state), "{states:?}");
    }
    let off = compare(&owner, &follower);
    // Each change the owner makes waits up to one send interval for the
    // next update: the follower shows it one tick later than the rest.
    assert_eq!(off, [10, 20, 26, 30, 40, 42, 44, 48, 54]);
    // A follower takes no transition of its own: its script wrote nothing
    // and no warning was written.
    assert!(logs
        .iter()
        .all(|log| !log.contains("Animator writes are ignored")));
}

#[test]
fn a_trigger_arrives_exactly_once() {
    let (owner, follower, sends, _) = run(false, 72);
    let sent: Vec<(usize, Vec<u16>)> = sends
        .iter()
        .enumerate()
        .flat_map(|(tick, commands)| {
            anims(commands)
                .into_iter()
                .filter(|pose| !pose.triggers.is_empty())
                .map(move |pose| (tick + 1, pose.triggers.clone()))
        })
        .collect();
    // "attack" (parameter 0) set on tick 22 and "dash" (3) on tick 50 each
    // went out once, with the next update.
    assert_eq!(sent, [(22, vec![0]), (50, vec![3])]);
    // The owner's transitions used them up at once.
    assert!(owner.iter().all(|seen| seen.triggers.is_empty()));
    let held: Vec<(usize, Vec<String>)> = follower
        .iter()
        .enumerate()
        .filter(|(_, seen)| !seen.triggers.is_empty())
        .map(|(tick, seen)| (tick + 1, seen.triggers.clone()))
        .collect();
    assert_eq!(
        held,
        [
            (22 + 1 + LAG, vec!["attack".to_owned()]),
            (50 + 1 + LAG, vec!["dash".to_owned()])
        ]
    );
}

#[test]
fn updates_carry_only_changes_and_an_idle_animator_sends_its_clocks_once_a_second() {
    let (_, _, sends, _) = run(false, 72);
    let updates: Vec<(usize, usize, bool)> = sends
        .iter()
        .enumerate()
        .flat_map(|(tick, commands)| {
            anims(commands)
                .into_iter()
                .map(move |pose| (tick + 1, pose.params.len(), pose.full))
        })
        .collect();
    // The first update, when the peer joined, has all three of the
    // Animator's other parameters.
    assert_eq!(updates[0], (1, 3, true));
    // Then only what changed: "speed" on 6 and 16, "combo" on 22,
    // "crouching" on 44, and none for play, the speed or a trigger.
    let changed: Vec<(usize, usize)> = updates[1..]
        .iter()
        .filter(|(_, params, _)| *params > 0)
        .map(|(tick, params, _)| (*tick, *params))
        .collect();
    assert_eq!(changed, [(6, 1), (16, 1), (22, 1), (44, 1)]);
    assert!(updates[1..].iter().all(|(_, _, full)| !full));
    // Between changes, a running Animator sends its clocks once a second
    // (8 ticks), and never more often than the send rate.
    let ticks: Vec<usize> = updates.iter().map(|(tick, ..)| *tick).collect();
    assert!(
        ticks.windows(2).all(|w| (2..=8).contains(&(w[1] - w[0]))),
        "{ticks:?}"
    );
}

#[test]
fn a_follower_script_cannot_write_its_animator_and_is_told_once() {
    let (owner, follower, _, logs) = run(true, 40);
    // The follower's own writes never show: it still matches the owner.
    compare(&owner, &follower);
    assert!(follower.iter().all(|seen| seen
        .params
        .iter()
        .all(|(_, value)| { *value != RuntimeParamValue::Float(9.0) })));
    // It wrote on ticks 5, 10, ... 40 and heard about it once.
    let warnings: Vec<&String> = logs
        .iter()
        .filter(|log| log.contains("Animator writes are ignored"))
        .collect();
    assert_eq!(
        warnings,
        ["rig: Animator writes are ignored while another game controls it with Sync Animator; check host.net.is_owner first"]
    );
}

#[test]
fn a_game_that_joins_late_gets_every_parameter_and_runs_in_step() {
    let mut host = Game::new(1, false);
    host.connect(&[]);
    for _ in 0..30 {
        host.step();
    }
    // Peer 2 joins at tick 31, when "speed" and "combo" are no longer
    // their defaults.
    let mut client = Game::new(2, false);
    host.inbox.push(NetEvent::PeerJoined(2));
    client.connect(&[1]);
    let mut owner = Vec::new();
    let mut follower = Vec::new();
    let mut first = None;
    for _ in 0..30 {
        let sent = host.step();
        let back = client.step();
        if first.is_none() {
            first = anims(&sent).first().map(|pose| (*pose).clone());
        }
        client.inbox.extend(deliver(1, &sent));
        host.inbox.extend(deliver(2, &back));
        owner.push(host.animator());
        follower.push(client.animator());
    }
    let first = first.unwrap();
    assert!(first.full);
    assert_eq!(first.params.len(), 3);
    // It matches from its first update on, apart from the one tick after
    // each change.
    compare(&owner, &follower);
}

#[test]
fn peers_stepped_in_the_same_order_give_the_same_animators_twice() {
    let (owner, follower, _, _) = run(false, 72);
    let (owner_again, follower_again, _, _) = run(false, 72);
    assert_eq!(owner, owner_again);
    assert_eq!(follower, follower_again);
}

#[test]
fn without_sync_animator_nothing_is_sent_and_nothing_follows() {
    let (mut scene, mut engine) = scene(false);
    for component in &mut scene.objects[0].components {
        if let Component::NetSync(sync) = &mut component.kind {
            sync.sync_animator = false;
        }
    }
    let mut host = Game {
        runtime: engine.reset_component(&scene, 0).unwrap(),
        engine,
        id: 1,
        inbox: Vec::new(),
    };
    host.connect(&[2]);
    for _ in 0..40 {
        assert!(anims(&host.step()).is_empty());
    }
}

#[test]
fn a_hidden_animator_stands_still_and_comes_back_as_the_owners_is() {
    use rot_scene::net_sync::SendTo;
    // The rig is sent within 10 units of the client's hero, which starts at
    // 5 and is away from 100 while the host plays most of its states.
    let (mut scene, _) = scene(false);
    for component in &mut scene.objects[0].components {
        if let Component::NetSync(sync) = &mut component.kind {
            (sync.send_to, sync.near_distance) = (SendTo::Near, 10.0);
        }
    }
    let mut hero = crate::lua_component_tests::simple_object("hero", None);
    hero.transform.translation[0] = 5.0;
    hero.components.push(ComponentInstance {
        id: "hero-sync".into(),
        enabled: true,
        kind: Component::NetSync(NetSync::default()),
    });
    scene.objects.push(hero);
    let mut games = [1, 2].map(|id| {
        let (_, mut engine) = build_sm_scene(Some(DRIVER), false);
        let runtime = engine.reset_component(&scene, 0).unwrap();
        Game {
            engine,
            runtime,
            id,
            inbox: Vec::new(),
        }
    });
    for (game, peer) in games.iter_mut().zip([2, 1]) {
        game.connect(&[peer]);
        game.inbox.push(NetEvent::Owner {
            object: "hero".into(),
            peer: 2,
        });
    }
    let [host, client] = &mut games;
    let enabled = |game: &Game| game.runtime.component_scene().unwrap().objects[0].enabled;
    let (mut hidden, mut still, mut changes) = (true, None, Vec::new());
    for tick in 1..=80u64 {
        let sent = host.step();
        client.step();
        // The driver's part: Show and Hide, and nothing while it is hidden.
        for command in &sent {
            match command {
                NetCommand::Show { peer: 2, shown } => {
                    hidden = false;
                    let events = shown.iter().cloned().map(NetEvent::Show);
                    client.inbox.extend(events);
                }
                NetCommand::Hide { peer: 2, objects } => {
                    hidden = true;
                    let events = objects.iter().cloned();
                    let events = events.map(|object| NetEvent::Hide { object });
                    client.inbox.extend(events);
                }
                _ if !hidden => client
                    .inbox
                    .extend(deliver(1, std::slice::from_ref(command))),
                _ => {}
            }
        }
        let x = if (12..56).contains(&tick) { 100.0 } else { 5.0 };
        host.inbox.push(NetEvent::Sync {
            from: 2,
            tick,
            objects: vec![crate::net::SyncPose {
                object: "hero".into(),
                translation: [x, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                velocity: None,
            }],
        });
        let on = enabled(client);
        if changes.last().is_none_or(|&(_, last)| last != on) {
            changes.push((tick, on));
            if on && tick > 20 {
                // One tick on the way, and then exactly the owner's.
                let (mut owner, seen) = (host.animator(), client.animator());
                assert_eq!(seen.state, owner.state);
                assert_eq!(seen.params, owner.params);
                owner.time -= seen.time;
                assert!(owner.time.abs() < 0.3, "{owner:?} {seen:?}");
            }
        }
        if on {
            still = None;
        } else {
            let seen = client.animator();
            assert_eq!(*still.get_or_insert(seen.clone()), seen, "tick {tick}");
        }
    }
    // Hidden until the host's word, away, and back.
    let states: Vec<bool> = changes.iter().map(|(_, on)| *on).collect();
    assert_eq!(states, [false, true, false, true], "{changes:?}");
}

#[test]
fn an_update_that_later_ones_overtook_still_counts() {
    // Triggers and Booleans go by TCP, six ticks late; clocks and numbers
    // by UDP, at once.
    let mut host = Game::new(1, false);
    let mut client = Game::new(2, false);
    host.connect(&[2]);
    client.connect(&[1]);
    let mut late: Vec<(usize, NetEvent)> = Vec::new();
    let mut pulled = Vec::new();
    for tick in 0..90 {
        let sent = host.step();
        host.inbox.extend(deliver(2, &client.step()));
        for event in deliver(1, &sent) {
            let sure = match &event {
                NetEvent::Anim { objects, .. } => objects.iter().any(|pose| {
                    let mut params = pose.params.iter();
                    !pose.full
                        && (!pose.triggers.is_empty()
                            || params.any(|(_, v)| matches!(v, crate::net::AnimValue::Bool(_))))
                }),
                _ => false,
            };
            if sure {
                late.push((tick + 6, event));
            } else {
                client.inbox.push(event);
            }
        }
        while late.first().is_some_and(|(due, _)| *due <= tick) {
            client.inbox.push(late.remove(0).1);
        }
        pulled.extend(client.animator().triggers);
    }
    assert!(late.is_empty());
    assert_eq!(pulled, ["attack", "dash"]);
    let (owner, follower) = (host.animator(), client.animator());
    assert_eq!(follower.params, owner.params);
    assert_eq!(follower.state, owner.state);
}
