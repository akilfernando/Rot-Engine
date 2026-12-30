//! `examples/content/large-world`: the walker goes along a road through
//! twelve scenes, which come and go around the camera, and back.
use super::PlayerApp;
use rot_behavior::WorldPartState;
use rot_scene::component_scene::{
    scene_part_document, scene_part_key, Component, ComponentScene, RuntimePrefab, ScriptFile,
};
use std::{fs, path::Path};

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

/// The sample as a build holds it, every scene baked into the world. With
/// `whole`, each part is near from everywhere. The walker goes at `speed`,
/// and with `paths` asks for a path along the road in every tick.
fn sample(whole: bool, speed: f64, paths: bool) -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/large-world");
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("large-world-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let to = temp.path().join("Assets").join(entry.file_name());
        fs::copy(entry.path(), to).unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let files = |scene: &ComponentScene| {
        let ids = scene.script_asset_ids().into_iter();
        ids.map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let mut text = text.to_string();
            if paths && info.source.ends_with("walk.lua") {
                let ask = "host.nav.path(transform.translation, \
                    { transform.translation[1] + 10 * direction, 0, 0 })\n local body =";
                text = text.replacen("local body =", ask, 1);
                assert!(text.contains("nav.path"));
            }
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text,
            };
            (id.to_owned(), file)
        })
        .collect()
    };
    let open = |file: &str| ComponentScene::open(example.join(file)).unwrap();
    let mut world = open("world.scene.json");
    let mut parts = Vec::new();
    for object in &mut world.objects {
        for component in &mut object.components {
            match &mut component.kind {
                Component::WorldPart(part) => {
                    parts.push(part.scene.clone().unwrap());
                    if whole {
                        (part.load_distance, part.unload_distance) = (5000.0, 6000.0);
                    }
                }
                Component::Script { binding, .. } if object.id == "walker" => {
                    let speed = rot_scene::PropertyValue::Number(speed);
                    binding.properties.insert("speed".into(), speed);
                }
                _ => {}
            }
        }
    }
    assert_eq!(parts.len(), 12);
    for file in &parts {
        let mut part = scene_part_document(file, open(file)).unwrap();
        part.bake_script_assets(files(&part)).unwrap();
        let key = scene_part_key(file);
        let prefab = RuntimePrefab::new(&key, part).unwrap();
        world.runtime_prefabs.insert(key, prefab);
    }
    world.bake_script_assets(files(&world)).unwrap();
    let app = PlayerApp::from_component_scene(
        "large-world".into(),
        Box::new(world),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        DT,
    )
    .unwrap();
    let mut run = rot_app::Runtime::new(app, DT).unwrap();
    run.reset().unwrap();
    run
}

fn game(run: &rot_app::Runtime<PlayerApp>) -> &rot_behavior::Runtime {
    run.app().runtime.as_ref().unwrap()
}

/// Which parts are in the game, by row, and where the walker is.
fn seen(run: &rot_app::Runtime<PlayerApp>) -> (Vec<usize>, [f32; 3]) {
    let parts = game(run).world_parts().into_iter().enumerate();
    let placed = parts.filter(|(_, (_, state))| *state == WorldPartState::Placed);
    let at = run.app().object_translation("walker").unwrap();
    (placed.map(|(row, _)| row).collect(), at)
}

#[test]
fn large_world_sample_has_ground_under_the_walker_all_the_way_and_back() {
    let mut run = sample(false, 24.0, false);
    assert_eq!(seen(&run).0, [0, 1], "what is near is there at the start");
    let (mut most, mut furthest, mut ended) = (0, 0.0f32, 0);
    let (mut coins, mut walk) = (Vec::new(), Vec::new());
    for tick in 0..1401 {
        run.step().unwrap();
        let (placed, at) = seen(&run);
        // Before the first scene and after the last there is no ground.
        let here = ((at[0] + 20.0) / 40.0).floor() as usize;
        if here < 12 {
            assert!(placed.contains(&here), "tick {tick}: {at:?} on {placed:?}");
            assert!(at[1] > -0.1 && at[1] < 0.4, "tick {tick}: {at:?}");
        }
        most = most.max(placed.len());
        furthest = furthest.max(at[0]);
        if tick == 1160 || tick == 1400 {
            let scene = game(&run).component_scene().unwrap();
            let held = scene.objects.iter().filter(|object| object.name == "Coin");
            coins.push((placed.clone(), held.count()));
        }
        ended = tick;
        walk.push(at);
    }
    assert!(ended == 1400 && furthest > 440.0, "{furthest}");
    assert!(most <= 5, "{most} parts together");
    // At the far end, and where a part came back: each coin taken on the
    // way stays taken.
    assert!(!coins[0].0.contains(&8), "it was away: {coins:?}");
    let parts: Vec<_> = coins.iter().map(|(placed, _)| placed.clone()).collect();
    assert_eq!(
        coins.iter().map(|(_, held)| held).sum::<usize>(),
        0,
        "{coins:?}"
    );
    assert!(parts[0].contains(&11) && parts[1].contains(&8), "{parts:?}");
    // The same walk with every part in the game from the start.
    let mut whole = sample(true, 24.0, false);
    for (tick, at) in walk.iter().take(250).enumerate() {
        whole.step().unwrap();
        assert_eq!(seen(&whole), ((0..12).collect(), *at), "tick {tick}");
    }
}

/// The walk's ticks with and without streaming, in real time as a window
/// runs them, and what the longest ones did. Run alone:
/// `cargo test -p rot-player bench_large_world -- --ignored --nocapture`.
#[test]
#[ignore = "prints timings"]
fn bench_large_world_walk() {
    use std::time::Instant;
    for (whole, paths) in [(true, false), (false, false), (false, true)] {
        let start = Instant::now();
        let mut run = sample(whole, 8.0, paths);
        let started = start.elapsed();
        let (mut ticks, mut most) = (Vec::new(), 0);
        let mut before = (seen(&run).0, 0);
        let start = Instant::now();
        for tick in 0..3500u32 {
            std::thread::sleep((start + DT * tick).saturating_duration_since(Instant::now()));
            let start = Instant::now();
            run.step().unwrap();
            let time = start.elapsed().as_secs_f64() * 1000.0;
            let objects = game(&run).component_scene().unwrap().objects.len();
            let after = (seen(&run).0, objects);
            let what = match (after.0.len().cmp(&before.0.len()), after.1 < before.1) {
                (std::cmp::Ordering::Greater, _) => "a part came",
                (std::cmp::Ordering::Less, _) => "a part left",
                (_, true) => "a coin went",
                _ => "nothing came or went",
            };
            most = most.max(objects);
            ticks.push((time, tick, what));
            before = after;
        }
        ticks.sort_by(|a, b| b.0.total_cmp(&a.0));
        println!(
            "{}{}: start {started:.0?}, median {:.2} ms, 99% {:.2} ms, at most {most} objects",
            if whole { "whole" } else { "streamed" },
            if paths { ", a path each tick" } else { "" },
            ticks[ticks.len() / 2].0,
            ticks[ticks.len() / 100].0,
        );
        for what in [
            "a part came",
            "a part left",
            "a coin went",
            "nothing came or went",
        ] {
            let mut of: Vec<_> = ticks.iter().filter(|tick| tick.2 == what).collect();
            of.truncate(3);
            println!("  {what}: {of:.2?}");
        }
    }
}
