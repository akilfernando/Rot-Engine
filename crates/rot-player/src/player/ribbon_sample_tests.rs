//! The ribbons sample in the player: a beam between posts that a script
//! retargets, a runner on a script path that leaves a trail, and the loop it
//! runs on.
use super::PlayerApp;
use rot_app::{
    creation::{CreationManifest, DESCRIPTOR_NAME},
    ResourceRoot,
};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::cooked_scene;
use rot_scene::particles::ParticleFrame;
use rot_scene::ribbon::CAP_POINTS;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

fn example() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ribbons")
}

/// The sample's assets and its scene, copied to `project` as a project whose
/// one scene is `scene.json`.
fn copy_sample(project: &Path) {
    fs::create_dir_all(project.join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), project.join("Assets").join(entry.file_name())).unwrap();
    }
    let scene = example().join("ribbons.scene.json");
    fs::copy(scene, project.join("scene.json")).unwrap();
}

/// The sample's scene with its scripts, as editor Play runs it, and its
/// textures.
fn sample() -> (ComponentScene, rot_app::TextureMap) {
    let temp = tempfile::tempdir().unwrap();
    copy_sample(temp.path());
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&temp.path().join("scene.json")).unwrap();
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
    (scene, assets.texture_snapshots())
}

fn started(app: PlayerApp) -> rot_app::Runtime<PlayerApp> {
    let mut runtime = rot_app::Runtime::new(app, rot_behavior::DEFAULT_FIXED_TICK).unwrap();
    runtime.reset().unwrap();
    runtime.set_running(true);
    runtime
}

fn start() -> rot_app::Runtime<PlayerApp> {
    let (scene, textures) = sample();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Ribbons".into(),
        Box::new(scene),
        Default::default(),
        textures,
        dt,
    );
    started(app.unwrap())
}

/// The game in `folder`, opened with what `rot-player` opens it with.
fn start_packaged(folder: &Path) -> rot_app::Runtime<PlayerApp> {
    let root = ResourceRoot::new(folder).unwrap();
    let manifest = CreationManifest::load(&root).unwrap();
    let scene = manifest.load_runtime_scene(&root).unwrap();
    let parts = manifest.part_files(&root, scene.scene()).unwrap();
    let own = parts.as_deref();
    let meshes = manifest.load_meshes_without(&root, own).unwrap();
    let textures = manifest.load_textures_without(&root, own).unwrap();
    let atlases = manifest.load_atlases(&root, &textures).unwrap();
    let app = PlayerApp::from_packed_scene(
        manifest.title.clone(),
        scene.into_scene(),
        meshes,
        textures,
        atlases,
        manifest.tick_duration(),
    );
    started(app.unwrap())
}

/// The packaged game draws on each tick what editor Play draws, and has
/// loaded every texture that its ribbons name.
fn plays_as_the_editor_does(folder: &Path) {
    let (scene, textures) = sample();
    // Editor Play's tick, which a build takes over.
    let limits = rot_behavior::Limits {
        fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
        ..Default::default()
    };
    let mut engine = rot_behavior::Engine::new(limits).unwrap();
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    let mut game = start_packaged(folder);
    let mut pictures = 0;
    for tick in 0..90 {
        engine.step(&mut editor).unwrap();
        game.step().unwrap();
        let editor = editor.draw_frame().particles().unwrap();
        let game_frame = frame(&game);
        assert_eq!(editor.systems.len(), 3, "tick {tick}");
        assert_eq!(game_frame.systems.len(), 3, "tick {tick}");
        assert!(
            editor.trail_points == game_frame.trail_points,
            "tick {tick}"
        );
        assert_eq!(editor.trail_alongs, game_frame.trail_alongs, "tick {tick}");
        for (editor, drawn) in editor.systems.iter().zip(&game_frame.systems) {
            assert_eq!(editor.owner_id, drawn.owner_id);
            assert_eq!(editor.trail, drawn.trail);
            assert_eq!(editor.texture, drawn.texture);
            assert_eq!(editor.trail_picture, drawn.trail_picture);
            assert_eq!((editor.center, editor.blend), (drawn.center, drawn.blend));
            if let Some(id) = drawn.texture.as_deref() {
                let loaded = &game.app().content.loaded_textures()[id];
                let source = &textures[id];
                assert_eq!((loaded.width, loaded.height), (source.width, source.height));
                assert_eq!(loaded.role, source.role);
                pictures += 1;
            }
        }
    }
    assert!(pictures >= 90, "a ribbon shows a texture");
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

#[test]
fn a_package_of_the_ribbons_sample_plays_as_the_editor_does() {
    let (scene, _) = sample();
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join("resources")).unwrap();
    let identity = cooked_scene::Identity {
        source: [0; 32],
        settings: [1; 32],
        dependencies: [2; 32],
    };
    let cooked = cooked_scene::encode(&scene, identity).unwrap();
    fs::write(folder.path().join("scene.rotscene"), cooked).unwrap();
    let picture = "resources/pulse.png";
    fs::copy(
        example().join("Assets/pulse.png"),
        folder.path().join(picture),
    )
    .unwrap();
    let id = "asset-9b24d7e10c6a583f7de1b05a";
    let manifest = serde_json::json!({
        "format": "rot-application", "version": 5, "title": "Ribbons",
        "game_name": "Ribbons", "scene": "scene.rotscene",
        "tick_nanos": rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64,
        "meshes": {},
        "textures": {id: picture}, "texture_roles": {id: "base_color_srgb"}
    });
    fs::write(folder.path().join(DESCRIPTOR_NAME), manifest.to_string()).unwrap();
    plays_as_the_editor_does(folder.path());
}

/// The same with the files that Build writes.
#[test]
#[ignore = "set ROT_BUILD_EDITOR to a rot-editor executable with rot-player beside it"]
fn a_build_of_the_ribbons_sample_plays_as_the_editor_does() {
    let editor = std::env::var_os("ROT_BUILD_EDITOR").expect("ROT_BUILD_EDITOR");
    let editor = PathBuf::from(editor).canonicalize().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let (project, output) = (scratch.path().join("Ribbons"), scratch.path().join("Built"));
    copy_sample(&project);
    let settings = r#"{"game_identity": {"id": "3b1f0c5e8a7d4926b0e4c1d2f3a49586"}}"#;
    fs::write(project.join(".rot-project.json"), settings).unwrap();
    let built = Command::new(editor)
        .args(["--build".as_ref(), project.as_os_str()])
        .args(["--out".as_ref(), output.as_os_str()])
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DISPLAY")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&built.stderr);
    assert!(built.status.success(), "{}: {said}", built.status);
    plays_as_the_editor_does(&output);
}
