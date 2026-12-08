//! `examples/content/additive-scenes`: the Courier walks past two doors, and
//! each door loads its room beside the hub and unloads the other one.
use super::PlayerApp;
use rot_scene::component_scene::{
    scene_part_document, scene_part_key, ComponentScene, RuntimePrefab, ScriptFile,
};
use std::{fs, path::Path};

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

/// Bake the hub as the editor does for Play and builds: its rooms become
/// groups with their Lua beside the hub's own.
fn hub() -> ComponentScene {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/additive-scenes");
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("additive-sample-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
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
    let files = |scene: &ComponentScene| {
        scene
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
            .collect()
    };
    let open = |file: &str| ComponentScene::open(example.join(file)).unwrap();
    let mut hub = open("hub.scene.json");
    for file in ["workshop.scene.json", "garden.scene.json"] {
        let mut part = scene_part_document(file, open(file)).unwrap();
        part.bake_script_assets(files(&part)).unwrap();
        let key = scene_part_key(file);
        hub.runtime_prefabs
            .insert(key.clone(), RuntimePrefab::new(&key, part).unwrap());
    }
    hub.bake_script_assets(files(&hub)).unwrap();
    hub
}

fn names(run: &rot_app::Runtime<PlayerApp>) -> Vec<String> {
    run.app()
        .runtime
        .as_ref()
        .unwrap()
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .map(|object| object.name.clone())
        .collect()
}

fn translation(run: &rot_app::Runtime<PlayerApp>, name: &str) -> [f32; 3] {
    let scene = run
        .app()
        .runtime
        .as_ref()
        .unwrap()
        .component_scene()
        .unwrap();
    let id = &scene
        .objects
        .iter()
        .find(|object| object.name == name)
        .unwrap()
        .id;
    run.app().object_translation(id).unwrap()
}

/// The texts the game's UI draws this frame.
fn labels(run: &rot_app::Runtime<PlayerApp>) -> Vec<String> {
    let runtime = run.app().runtime.as_ref().unwrap();
    runtime.draw_frame().ui().map_or_else(Vec::new, |ui| {
        ui.plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .flat_map(|row| &row.elements)
            .filter_map(|element| match element {
                rot_scene::game_ui::UiElement::Text { value, .. } => Some(value.text.clone()),
                _ => None,
            })
            .collect()
    })
}

fn step_seconds(run: &mut rot_app::Runtime<PlayerApp>, seconds: f64) {
    for _ in 0..(seconds / DT.as_secs_f64()).round() as u64 {
        run.step().unwrap();
    }
}

#[test]
fn additive_scenes_sample_doors_load_and_unload_their_rooms() {
    let app = PlayerApp::from_component_scene(
        "additive-scenes".into(),
        Box::new(hub()),
        Default::default(),
        Default::default(),
        DT,
    )
    .unwrap();
    let mut run = rot_app::Runtime::new(app, DT).unwrap();
    run.reset().unwrap();
    let authored = names(&run).len();
    assert!(!names(&run).iter().any(|name| name == "garden"));

    // The Courier walks right and reaches the Garden Door first.
    step_seconds(&mut run, 3.0);
    let loaded = names(&run);
    assert!(loaded.iter().any(|name| name == "garden"), "{loaded:?}");
    assert!(loaded.iter().any(|name| name == "Garden Lawn"));
    assert!(!loaded.iter().any(|name| name == "workshop"));
    assert_eq!(loaded.len(), authored + 9, "{loaded:?}");
    assert_eq!(translation(&run, "garden"), [6.0, 0.0, -4.5], "at its spot");
    let ball = translation(&run, "Ball");
    assert!(
        ball[1] < 2.5,
        "the ball falls under the hub's gravity: {ball:?}"
    );
    // The garden's own canvas shows its label, and its Timeline flies the
    // butterfly across the lawn.
    assert_eq!(labels(&run), ["Garden"]);
    let first = translation(&run, "Butterfly");
    step_seconds(&mut run, 0.5);
    let later = translation(&run, "Butterfly");
    assert!(
        (later[0] - first[0]).abs() > 0.2 && later[1] == 1.5,
        "the Timeline moves the butterfly: {first:?} → {later:?}"
    );

    // It turns at the end of the street and walks to the Workshop Door.
    step_seconds(&mut run, 5.5);
    let swapped = names(&run);
    assert!(swapped.iter().any(|name| name == "workshop"), "{swapped:?}");
    assert!(swapped.iter().any(|name| name == "Lantern"));
    assert!(
        !swapped
            .iter()
            .any(|name| name == "garden" || name == "Ball"),
        "the garden is unloaded: {swapped:?}"
    );
    assert_eq!(swapped.len(), authored + 4, "{swapped:?}");
    assert_eq!(translation(&run, "workshop"), [-6.0, 0.0, -4.5]);
    assert!(labels(&run).is_empty(), "the garden's label went with it");
}
