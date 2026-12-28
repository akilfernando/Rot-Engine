//! The 2D platformer sample in the player: the runner starts on the one-way
//! ledge, whose switch removes the gate's tiles; it drops through the ledge,
//! jumps back up through it, then lands, runs, jumps onto a platform and
//! takes a coin. Its Z stays exactly 0, and the same input gives the same
//! path every run.
use super::{step_with_input, PlayerApp};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
use std::{fs, path::Path};

fn button(pressed: bool) -> ActionValue {
    ActionValue::Button(ButtonState {
        held: pressed,
        pressed,
        released: false,
    })
}

fn frame(move_x: f64, jump: bool) -> ActionFrame {
    input(move_x, jump, false)
}

fn input(move_x: f64, jump: bool, drop: bool) -> ActionFrame {
    let mut frame = ActionFrame::default();
    frame
        .0
        .insert("move_x".into(), ActionValue::Axis1d { value: move_x });
    frame.0.insert("jump".into(), button(jump));
    frame.0.insert("drop".into(), button(drop));
    frame
}

fn sample() -> rot_app::Runtime<PlayerApp> {
    let (scene, assets, _temp) = baked();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Platformer 2D".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

/// The sample scene with its scripts, as a build holds it, and its assets.
fn baked() -> (ComponentScene, rot_assets::AssetStore, tempfile::TempDir) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/platformer-2d")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("platformer.scene.json")).unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    (scene, assets, temp)
}

fn at(runtime: &rot_app::Runtime<PlayerApp>) -> [f32; 3] {
    runtime.app().object_translation("runner").unwrap()
}

fn step(runtime: &mut rot_app::Runtime<PlayerApp>, input: ActionFrame) {
    let tick = runtime.tick();
    step_with_input(runtime, tick, input).unwrap();
    let game = runtime.app().runtime.as_ref().unwrap();
    assert_eq!(at(runtime)[2], 0.0, "the runner left its plane");
    assert_eq!(
        game.component_transforms().unwrap()[1].rotation,
        [0.0; 3],
        "the runner turned"
    );
}

/// Vertices of the gate's tiles in the frame drawn now; 0 once removed.
fn gate(runtime: &rot_app::Runtime<PlayerApp>) -> usize {
    let game = runtime.app().runtime.as_ref().unwrap();
    game.draw_frame()
        .generated_meshes()
        .get("tilemap.gate-tiles")
        .map_or(0, |mesh| mesh.vertices.len())
}

/// Start on the ledge, drop through it, jump back up through it.
fn ledge_path(runtime: &mut rot_app::Runtime<PlayerApp>) -> Vec<[f32; 3]> {
    let mut path = Vec::new();
    for _ in 0..90 {
        step(runtime, frame(0.0, false));
        path.push(at(runtime));
    }
    step(runtime, input(0.0, false, true));
    for _ in 0..90 {
        step(runtime, frame(0.0, false));
        path.push(at(runtime));
    }
    step(runtime, frame(0.0, true));
    for _ in 0..120 {
        step(runtime, frame(0.0, false));
        path.push(at(runtime));
    }
    path
}

#[test]
fn platformer_2d_runner_drops_through_and_jumps_up_onto_the_one_way_ledge_the_same_way_twice() {
    let mut runtime = sample();
    let before = gate(&runtime);
    assert_eq!(before, 8 * 4, "the gate starts as 8 tiles");
    let path = ledge_path(&mut runtime);
    // On the ledge: its top is y -0.85, the runner's centre 0.6 above.
    let start = path[89];
    assert!(
        (start[1] + 0.25).abs() < 0.05,
        "starts on the ledge: {start:?}"
    );
    assert_eq!(start[0], -6.5);
    assert_eq!(
        gate(&runtime),
        0,
        "the switch on the ledge removed the gate"
    );
    // Dropped through to the ground, top y -2.5.
    let ground = path[179];
    assert!(
        (ground[1] + 1.9).abs() < 0.05,
        "dropped to the ground: {ground:?}"
    );
    // Jumped up through the ledge from below and landed on it again.
    let peak = path[180..].iter().map(|at| at[1]).fold(f32::MIN, f32::max);
    assert!(peak > 0.5, "rose past the ledge: {peak}");
    let back = path[299];
    assert!((back[1] + 0.25).abs() < 0.05, "back on the ledge: {back:?}");
    // The same input takes the same path to the bit.
    assert_eq!(path, ledge_path(&mut sample()));
}

#[test]
fn platformer_2d_sample_lands_runs_jumps_onto_a_platform_and_takes_a_coin() {
    let mut runtime = sample();
    let coins = |runtime: &rot_app::Runtime<PlayerApp>| {
        ["coin-1", "coin-2", "coin-3"]
            .into_iter()
            .filter(|id| runtime.app().object_translation(id).is_some())
            .count()
    };
    assert_eq!(coins(&runtime), 3);
    // Settles on the ledge, then drops to the ground: feet on its top at
    // y -2.5, centre 0.6 above.
    for _ in 0..30 {
        step(&mut runtime, frame(0.0, false));
    }
    step(&mut runtime, input(0.0, false, true));
    for _ in 0..90 {
        step(&mut runtime, frame(0.0, false));
    }
    let landed = at(&runtime);
    assert!((landed[1] + 1.9).abs() < 0.05, "resting height {landed:?}");
    assert_eq!(landed[0], -6.5, "no input, no drift");

    // Runs right under input until Platform 1 stops it.
    for _ in 0..80 {
        step(&mut runtime, frame(1.0, false));
    }
    let run = at(&runtime);
    assert!(run[0] > -2.0, "ran right: {run:?}");

    // Keep running and jump near Platform 1 (its left edge is at x 0.5), keep
    // going until over it, then stop pushing and fall onto it.
    let mut jumped = false;
    for _ in 0..300 {
        let now = at(&runtime);
        let jump = !jumped && now[0] > -0.4;
        jumped |= jump;
        let over = jumped && now[0] > 1.2;
        step(&mut runtime, frame(if over { 0.0 } else { 1.0 }, jump));
    }
    // The coin on Platform 1 sits above x 2, past where the runner stopped.
    for _ in 0..60 {
        step(&mut runtime, frame(1.0, false));
    }
    let up = at(&runtime);
    assert!(jumped);
    assert!(
        (up[1] - 0.1).abs() < 0.1 && up[0] > 0.5,
        "standing on Platform 1: {up:?}"
    );
    assert_eq!(coins(&runtime), 2, "the coin on Platform 1 was taken");
}

/// One tick of the camera run: the active camera, its reason and blend
/// seconds, its pose's eye, the 2D Camera's own eye and the runner.
type CameraTick = (String, String, Option<f64>, [f32; 3], [f32; 3], [f32; 3]);

fn camera_tick(game: &rot_behavior::Runtime) -> CameraTick {
    let frame = game.draw_frame();
    let active = frame.active_camera().expect("an active camera");
    let follow = game
        .camera_pose_by_id("camera-camera")
        .unwrap()
        .expect("the 2D Camera");
    (
        active.component_id.clone(),
        format!("{:?}", active.reason),
        frame.camera_blend().map(|blend| blend.seconds),
        frame.camera_pose().expect("a camera pose").eye,
        follow.eye,
        game.object_translation("runner").unwrap(),
    )
}

fn game(runtime: &rot_app::Runtime<PlayerApp>) -> &rot_behavior::Runtime {
    runtime.app().runtime.as_ref().unwrap()
}

/// Wait on the ledge, then push right to the Back Room, jumping whenever
/// the runner is stopped. Where it stops past a platform's edge, so the
/// runner's ground check misses and it cannot jump, back up and jump on
/// the way. Wait inside, then walk back out to the left. Returns each
/// tick's cameras and the input given.
fn camera_run() -> (Vec<CameraTick>, Vec<ActionFrame>) {
    let mut runtime = sample();
    let mut ticks = vec![camera_tick(game(&runtime))];
    let mut inputs = Vec::new();
    let mut give = |runtime: &mut rot_app::Runtime<PlayerApp>, input: ActionFrame| {
        inputs.push(input.clone());
        step(runtime, input);
        ticks.push(camera_tick(game(runtime)));
    };
    for _ in 0..90 {
        give(&mut runtime, frame(0.0, false));
    }
    let (mut last, mut stopped, mut back) = (f32::MIN, 0, 0);
    for _ in 0..1200 {
        let now = at(&runtime);
        stopped = if now[0] - last < 0.01 { stopped + 1 } else { 0 };
        last = now[0];
        let input = if back > 0 {
            back -= 1;
            frame(if back > 0 { -1.0 } else { 1.0 }, back == 0)
        } else if stopped >= 12 {
            (back, stopped) = (24, 0);
            frame(-1.0, false)
        } else {
            frame(1.0, stopped >= 5)
        };
        give(&mut runtime, input);
        if at(&runtime)[0] > 23.0 {
            break;
        }
    }
    for _ in 0..30 {
        give(&mut runtime, frame(0.0, false));
    }
    for _ in 0..90 {
        give(&mut runtime, frame(-1.0, false));
    }
    (ticks, inputs)
}

#[test]
fn platformer_2d_camera_follows_inside_the_level_bounds_and_the_back_room_shows_its_camera() {
    let (ticks, inputs) = camera_run();
    // 8 high at 16:9: half the view is 7.11 by 4. Bounds x -9..27, y -3.5..6.5.
    let half = [4.0 * 1.777_777_8_f32, 4.0];
    let inside = |eye: [f32; 3]| {
        eye[0] - half[0] >= -9.0 - 1e-3
            && eye[0] + half[0] <= 27.0 + 1e-3
            && eye[1] - half[1] >= -3.5 - 1e-3
            && eye[1] + half[1] <= 6.5 + 1e-3
    };
    for (tick, (_, _, _, _, follow, _)) in ticks.iter().enumerate() {
        assert!(inside(*follow), "tick {tick}: {follow:?}");
        assert_eq!(follow[2], 10.0, "tick {tick}: the camera kept its depth");
    }
    // At the start the runner is near the left end: the view rests on it.
    let (camera, _, blend, eye, _, runner) = &ticks[0];
    assert_eq!(camera, "camera-camera");
    assert_eq!(*blend, None);
    assert!(
        (eye[0] - (-9.0 + half[0])).abs() < 1e-4,
        "{eye:?} {runner:?}"
    );
    assert!(
        (eye[1] - (runner[1] + 1.0)).abs() < 1e-4,
        "{eye:?} {runner:?}"
    );
    // Across the middle of the level the view keeps up with the runner.
    let middle: Vec<_> = ticks
        .iter()
        .filter(|tick| (6.0..16.0).contains(&tick.5[0]))
        .collect();
    assert!(middle.len() > 30);
    for (_, _, _, _, follow, runner) in &middle {
        assert!((follow[0] - runner[0]).abs() < 2.5, "{follow:?} {runner:?}");
    }
    // Entering the Back Room shows Room Camera with its 0.5 s Blend In.
    let entered = ticks
        .iter()
        .position(|tick| tick.0 == "room-camera-camera")
        .expect("the runner reached the Back Room");
    let (_, reason, blend, eye, _, runner) = &ticks[entered];
    assert_eq!(reason, "CameraArea");
    assert_eq!(*blend, Some(0.5));
    assert_eq!(*eye, [23.0, -1.0, 10.0]);
    assert!(
        (21.0..26.0).contains(&runner[0]) && (-2.5..-0.5).contains(&runner[1]),
        "inside the box: {runner:?}"
    );
    assert!(ticks[..entered]
        .iter()
        .all(|tick| tick.0 == "camera-camera"));
    // Leaving gives the 2D Camera back with the area's Blend Out.
    let left = entered
        + ticks[entered..]
            .iter()
            .position(|tick| tick.0 == "camera-camera")
            .expect("the runner left the Back Room");
    let (_, reason, blend, eye, follow, runner) = &ticks[left];
    assert_eq!(reason, "PreferredTie");
    assert_eq!(*blend, Some(0.5));
    assert_eq!(eye, follow);
    assert!(runner[0] < 21.0 + 0.3, "{runner:?}");
    // The same input gives the same cameras every run.
    assert_eq!(camera_run().0, ticks);
    // Editor Play steps the same scene in the behaviour engine directly, at
    // the same tick (behavior_worker.rs): the same input gives the same
    // cameras there too.
    let (scene, _assets, _temp) = baked();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(camera_tick(&editor), ticks[0], "editor Play at the start");
    for (tick, input) in inputs.iter().enumerate() {
        engine.step_with_input(&mut editor, input).unwrap();
        assert_eq!(
            camera_tick(&editor),
            ticks[tick + 1],
            "editor Play at tick {}",
            tick + 1
        );
    }
}

/// One tick of the ramp run: the runner, its sprite's sorting key and the
/// Foreground layer's.
type LayerTick = ([f32; 3], i32, i32);

fn layer_tick(game: &rot_behavior::Runtime) -> LayerTick {
    let frame = game.draw_frame();
    let sprites = frame.sprites().expect("sprite orders");
    let key = |material: &str| sprites.get(material).map_or(0, |draw| draw.sorting_order);
    (
        game.object_translation("runner").unwrap(),
        key("sprite.runner-sprite"),
        key("tilemap.level-tiles#2"),
    )
}

/// Wait on the ledge, then push right past the Foreground pillar the way
/// the camera run does.
fn ramp_run() -> (Vec<LayerTick>, Vec<ActionFrame>) {
    let mut runtime = sample();
    let mut ticks = vec![layer_tick(game(&runtime))];
    let mut inputs = Vec::new();
    let mut give = |runtime: &mut rot_app::Runtime<PlayerApp>, input: ActionFrame| {
        inputs.push(input.clone());
        step(runtime, input);
        ticks.push(layer_tick(game(runtime)));
    };
    // The switch on the ledge opens the gate while the runner stands on it.
    for _ in 0..90 {
        give(&mut runtime, frame(0.0, false));
    }
    // As in the camera run: where the runner stops past a platform's edge,
    // back up and jump on the way.
    let (mut last, mut stopped, mut back) = (f32::MIN, 0, 0);
    for _ in 0..1200 {
        let now = at(&runtime);
        stopped = if now[0] - last < 0.01 { stopped + 1 } else { 0 };
        last = now[0];
        let input = if back > 0 {
            back -= 1;
            frame(if back > 0 { -1.0 } else { 1.0 }, back == 0)
        } else if stopped >= 12 {
            (back, stopped) = (24, 0);
            frame(-1.0, false)
        } else {
            frame(1.0, stopped >= 5)
        };
        give(&mut runtime, input);
        if at(&runtime)[0] > 20.5 {
            break;
        }
    }
    (ticks, inputs)
}

#[test]
fn platformer_2d_runner_climbs_the_ramp_and_passes_behind_the_foreground_the_same_in_editor_play() {
    let (ticks, inputs) = ramp_run();
    // The Ramp's Polygon Collider rises 1 in 2 from (7, -2.5) to (13, 0.5).
    // On it the runner's centre stays 0.6 to 0.9 above the slope (a box's
    // corner rests on it). From where it first lands on the ramp to the
    // top it stays there every tick, so it walks up rather than jumps.
    let slope = |x: f32| -2.5 + (x - 7.0) * 0.5;
    let on_ramp = |runner: &[f32; 3]| {
        (7.0..13.0).contains(&runner[0])
            && (slope(runner[0]) + 0.55..slope(runner[0]) + 0.95).contains(&runner[1])
    };
    let landed = ticks
        .iter()
        .position(|tick| on_ramp(&tick.0))
        .expect("the runner reached the ramp");
    let climb: Vec<_> = ticks[landed..]
        .iter()
        .take_while(|tick| tick.0[0] < 12.5)
        .collect();
    assert!(climb.len() > 20, "{} ticks on the ramp", climb.len());
    for (runner, ..) in &climb {
        assert!(on_ramp(runner), "on the ramp: {runner:?}");
    }
    assert!(climb.last().unwrap().0[0] > climb[0].0[0] + 2.0, "climbed");
    // Over the top it stands on Platform 2, whose top is y 0.5.
    assert!(
        ticks
            .iter()
            .any(|tick| (13.2..15.8).contains(&tick.0[0]) && (tick.0[1] - 1.1).abs() < 0.05),
        "walked onto Platform 2"
    );
    // At the pillar the Foreground layer draws over the runner.
    let behind: Vec<_> = ticks
        .iter()
        .filter(|tick| (19.0..20.0).contains(&tick.0[0]))
        .collect();
    assert!(!behind.is_empty(), "reached the pillar");
    for (runner, sprite, front) in &behind {
        assert!(
            sprite < front,
            "behind the pillar: {runner:?} {sprite} {front}"
        );
    }
    // Editor Play steps the same scene in the behaviour engine and takes the
    // same path with the same draw order, tick by tick.
    let (scene, _assets, _temp) = baked();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(layer_tick(&editor), ticks[0]);
    for (tick, input) in inputs.iter().enumerate() {
        engine.step_with_input(&mut editor, input).unwrap();
        assert_eq!(
            layer_tick(&editor),
            ticks[tick + 1],
            "editor Play at tick {}",
            tick + 1
        );
    }
}

/// The runner's clip index (0 idle, 1 run), frame and whether it plays.
fn runner_sprite(game: &rot_behavior::Runtime) -> (Option<usize>, u32, bool) {
    let state = game.sprite_states().expect("sprite states")["runner-sprite"];
    (state.clip, state.frame, state.playing)
}

#[test]
fn platformer_2d_runner_stands_idle_and_runs_moving_the_same_in_the_player_and_editor_play() {
    let mut runtime = sample();
    let start = runner_sprite(game(&runtime));
    assert_eq!(start, (Some(0), 0, true), "idle plays from the start");
    // A second still, a second running right, then still again.
    let mut inputs = vec![frame(0.0, false); 60];
    inputs.extend(vec![frame(1.0, false); 60]);
    inputs.extend(vec![frame(0.0, false); 30]);
    let mut shown = Vec::new();
    for input in &inputs {
        step(&mut runtime, input.clone());
        shown.push(runner_sprite(game(&runtime)));
    }
    let only = |ticks: &[(Option<usize>, u32, bool)], clip, frames: std::ops::Range<u32>| {
        for (tick, &(shown, frame, playing)) in ticks.iter().enumerate() {
            assert!(
                shown == Some(clip) && frames.contains(&frame) && playing,
                "tick {tick}: {shown:?} {frame}"
            );
        }
        for frame in frames {
            assert!(
                ticks.iter().any(|tick| tick.1 == frame),
                "{frame}: {ticks:?}"
            );
        }
    };
    // Idle ping-pongs over 0-3 at 4 a second; running loops 4-7 at 12.
    only(&shown[..60], 0, 0..4);
    only(&shown[62..120], 1, 4..8);
    assert!(at(&runtime)[0] > -6.4, "it moved right: {:?}", at(&runtime));
    assert!(shown[125..]
        .iter()
        .all(|&(clip, frame, _)| clip == Some(0) && frame < 4));
    // Editor Play steps the same scene in the behaviour engine and shows
    // the same frames tick by tick.
    let (scene, _assets, _temp) = baked();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runner_sprite(&editor), start);
    for (tick, input) in inputs.iter().enumerate() {
        engine.step_with_input(&mut editor, input).unwrap();
        assert_eq!(
            runner_sprite(&editor),
            shown[tick],
            "editor Play tick {tick}"
        );
    }
}

/// The texture transform of the Decoration layer's torches in the frame
/// drawn now; none while they show their first frame.
fn torch(game: &rot_behavior::Runtime) -> Option<[f32; 4]> {
    let id = rot_scene::tilemap::Tilemap::animated_draw_id("level-tiles", 1, 0);
    game.draw_frame().sprites()?.get(&id)?.uv_transform
}

#[test]
fn platformer_2d_torches_play_their_frames_the_same_in_the_player_and_editor_play() {
    let mut runtime = sample();
    let level = |game: &rot_behavior::Runtime| {
        let id = rot_scene::tilemap::Tilemap::animated_draw_id("level-tiles", 1, 0);
        game.draw_frame().generated_meshes().get(&id).cloned()
    };
    // Both torches are one draw of two cells, built with the first frame.
    let mesh = level(game(&runtime)).expect("the torches' draw");
    assert_eq!(mesh.vertices.len(), 2 * 4);
    assert_eq!(torch(game(&runtime)), None, "the first frame at the start");
    let mut ticks = Vec::new();
    for _ in 0..60 {
        step(&mut runtime, frame(0.0, false));
        ticks.push(torch(game(&runtime)));
        assert!(std::sync::Arc::ptr_eq(
            &mesh,
            &level(game(&runtime)).unwrap()
        ));
    }
    // Eight frames a second at 60 ticks: four frames in turn, each held 7
    // or 8 ticks, and back to the first after half a second.
    let mut shown = ticks.clone();
    shown.dedup();
    assert_eq!(shown.len(), 8, "{shown:?}");
    assert_eq!(shown[0], None);
    assert_eq!(shown[4], None, "the fifth change is the first frame again");
    assert_eq!(shown[1..4].iter().filter(|uv| uv.is_some()).count(), 3);
    // Editor Play steps the same scene in the behaviour engine: the same
    // frames on the same ticks.
    let (scene, _assets, _temp) = baked();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    let played: Vec<_> = (0..60)
        .map(|_| {
            engine
                .step_with_input(&mut editor, &frame(0.0, false))
                .unwrap();
            torch(&editor)
        })
        .collect();
    assert_eq!(played, ticks);
}
