//! The Timeline sample runs in a player built from its project files: a
//! lift and a door move, a script hears the events, and with no script a
//! lamp switches on, a trimmed chime plays and fades, the view cuts between
//! cameras, a walker switches between two Animator states and then plays a
//! clip that has no state, the sun dims and a title fades in.
use super::PlayerApp;
use rot_scene::component_audio::{AudioCommand, SourceAction};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

/// The sample's scene with its scripts baked in, and its assets, read from
/// a copy of its project files.
fn sample_scene() -> (tempfile::TempDir, ComponentScene, rot_assets::AssetStore) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/timeline")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("lift-and-door.scene.json")).unwrap();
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
    (temp, scene, assets)
}

/// A player of the sample built from a copy of its project files, reset.
fn sample_player() -> (tempfile::TempDir, rot_app::Runtime<PlayerApp>) {
    let (temp, scene, assets) = sample_scene();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let mut app = PlayerApp::from_component_scene(
        "Timeline".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    app.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    (temp, runtime)
}

#[test]
fn timeline_sample_raises_its_lift_and_door_and_carries_the_ball() {
    let (_temp, mut runtime) = sample_player();
    let y = |runtime: &rot_app::Runtime<PlayerApp>, id: &str| {
        runtime.app().object_translation(id).unwrap()[1]
    };
    // Two loops of six seconds, sampled each tick.
    let mut lift = Vec::new();
    let mut door = Vec::new();
    let mut signal = Vec::new();
    let (mut lamp, mut camera, mut chimes) = (Vec::new(), Vec::new(), Vec::new());
    let (mut walker, mut feet) = (Vec::new(), Vec::new());
    for tick in 0..720 {
        runtime.step().unwrap();
        lift.push(y(&runtime, "lift"));
        door.push(y(&runtime, "door"));
        signal.push(y(&runtime, "director"));
        let game = runtime.app().runtime.as_ref().unwrap();
        let scene = game.component_scene().unwrap();
        lamp.push(scene.objects.iter().any(|o| o.id == "lamp" && o.enabled));
        camera.push(
            game.draw_frame()
                .active_camera()
                .unwrap()
                .component_id
                .clone(),
        );
        let batch = game.audio_batch().map_or(&[][..], |batch| &batch.commands);
        let chime = |c: &&AudioCommand| c.source_id == "chime-audio";
        chimes.extend(batch.iter().filter(chime).map(|c| (tick, c.action)));
        let snapshots = game.animator_snapshots();
        let snapshot = snapshots
            .iter()
            .find(|snapshot| snapshot.component_id == WALKER_ANIMATOR)
            .expect("the walker's Animator is active");
        walker.push((snapshot.current_state.clone(), snapshot.is_transitioning));
        // The leg's pose as drawn.
        let frame = game.draw_frame();
        let leg = frame
            .scene()
            .objects
            .iter()
            .position(|o| o.id == WALKER_LEFT_LEG)
            .unwrap();
        feet.push(frame.hierarchy().unwrap().matrices()[leg].to_cols_array());
        // The ball rests on the lift all the way up and down: its centre
        // is half the lift's thickness plus its radius above the lift.
        let gap = y(&runtime, "ball") - y(&runtime, "lift");
        // It is dropped from just above, so give it time to land.
        assert!(
            lift.len() < 40 || (0.6..0.85).contains(&gap),
            "tick {}: gap {gap}",
            lift.len()
        );
    }
    let close = |value: f32, wanted: f32| (value - wanted).abs() < 0.02;
    // The lift: up by 2.5 s, held to 3.5 s, down by 6 s, then again.
    assert!(close(lift[0], 0.2) && close(lift[150], 3.2) && close(lift[200], 3.2));
    assert!(
        close(lift[75], 1.7),
        "smooth is half way at half time: {}",
        lift[75]
    );
    assert!(
        close(lift[359], 0.2) && close(lift[360 + 150], 3.2),
        "it loops"
    );
    // The door: closed for a second, open by 2.5 s, shut again by 6 s.
    assert!(close(door[59], 1.5) && close(door[150], 4.3) && close(door[270], 4.3));
    // Its opening is an Overshoot curve: it rises past 4.3 and settles back.
    let peak = door[60..=150].iter().copied().fold(f32::MIN, f32::max);
    assert!(peak > 4.4, "the door passes its open height: {peak}");
    assert!(door[140] > door[150] && door[150] >= 4.3 - 1e-4);
    assert!(close(door[359], 1.5) && close(door[360 + 150], 4.3));
    // The script hears lift_up at 2.5 s and lift_down as each loop ends,
    // and raises the Director between them.
    assert_eq!((signal[149], signal[152], signal[359]), (0.0, 1.0, 1.0));
    assert_eq!(
        (signal[362], signal[360 + 149], signal[360 + 152]),
        (0.0, 0.0, 1.0)
    );
    // With no script involved: the lamp is on from 2.5 s to 3.5 s, the
    // chime plays once a loop at 2.5 s, and the view cuts to the close-up
    // at 1 s and back at 4 s.
    let on = |tick: usize| lamp[tick];
    assert!(!on(140) && on(152) && on(205) && !on(215) && on(360 + 180) && !on(719));
    // The chime is trimmed: it starts 0.05 s into the sound, rising over
    // 0.05 s to 0.8 of its volume, fades out over its last 0.15 s and stops
    // 0.3 s after it started, once a loop. The batch holds the commands as
    // the mixer gets them: a start is a fade from silence at a position.
    let kinds: Vec<(usize, String)> = chimes
        .iter()
        .map(|(tick, action)| {
            let kind = match action {
                SourceAction::Fade(fade) if fade.start.is_some() => {
                    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
                    assert!(near(fade.position, 0.05) && near(fade.seconds, 0.05));
                    assert!(near(fade.level, 0.8), "{fade:?}");
                    "play".to_owned()
                }
                SourceAction::Fade(fade) if fade.level == 0.0 => {
                    assert!((fade.seconds - 0.15).abs() < 0.02, "{fade:?}");
                    "fade out".to_owned()
                }
                SourceAction::Stop => "stop".to_owned(),
                other => format!("{other:?}"),
            };
            (*tick, kind)
        })
        .collect();
    let first = kinds[0].0;
    assert!((150..=151).contains(&first), "{kinds:?}");
    // At the end the voice stops and the source gets its own volume back
    // for its next play; the second stop is the fade's own end.
    let pass = [
        (0, "play"),
        (9, "fade out"),
        (18, "stop"),
        (18, "SetVolume(1.0)"),
        (18, "stop"),
    ];
    let expected: Vec<(usize, String)> = [0, 360]
        .into_iter()
        .flat_map(|start| pass.map(|(after, kind)| (first + start + after, kind.to_owned())))
        .collect();
    assert_eq!(kinds, expected);
    let at = |tick: usize| camera[tick].as_str();
    assert_eq!(
        (at(30), at(65), at(235), at(245)),
        (
            "camera-camera",
            "close-up-camera",
            "close-up-camera",
            "camera-camera"
        )
    );
    assert_eq!(
        (at(360 + 30), at(360 + 65)),
        ("camera-camera", "close-up-camera")
    );
    // The walker idles, walks from 1 s with a quarter-second cross-fade and
    // idles again from 4 s, in both loops.
    let state = |tick: usize| walker[tick].0.as_str();
    for start in [0, 360] {
        assert_eq!(
            (state(start + 30), state(start + 150), state(start + 300)),
            ("Idle", "Walk", "Idle"),
            "loop from tick {start}"
        );
        assert!(walker[start + 62].1, "fading into Walk");
        assert!(!walker[start + 90].1, "the fade is done");
        // From 4.5 s to 5.5 s it jumps, a clip with no state, while its
        // Animator stays in Idle underneath. The half-second jump repeats
        // within the second; Idle, two thirds of a second, would not.
        assert_eq!(state(start + 300), "Idle");
        for tick in start + 272..start + 298 {
            assert!(near(&feet[tick], &feet[tick + 30]), "tick {tick}");
        }
        assert!(
            (start + 272..start + 298).any(|tick| !near(&feet[tick], &feet[tick + 20])),
            "the leg moves while it jumps"
        );
    }
    // Each loop jumps the same, within the loop clock's rounding.
    for tick in 270..330 {
        assert!(near(&feet[tick], &feet[tick + 360]), "tick {tick}");
    }
}

/// Two drawn poses the same within float rounding.
fn near(a: &[f32; 16], b: &[f32; 16]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
}

const WALKER_ANIMATOR: &str = "model-18ed79ecd0733854-0-animator";
const WALKER_LEFT_LEG: &str = "model-18ed79ecd0733854-0-node-2";

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The sun's intensity and the title's opacity after each tick of two loops.
fn sun_and_title() -> Vec<(f32, f32)> {
    let (_temp, mut runtime) = sample_player();
    (0..720)
        .map(|_| {
            runtime.step().unwrap();
            let game = runtime.app().runtime.as_ref().unwrap();
            let frame = game.draw_frame();
            let sun = frame
                .hierarchy()
                .unwrap()
                .lighting()
                .light("sun-light")
                .unwrap()
                .intensity;
            let title = game
                .visual_overrides_snapshot()
                .and_then(|overrides| overrides.ui.get("title-text")?.color)
                .map_or(0.0, |color| color[3]);
            (sun, title)
        })
        .collect()
}

#[test]
fn timeline_sample_dims_the_sun_and_fades_the_title_in_with_no_script() {
    let seen = sun_and_title();
    let close = |value: f32, wanted: f32| (value - wanted).abs() < 1e-4;
    let sun = |tick: usize| seen[tick].0;
    // 0.85 at 0 s, smoothly down to 0.3 by 2.5 s, held to 4.5 s, then back.
    assert!(close(sun(0), 0.85), "{}", sun(0));
    assert!(close(sun(75), 0.575), "half way at half time: {}", sun(75));
    assert!(close(sun(150), 0.3), "{}", sun(150));
    assert!(close(sun(240), 0.3) && sun(330) > 0.3 && sun(330) < 0.85);
    // The title fades in over the first second and out over the last.
    let title = |tick: usize| seen[tick].1;
    assert!(close(title(0), 0.0) && close(title(30), 0.5) && close(title(60), 1.0));
    assert!(close(title(270), 1.0) && close(title(330), 0.5));
    // Each loop gives the same values, within the loop clock's rounding.
    for tick in 0..360 {
        let (first, second) = (seen[tick], seen[tick + 360]);
        assert!(
            close(first.0, second.0) && close(first.1, second.1),
            "tick {tick}"
        );
    }
    // A second player gives exactly the same values.
    assert_eq!(sun_and_title(), seen);
}

/// The title's panel dims to 0.4 from 2.5 s to 3.5 s and is back by 5 s, from
/// a Rect Transform opacity key, with no script.
#[test]
fn timeline_sample_dims_the_title_panel_from_its_opacity_key() {
    let (_temp, mut runtime) = sample_player();
    let opacity: Vec<f32> = (0..330)
        .map(|_| {
            runtime.step().unwrap();
            let game = runtime.app().runtime.as_ref().unwrap();
            game.visual_overrides_snapshot()
                .and_then(|overrides| overrides.ui.get("title-rect")?.opacity)
                .unwrap_or(1.0)
        })
        .collect();
    let close = |tick: usize, wanted: f32| (opacity[tick] - wanted).abs() < 1e-3;
    assert!(close(60, 1.0) && close(150, 1.0), "{:?}", &opacity[..160]);
    assert!(close(180, 0.7), "half way at 3 s: {}", opacity[180]);
    assert!(close(210, 0.4), "{}", opacity[210]);
    assert!(close(255, 0.7), "half way back at 4.25 s: {}", opacity[255]);
    assert!(close(300, 1.0), "{}", opacity[300]);
}

/// The door the player shows is the door the editor's Play shows: the same
/// rot-behavior engine, at the tick editor Play uses, runs the same baked
/// scene tick by tick.
#[test]
fn timeline_sample_door_overshoots_the_same_in_editor_play_and_the_player() {
    let (_temp, mut player) = sample_player();
    let (_scene_temp, scene, assets) = sample_scene();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..rot_behavior::Limits::default()
    })
    .unwrap();
    engine.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
    let mut play = engine.reset_component(&scene, 0).unwrap();
    let mut peak: f32 = 0.0;
    for tick in 0..180 {
        player.step().unwrap();
        engine.step(&mut play).unwrap();
        let shown = player.app().object_translation("door").unwrap();
        assert_eq!(
            shown,
            play.object_translation("door").unwrap(),
            "tick {tick}"
        );
        peak = peak.max(shown[1]);
    }
    assert!(peak > 4.4, "{peak}");
}
