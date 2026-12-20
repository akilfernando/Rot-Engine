use super::*;
use rot_app::RumbleOutput;
use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};
use rot_scene::input::{GamepadFrame, Rumble, RumbleCommand};

const PULSE: &str = "local n=0; return {on_update=function(t,_,_,h)
    n=n+1; if n==1 then h.gamepad_rumble(0.25,1,0.5) end end}";
const WAIT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Pad {
    playback: PlayRumble,
    events: Vec<RumbleCommand>,
}

struct Recorder<'a>(&'a mut Vec<RumbleCommand>);
impl RumbleOutput for Recorder<'_> {
    fn play(&mut self, rumble: Rumble) -> bool {
        self.0.push(RumbleCommand::Start(rumble));
        true
    }
    fn stop(&mut self) {
        self.0.push(RumbleCommand::Stop);
    }
}

impl Pad {
    fn poll(&mut self, worker: &Worker, now: Instant) {
        self.frame(worker, now, true, false);
    }

    fn frame(&mut self, worker: &Worker, now: Instant, focused: bool, changed: bool) {
        self.playback.update(
            Some(worker),
            true,
            &GamepadFrame {
                connected: true,
                device_changed: changed,
                ..Default::default()
            },
            focused,
            now,
            &mut Recorder(&mut self.events),
        );
    }
}

fn pulse() -> RumbleCommand {
    RumbleCommand::Start(Rumble::new(0.25, 1.0, 0.5).unwrap())
}

fn scene(text: &str) -> ComponentScene {
    let mut base = Scene::empty("motors");
    base.objects.push(Object::cube("controller", None));
    let mut scene = ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
    scene.objects[0].components.push(ComponentInstance {
        id: "motor".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: rot_scene::BindingTarget::Object("controller".into()),
                commands: Default::default(),
                state_defaults: Default::default(),
                source_id: "buzz".into(),
                enabled: true,
                properties: Default::default(),
            },
            source_kind: None,
            movement: Default::default(),
        },
    });
    scene.script_files.insert(
        "buzz".into(),
        ScriptFile {
            asset_id: "buzz".into(),
            path: "Assets/Buzz.lua".into(),
            text: text.into(),
        },
    );
    scene
}

fn play(worker: &Worker, pulses: &Receiver<()>, key: RunKey) {
    worker.try_request(Command::Play { key }).unwrap();
    assert!(matches!(
        wait_event(worker, pulses),
        Event::State {
            state: State::Playing,
            ..
        }
    ));
}

fn wait_tick(worker: &Worker, pulses: &Receiver<()>, minimum: u64) {
    let deadline = Instant::now() + WAIT;
    while worker
        .last_good_frame()
        .is_none_or(|frame| frame.tick < minimum)
    {
        pulses
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    }
}

#[test]
fn committed_pulse_survives_quiet_ticks_once_and_expires_on_the_ui_clock() {
    let (mut worker, pulses) = worker(Limits::default());
    let key = reset_component(&mut worker, &pulses, scene(PULSE));
    play(&worker, &pulses, key);
    wait_tick(&worker, &pulses, 3);
    let mut pad = Pad::default();
    let now = Instant::now();
    pad.poll(&worker, now);
    pad.poll(&worker, now + Duration::from_millis(499));
    assert_eq!(pad.events, [pulse()]);
    pad.poll(&worker, now + Duration::from_millis(500));
    pad.poll(&worker, now + Duration::from_secs(1));
    assert_eq!(pad.events, [pulse(), RumbleCommand::Stop]);
    close(&mut worker);
}

#[test]
fn pause_stop_restart_focus_loss_and_pad_swap_end_a_live_pulse() {
    use rot_app::RumbleStop::*;
    for reason in [Paused, Stopped, SceneChanged, FocusLost, Disconnected] {
        let (mut worker, pulses) = worker(Limits::default());
        let key = reset_component(&mut worker, &pulses, scene(PULSE));
        play(&worker, &pulses, key);
        wait_tick(&worker, &pulses, 1);
        let mut pad = Pad::default();
        let now = Instant::now();
        pad.poll(&worker, now);
        assert_eq!(pad.events, [pulse()]);
        match reason {
            Paused => worker.try_request(Command::Pause { key }).unwrap(),
            Stopped => {
                worker.stop_immediate(1, 0, None).unwrap();
            }
            SceneChanged => {
                reset_component(&mut worker, &pulses, scene(PULSE));
            }
            FocusLost => pad.frame(&worker, now, false, false),
            Disconnected => pad.frame(&worker, now, true, true),
        }
        pad.poll(&worker, now);
        assert_eq!(pad.events, [pulse(), RumbleCommand::Stop], "{reason:?}");
        close(&mut worker);
    }
}

#[test]
fn revoked_in_flight_tick_cannot_start_a_motor_after_reconnection_or_stop() {
    for (early, stop) in [(true, false), (false, false), (false, true)] {
        let (mut worker, pulses) = worker(Limits::default());
        let key = reset_component(&mut worker, &pulses, scene(PULSE));
        let (entered, release) = gate(if early {
            &worker.shared.input_gate
        } else {
            &worker.shared.tick_commit_gate
        });
        play(&worker, &pulses, key);
        entered.recv_timeout(WAIT).unwrap();
        let mut pad = Pad::default();
        let now = Instant::now();
        pad.poll(&worker, now);
        if stop {
            worker.stop_immediate(1, 0, None).unwrap();
        } else {
            pad.frame(&worker, now, true, true);
        }
        release.send(()).unwrap();
        if stop {
            assert!(matches!(
                wait_event(&worker, &pulses),
                Event::State {
                    state: State::Stopped,
                    ..
                }
            ));
        } else {
            wait_tick(&worker, &pulses, 2);
        }
        pad.poll(&worker, now);
        assert!(pad.events.is_empty());
        close(&mut worker);
    }
}

#[test]
fn recording_and_play_check_replay_leave_the_pad_silent() {
    use rot_behavior::play_check as check;
    let (mut worker, pulses) = worker(Limits::default());
    let scene = scene(PULSE);
    let key = reset_component(&mut worker, &pulses, scene.clone());
    worker
        .try_request(Command::RecordPlay {
            key,
            case_bytes: 100,
            expected_physics: Default::default(),
        })
        .unwrap();
    assert!(matches!(
        wait_event(&worker, &pulses),
        Event::State {
            state: State::Playing,
            ..
        }
    ));
    wait_tick(&worker, &pulses, 2);
    let mut pad = Pad::default();
    pad.poll(&worker, Instant::now());
    assert!(pad.events.is_empty());
    worker.stop_immediate(1, 0, Some(key)).unwrap();
    let Event::State {
        stop_output: Some(output),
        ..
    } = wait_event(&worker, &pulses)
    else {
        panic!("missing recording")
    };
    let RecordingOutcome::Captured { frames, .. } = output.recording.unwrap().outcome else {
        panic!("recording interrupted")
    };
    let case = check::PlayCheck {
        format: check::FORMAT.into(),
        version: check::VERSION,
        name: "Motor".into(),
        identity: check::CheckIdentity::for_saved_scene(
            "1".repeat(64),
            &scene.actions,
            "2".repeat(64),
            16_666_667,
        )
        .unwrap(),
        expectations: vec![check::Expectation {
            select: check::Selection::Tick,
            comparison: check::Comparison::Equals {
                expected: rot_scene::StateValue::Number(frames.len() as f64),
                tolerance: None,
            },
        }],
        frames,
        scene_load: None,
    };
    let report = check::run_component(
        &scene,
        &case,
        case.identity.clone(),
        &Default::default(),
        Arc::new(AtomicBool::new(false)),
    );
    assert_eq!(report.status, check::Status::Passed, "{report:?}");
    pad.poll(&worker, Instant::now());
    assert!(pad.events.is_empty());
    close(&mut worker);
}

#[test]
fn scene_handoff_stops_the_source_motor_without_changing_run_key() {
    let (mut worker, pulses) = worker(Limits::default());
    let mut source = scene(PULSE);
    source.actions.clone_from(&input_fixture().1.actions);
    let next = ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("next")).unwrap())
        .unwrap();
    let key = worker.advance(1, 0).unwrap();
    worker.set_start_transition(
        key,
        Some(StartTransition {
            action_id: "fire".into(),
            destination_file: "Next.scene.json".into(),
            target: Ok(StartTarget {
                runtime: RuntimeScene::from_components(Box::new(next)).unwrap(),
                meshes: Default::default(),
                sounds: Default::default(),
                clips: Default::default(),
            }),
            observation: None,
            sources: None,
        }),
    );
    worker
        .try_request(Command::ResetComponent {
            key,
            scene: Arc::new(source),
            physics: Default::default(),
            meshes: Default::default(),
            sounds: Default::default(),
            clips: Default::default(),
        })
        .unwrap();
    assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
    let meta = worker.current_input_meta(key).unwrap();
    play(&worker, &pulses, key);
    wait_tick(&worker, &pulses, 1);
    let (entered, release) = gate(&worker.shared.input_gate);
    entered.recv_timeout(WAIT).unwrap();
    let now = Instant::now();
    let mut pad = Pad::default();
    pad.poll(&worker, now);
    let lease = worker.claim_input(key, meta.map_identity).unwrap();
    worker.publish_key_event(lease, InputKey::A, true).unwrap();
    release.send(()).unwrap();
    let deadline = Instant::now() + WAIT;
    while worker
        .last_good_frame()
        .is_none_or(|frame| frame.scene_visit.is_none())
    {
        pulses
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
    }
    assert_eq!(worker.current_key(), key);
    pad.poll(&worker, now);
    assert_eq!(pad.events, [pulse(), RumbleCommand::Stop]);
    close(&mut worker);
}

#[test]
fn aborted_ticks_and_supplied_steps_do_not_publish_effects() {
    let (mut worker, pulses) = worker(Limits::default());
    let key = reset_component(
        &mut worker,
        &pulses,
        scene("return {on_update=function(t,_,_,h) h.gamepad_rumble(0.5,1,1); error('abort') end}"),
    );
    play(&worker, &pulses, key);
    assert!(matches!(
        wait_event(&worker, &pulses),
        Event::Error {
            operation: Operation::Step,
            ..
        }
    ));
    let mut pad = Pad::default();
    pad.poll(&worker, Instant::now());
    let mut source = scene(PULSE);
    source.actions.clone_from(&input_fixture().1.actions);
    let key = reset_component(&mut worker, &pulses, source);
    worker
        .try_request(program(key, worker.current_input_meta(key).unwrap(), 0))
        .unwrap();
    assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
    play(&worker, &pulses, key);
    wait_tick(&worker, &pulses, 2);
    pad.poll(&worker, Instant::now());
    assert!(pad.events.is_empty());
    close(&mut worker);
}

#[test]
fn rumble_off_blocks_the_live_device_call() {
    // Only the child sees the off switch. Other tests can use the recorder.
    if std::env::var_os("ROT_GAMEPAD_RUMBLE").is_none_or(|value| value != "off") {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .env("ROT_GAMEPAD_RUMBLE", "off")
            .args([
                "--exact",
                "behavior_worker::tests::play_rumble::rumble_off_blocks_the_live_device_call",
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
        return;
    }
    let (mut worker, pulses) = worker(Limits::default());
    let key = reset_component(&mut worker, &pulses, scene(PULSE));
    play(&worker, &pulses, key);
    wait_tick(&worker, &pulses, 2);
    let mut pad = Pad::default();
    pad.poll(&worker, Instant::now());
    assert!(pad.events.is_empty());
    close(&mut worker);
}

#[test]
fn replacement_pad_only_receives_ticks_after_its_input_is_installed() {
    let (mut worker, pulses) = worker(Limits::default());
    let key = reset_component(
        &mut worker,
        &pulses,
        scene("return {on_update=function(t,_,_,h) h.gamepad_rumble(0.25,1,0.5) end}"),
    );
    let meta = worker.current_input_meta(key).unwrap();
    let (first, resume_first) = gate(&worker.shared.tick_commit_gate);
    play(&worker, &pulses, key);
    first.recv_timeout(WAIT).unwrap();
    let lease = worker.claim_input(key, meta.map_identity).unwrap();
    let (second, resume_second) = gate(&worker.shared.input_gate);
    resume_first.send(()).unwrap();
    second.recv_timeout(WAIT).unwrap();
    let mut pad = Pad::default();
    let now = Instant::now();
    pad.poll(&worker, now);
    assert_eq!(pad.events, [pulse()]);

    // Simulate a slow stop. Tick two was already in flight. Tick three
    // runs entirely between the hardware swap and native input delivery.
    struct Swapping<'a>(&'a Worker, &'a Receiver<()>, SyncSender<()>);
    impl RumbleOutput for Swapping<'_> {
        fn play(&mut self, _: Rumble) -> bool {
            panic!("started the replacement during the hotplug poll")
        }
        fn stop(&mut self) {
            self.2.send(()).unwrap();
            wait_tick(self.0, self.1, 3);
        }
    }
    let replacement = GamepadFrame {
        connected: true,
        device_changed: true,
        ..Default::default()
    };
    pad.playback.update(
        Some(&worker),
        true,
        &replacement,
        true,
        now,
        &mut Swapping(&worker, &pulses, resume_second),
    );
    let (between, resume_between) = gate(&worker.shared.tick_commit_gate);
    between.recv_timeout(WAIT).unwrap();
    assert!(worker.last_good_frame().unwrap().tick >= 3);
    worker
        .publish_native_frame(
            lease,
            &NativeInputFrame {
                gamepad: Some(replacement),
                ..Default::default()
            },
        )
        .unwrap();
    let (fresh, resume_fresh) = gate(&worker.shared.tick_commit_gate);
    resume_between.send(()).unwrap();
    fresh.recv_timeout(WAIT).unwrap();
    pad.poll(&worker, now);
    assert_eq!(pad.events, [pulse()], "old input reached the replacement");
    let (after, finish) = gate(&worker.shared.input_gate);
    resume_fresh.send(()).unwrap();
    after.recv_timeout(WAIT).unwrap();
    pad.poll(&worker, now);
    assert_eq!(pad.events, [pulse(), pulse()]);
    finish.send(()).unwrap();
    close(&mut worker);
}
