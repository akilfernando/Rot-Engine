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
    runtime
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
