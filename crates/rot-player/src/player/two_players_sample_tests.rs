//! The Two Players sample runs in a player built from its project files.
//! Its Play Check frames move two players with two gamepad slots, take
//! slot 2's pad away and bring it back; a second run ends the same. The
//! native path moves both players from one polled gamepad frame.
use super::{step_with_input, PlayerApp};
use rot_app::Application;
use rot_behavior::play_check::PlayCheck;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{
    ActionFrame, GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame, NativeInputFrame,
    PadSlotFrame,
};
use std::{fs, path::Path};

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/two-players")
}

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = example();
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
        ComponentScene::read_json(fs::File::open(example.join("players.scene.json")).unwrap())
            .unwrap();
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
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Two Players".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn players(runtime: &rot_app::Runtime<PlayerApp>) -> [[f32; 3]; 2] {
    ["player-1", "player-2"].map(|id| runtime.app().object_translation(id).unwrap())
}

fn replay(frames: &[ActionFrame]) -> Vec<[[f32; 3]; 2]> {
    let mut runtime = start();
    frames
        .iter()
        .map(|frame| {
            let tick = runtime.tick();
            step_with_input(&mut runtime, tick, frame.clone()).unwrap();
            players(&runtime)
        })
        .collect()
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn two_players_sample_moves_each_player_with_its_own_pad_and_replays_the_same() {
    let check =
        PlayCheck::decode(&fs::read(example().join("players.scene.play-check.json")).unwrap())
            .unwrap();
    let frames = check.frames;
    assert!(frames.iter().all(|frame| frame.0.contains_key("$pads")));
    let path = replay(&frames);
    // 30 ticks: pad 1 pushes right, pad 2 up, at 3 units a second.
    assert!(close(path[29][0], [-0.5, 0.0, 0.0]), "{:?}", path[29]);
    assert!(close(path[29][1], [2.0, 0.0, -1.5]), "{:?}", path[29]);
    // Pad 2 hops, then disconnects for ten ticks: player 2 stays put while
    // player 1 keeps moving.
    assert!(close(path[31][1], [2.0, 1.0, -1.5]), "{:?}", path[31]);
    assert_eq!(path[41][1], path[31][1]);
    assert!(path[41][0][0] > path[31][0][0]);
    // It comes back into slot 2 and pushes left; player 1 has stopped.
    let [one, two] = *path.last().unwrap();
    assert!(close(one, [0.1, 0.0, 0.0]), "{one:?}");
    assert!(close(two, [1.5, 1.0, -1.5]), "{two:?}");
    assert_eq!(replay(&frames), path);
}

#[test]
fn two_players_sample_reads_two_pads_from_one_native_frame() {
    let mut runtime = start();
    let mut frame = GamepadFrame {
        connected: true,
        device_changed: true,
        first_slot: Some(0),
        events: vec![GamepadEvent::Axis(GamepadAxis::LeftX, 1.0)],
        ..Default::default()
    };
    frame.slots[0] = PadSlotFrame {
        connected: true,
        changed: true,
        events: vec![],
    };
    frame.slots[1] = PadSlotFrame {
        connected: true,
        changed: true,
        events: vec![
            GamepadEvent::Axis(GamepadAxis::LeftY, -1.0),
            GamepadEvent::Button(GamepadButton::South, true),
        ],
    };
    let native = |gamepad| NativeInputFrame {
        gamepad: Some(gamepad),
        ..Default::default()
    };
    runtime
        .app_mut()
        .action_native_frame(&native(frame.clone()))
        .unwrap();
    runtime.step().unwrap();
    let quiet = GamepadFrame {
        connected: true,
        first_slot: Some(0),
        slots: frame.slots.clone().map(|slot| PadSlotFrame {
            events: vec![],
            changed: false,
            ..slot
        }),
        ..Default::default()
    };
    for _ in 0..9 {
        runtime
            .app_mut()
            .action_native_frame(&native(quiet.clone()))
            .unwrap();
        runtime.step().unwrap();
    }
    let [one, two] = players(&runtime);
    assert!(close(one, [-1.5, 0.0, 0.0]), "{one:?}");
    assert!(close(two, [2.0, 1.0, -0.5]), "{two:?}");
    // Slot 2's pad leaves: player 2 stops, player 1 does not.
    let mut gone = quiet.clone();
    gone.slots[1] = PadSlotFrame {
        connected: false,
        changed: true,
        events: vec![],
    };
    runtime
        .app_mut()
        .action_native_frame(&native(gone))
        .unwrap();
    runtime.step().unwrap();
    let [after_one, after_two] = players(&runtime);
    assert_eq!(after_two, two);
    assert!(after_one[0] > one[0]);
}
