//! `examples/content/save-objects`: the ball knocks the stack over and
//! leaves a Marker; Save keeps them, and after the game quits and starts
//! again Load puts the crates, the ball and the Marker back.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, PrefabSource, RuntimePrefab, ScriptFile};
use rot_scene::game_ui::UiInput;
use rot_support::save_data::SaveStore;
use std::path::Path;

type Run = rot_app::Runtime<PlayerApp>;

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

fn ticks(seconds: f64) -> u64 {
    (seconds / DT.as_secs_f64()).round() as u64
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

/// The sample scene with its scripts and the Marker prefab baked in, as a
/// build cooks it.
fn baked() -> ComponentScene {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/save-objects");
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example.join("crates.scene.json")).unwrap();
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
    let (prefabs, issues) = assets.read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in prefabs {
        let source = PrefabSource::read_json(&file.bytes).unwrap();
        let prefab = RuntimePrefab::new(&file.id, source.scene().clone()).unwrap();
        scene.runtime_prefabs.insert(file.id.clone(), prefab);
    }
    scene.validate().unwrap();
    scene
}

/// Start the game with `store` as its save folder.
fn start(store: &SaveStore) -> Run {
    let mut app = PlayerApp::from_component_scene(
        "save-objects".into(),
        Box::new(baked()),
        Default::default(),
        Default::default(),
        DT,
    )
    .unwrap();
    app.set_save_store(store.clone());
    let mut run = rot_app::Runtime::new(app, DT).unwrap();
    run.reset().unwrap();
    run
}

fn game(run: &Run) -> &rot_behavior::Runtime {
    run.app().runtime.as_ref().unwrap()
}

fn step(run: &mut Run, count: u64) {
    for _ in 0..count {
        run.step().unwrap();
    }
}

fn click(run: &mut Run, button: &str) {
    run.app_mut()
        .dispatch_game_ui(UiInput::Click(button.into()), Default::default())
        .unwrap();
    step(run, 1);
}

fn status(run: &Run) -> Option<String> {
    game(run)
        .draw_frame()
        .ui()?
        .overrides
        .get("status-ui_text")?
        .text
        .as_deref()
        .map(str::to_owned)
}

/// The crates' and the ball's positions, and each Marker's, by name.
fn layout(run: &Run) -> Vec<(String, [f32; 3])> {
    let scene = game(run).component_scene().unwrap();
    let transforms = game(run).component_transforms().unwrap();
    scene
        .objects
        .iter()
        .zip(transforms)
        .filter(|(object, _)| object.tags.iter().any(|tag| tag == "level"))
        .map(|(object, transform)| (object.name.clone(), transform.translation))
        .collect()
}

fn same(a: &[(String, [f32; 3])], b: &[(String, [f32; 3])]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((name, at), (other, there))| {
            name == other && at.iter().zip(there).all(|(x, y)| (x - y).abs() < 0.02)
        })
}

#[test]
fn save_objects_sample_keeps_the_knocked_stack_and_marker_across_a_restart() {
    let saves = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&saves.path().canonicalize().unwrap(), "Save Objects").unwrap();

    let mut run = start(&store);
    step(&mut run, 1);
    let stacked = layout(&run);
    assert_eq!(stacked.len(), 7, "six crates and the ball: {stacked:?}");
    click(&mut run, "load");
    assert_eq!(status(&run).as_deref(), Some("Nothing saved yet"));

    click(&mut run, "throw");
    step(&mut run, ticks(5.0));
    let knocked = layout(&run);
    let top = knocked
        .iter()
        .find(|(name, _)| name == "Crate 6")
        .unwrap()
        .1;
    assert!(top[1] < 1.5, "the top crate fell: {top:?}");
    assert!(knocked.iter().any(|(name, _)| name == "Marker"));
    click(&mut run, "save");
    assert_eq!(status(&run).as_deref(), Some("Saved 8 objects"));
    let saved = layout(&run);
    assert!(game(&run).flush_saves().is_empty());
    drop(run);

    // The next launch starts with the stack up and no Marker; Load puts
    // the knocked crates, the ball and the Marker back.
    let mut again = start(&store);
    step(&mut again, 1);
    assert!(same(&layout(&again), &stacked), "{:?}", layout(&again));
    click(&mut again, "load");
    assert_eq!(status(&again).as_deref(), Some("Loaded the save"));
    // Both layouts are read one physics step after the state was saved or
    // put back.
    assert!(
        same(&layout(&again), &saved),
        "{:?}\n{saved:?}",
        layout(&again)
    );
    step(&mut again, 1);
}
