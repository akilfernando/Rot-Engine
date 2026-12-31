//! The ribbons sample in the player: a beam between posts that a script
//! retargets, a runner on a script path that leaves a trail, and the loop it
//! runs on.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::particles::ParticleFrame;
use rot_scene::ribbon::CAP_POINTS;
use std::{fs, path::Path, sync::Arc};

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ribbons");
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
        ComponentScene::read_project_scene(&example.join("ribbons.scene.json")).unwrap();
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
        "Ribbons".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime.set_running(true);
    runtime
}

fn frame(runtime: &rot_app::Runtime<PlayerApp>) -> Arc<ParticleFrame> {
    let game = runtime.app().runtime.as_ref().unwrap();
    assert!(game.script_logs().is_empty(), "{:?}", game.script_logs());
    Arc::clone(game.draw_frame().particles().expect("a particle frame"))
}

/// The ribbon points of the system its object `owner` draws.
fn ribbon(frame: &ParticleFrame, owner: &str) -> Vec<[f32; 3]> {
    let system = frame
        .systems
        .iter()
        .find(|system| system.owner_id.as_deref() == Some(owner))
        .unwrap_or_else(|| panic!("{owner} draws a ribbon"));
    assert_eq!(system.count, 0, "a ribbon without particles");
    frame.trail_points[system.trail.clone().unwrap()]
        .iter()
        .map(|point| point.position)
        .collect()
}

#[test]
fn ribbons_sample_draws_the_retargeted_beam_and_the_runner_trail() {
    let mut runtime = start();
    for _ in 0..30 {
        runtime.step().unwrap();
    }
    let early = frame(&runtime);
    assert_eq!(early.systems.len(), 3, "the beam, the trail and the loop");
    // Between its round ends.
    let path = |frame: &ParticleFrame| {
        let beam = ribbon(frame, "beam");
        assert_eq!(beam.len(), 2 + 2 * CAP_POINTS);
        [beam[CAP_POINTS], beam[CAP_POINTS + 1]]
    };
    let beam = path(&early);
    // From the left post's top to near the right post's.
    assert_eq!(beam[0], [-4.0, 2.0, -2.0]);
    assert!(beam[1][0] > 3.0, "{beam:?}");
    let trail = ribbon(&early, "runner");
    assert!(trail.len() > 10, "{trail:?}");

    // After a second the beam has swept towards the far post.
    for _ in 0..90 {
        runtime.step().unwrap();
    }
    let later = frame(&runtime);
    let swept = path(&later);
    assert_eq!(swept[0], [-4.0, 2.0, -2.0]);
    assert!(swept[1][2] < beam[1][2] - 1.0, "{beam:?} {swept:?}");
    let moved = ribbon(&later, "runner");
    assert_ne!(moved[0], trail[0], "the trail follows the runner");

    // The beam's picture is there and moves; the loop meets where it began.
    let shown = |frame: &ParticleFrame| {
        let system = &frame.systems[0];
        let id = system.texture.as_deref().expect("the beam has a picture");
        let textures = runtime.app().content.loaded_textures();
        assert!(textures.contains_key(id), "{id} is loaded");
        frame.trail_alongs[system.trail_picture.unwrap().first]
    };
    assert_ne!(shown(&early), shown(&later));
    let track = ribbon(&later, "track");
    assert_eq!((track.len(), track[0]), (33, track[32]));
}
