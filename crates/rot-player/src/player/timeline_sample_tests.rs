//! The Timeline sample runs in a player built from its project files: a
//! lift and a door move, a script hears the events, and with no script a
//! lamp switches on, a chime plays, the view cuts between cameras and a
//! walker switches between two Animator states.
use super::PlayerApp;
use rot_scene::component_audio::{AudioCommand, SourceAction};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

#[test]
fn timeline_sample_raises_its_lift_and_door_and_carries_the_ball() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/timeline");
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_json(
        fs::File::open(example.join("lift-and-door.scene.json")).unwrap(),
    )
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
    let y = |runtime: &rot_app::Runtime<PlayerApp>, id: &str| {
        runtime.app().object_translation(id).unwrap()[1]
    };
    // Two loops of six seconds, sampled each tick.
    let mut lift = Vec::new();
    let mut door = Vec::new();
    let mut signal = Vec::new();
    let (mut lamp, mut camera, mut chimes) = (Vec::new(), Vec::new(), Vec::new());
    let mut walker = Vec::new();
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
        let one_shot = |c: &&AudioCommand| {
            c.source_id == "chime-audio" && matches!(c.action, SourceAction::OneShot(_))
        };
        chimes.extend(batch.iter().filter(one_shot).map(|_| tick));
        let snapshots = game.animator_snapshots();
        let snapshot = snapshots
            .iter()
            .find(|snapshot| snapshot.component_id == WALKER_ANIMATOR)
            .expect("the walker's Animator is active");
        walker.push((snapshot.current_state.clone(), snapshot.is_transitioning));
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
    assert!(
        chimes.len() == 2 && (150..=151).contains(&chimes[0]),
        "{chimes:?}"
    );
    assert_eq!(chimes[1], chimes[0] + 360, "{chimes:?}");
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
    }
}

const WALKER_ANIMATOR: &str = "model-18ed79ecd0733854-0-animator";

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
