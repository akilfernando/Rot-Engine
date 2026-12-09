//! The Animation Clips sample in a player built from its project files:
//! three clip files shared by coins, platforms and doors, a door a script
//! opens, and a coin from a prefab, matching the same scene run as in
//! editor Play at chosen ticks.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, PrefabSource, RuntimePrefab, ScriptFile};
use rot_scene::Transform;
use std::collections::BTreeMap;
use std::{fs, path::Path};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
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

/// The sample scene with its script, prefab and clip files baked in, as a
/// build cooks it.
fn baked() -> (tempfile::TempDir, rot_assets::AssetStore, ComponentScene) {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/animation-clips");
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_json(fs::File::open(example.join("clips.scene.json")).unwrap())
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
    let (prefabs, issues) = assets.read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in prefabs {
        let source = PrefabSource::read_json(&file.bytes).unwrap();
        let prefab = RuntimePrefab::new(&file.id, source.scene().clone()).unwrap();
        scene.runtime_prefabs.insert(file.id.clone(), prefab);
    }
    let (clips, issues) = assets.read_project_animation_clips();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(clips.len(), 3, "Spin, Bob and Open");
    for file in clips {
        let clip = rot_scene::animation_clip::AnimationClip::read_json(&file.bytes).unwrap();
        scene.animation_clips.insert(file.id, clip);
    }
    scene.validate().unwrap();
    (temp, assets, scene)
}

/// Every object's local pose by ID.
fn poses(scene: &ComponentScene, transforms: &[Transform]) -> BTreeMap<String, Transform> {
    scene
        .objects
        .iter()
        .zip(transforms)
        .map(|(object, transform)| (object.id.clone(), transform.clone()))
        .collect()
}

/// The same objects in the same poses. The player sums its tick time in
/// another order than the behaviour engine alone, which moves the last
/// bit of a float, so poses match within 1e-4.
fn same(built: &BTreeMap<String, Transform>, play: &BTreeMap<String, Transform>, tick: usize) {
    assert_eq!(
        built.keys().collect::<Vec<_>>(),
        play.keys().collect::<Vec<_>>(),
        "tick {tick}"
    );
    for (id, pose) in built {
        let other = &play[id];
        let pairs = [
            (pose.translation, other.translation),
            (pose.rotation, other.rotation),
            (pose.scale, other.scale),
        ];
        for (a, b) in pairs {
            for axis in 0..3 {
                assert!(
                    (a[axis] - b[axis]).abs() < 1e-4,
                    "tick {tick} {id}: {pose:?} vs {other:?}"
                );
            }
        }
    }
}

#[test]
fn animation_clips_sample_built_matches_play_including_a_coin_from_a_prefab() {
    let (_temp, assets, scene) = baked();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Animation Clips".into(),
        Box::new(scene.clone()),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut built = rot_app::Runtime::new(app, dt).unwrap();
    built.reset().unwrap();
    // Editor Play steps the same scene in the behaviour engine.
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let mut play = engine.reset_component(&scene, 0).unwrap();

    let checks = [1, 30, 60, 90, 120, 179, 240, 300, 360];
    let mut spawned_coin = None;
    let mut door_a_open = None;
    for tick in 1..=360 {
        built.step().unwrap();
        engine.step(&mut play).unwrap();
        let game = built.app().runtime.as_ref().unwrap();
        let built_poses = poses(
            game.component_scene().unwrap(),
            game.component_transforms().unwrap(),
        );
        let play_poses = poses(
            play.component_scene().unwrap(),
            play.component_transforms().unwrap(),
        );
        if checks.contains(&tick) {
            same(&built_poses, &play_poses, tick);
        }
        if door_a_open.is_none() && built_poses["door-a"].translation[1] > 1.5 {
            door_a_open = Some(tick);
        }
        if spawned_coin.is_none() {
            spawned_coin = game
                .component_scene()
                .unwrap()
                .objects
                .iter()
                .find(|object| {
                    object.name == "Coin" && !matches!(object.id.as_str(), "coin-a" | "coin-b")
                })
                .map(|object| (tick, object.id.clone()));
        }
    }
    // The ball lands on the pad and the script opens door A.
    let opened = door_a_open.expect("door A opened");
    assert!(
        (20..120).contains(&opened),
        "door A opened on tick {opened}"
    );
    let (built_poses, play_poses) = {
        let game = built.app().runtime.as_ref().unwrap();
        (
            poses(
                game.component_scene().unwrap(),
                game.component_transforms().unwrap(),
            ),
            poses(
                play.component_scene().unwrap(),
                play.component_transforms().unwrap(),
            ),
        )
    };
    same(&built_poses, &play_poses, 360);
    // Each door slides up 2.6 from where it stands and stays open.
    for door in ["door-a", "door-b"] {
        assert!(
            (built_poses[door].translation[1] - 4.1).abs() < 1e-3,
            "{door}"
        );
    }
    // The coin from the prefab spins from its own pose like the placed two.
    let (tick, id) = spawned_coin.expect("a coin from the Coin prefab");
    assert!(tick > opened, "{tick} after {opened}");
    let spin = |id: &str| built_poses[id].rotation[1];
    assert!(
        spin(&id) > 0.0 && spin(&id) < std::f32::consts::TAU,
        "{}",
        spin(&id)
    );
    assert!(spin("coin-a") > 0.0 && (spin("coin-a") - spin("coin-b")).abs() < 1e-5);
    // The two platforms share Bob at different speeds from their own heights.
    assert_ne!(
        built_poses["platform-a"].translation[1] - 0.3,
        built_poses["platform-b"].translation[1] - 1.0
    );
}
