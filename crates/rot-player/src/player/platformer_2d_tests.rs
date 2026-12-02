//! The 2D platformer sample in the player: the runner lands, runs, jumps onto
//! a platform and takes a coin, and its Z stays exactly 0.
use super::{step_with_input, PlayerApp};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
use std::{fs, path::Path};

fn frame(move_x: f64, jump: bool) -> ActionFrame {
    let mut frame = ActionFrame::default();
    frame
        .0
        .insert("move_x".into(), ActionValue::Axis1d { value: move_x });
    frame.0.insert(
        "jump".into(),
        ActionValue::Button(ButtonState {
            held: jump,
            pressed: jump,
            released: false,
        }),
    );
    frame
}

#[test]
fn platformer_2d_sample_lands_runs_jumps_onto_a_platform_and_takes_a_coin() {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/platformer-2d");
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
        ComponentScene::read_json(fs::File::open(example.join("platformer.scene.json")).unwrap())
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
        "Platformer 2D".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();

    let at =
        |runtime: &rot_app::Runtime<PlayerApp>| runtime.app().object_translation("runner").unwrap();
    let rotation = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        game.component_transforms().unwrap()[1].rotation
    };
    let coins = |runtime: &rot_app::Runtime<PlayerApp>| {
        ["coin-1", "coin-2", "coin-3"]
            .into_iter()
            .filter(|id| runtime.app().object_translation(id).is_some())
            .count()
    };
    let step = |runtime: &mut rot_app::Runtime<PlayerApp>, input: ActionFrame| {
        let tick = runtime.tick();
        step_with_input(runtime, tick, input).unwrap();
        let z = at(runtime)[2];
        assert_eq!(z, 0.0, "the runner left its plane");
        assert_eq!(rotation(runtime), [0.0; 3], "the runner turned");
    };

    assert_eq!(coins(&runtime), 3);
    // Lands on the ground: feet on its top at y -2.5, centre 0.6 above.
    for _ in 0..90 {
        step(&mut runtime, frame(0.0, false));
    }
    let landed = at(&runtime);
    assert!((landed[1] + 1.9).abs() < 0.05, "resting height {landed:?}");
    assert_eq!(landed[0], -6.0, "no input, no drift");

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
