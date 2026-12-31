//! Scripts that load by address do the same in editor Play and in a build.
use super::addressed_test::{ogre_project, set_address};
use super::cli_build_test::{headless, player_fixture};
use super::scene_part_test::{empty, object, script};
use super::*;
use crate::scene_editor::{play_checks, script_assets, PlayAddressed};
use rot_app::creation::AddressedGame;
use rot_behavior::part_assets::AssetFiles;
use rot_behavior::{Engine, Limits, LoadedState};
use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};

const DIRECTOR: &str = r#"
local ogre, again, gone, model
return { on_update = function(_, _, _, host)
    local tick = host.frame()
    if tick == 1 then
        host.log(table.concat(host.assets.list(), " "))
        ogre = host.assets.load("enemies/ogre", function(asset)
            host.log(tick .. " " .. asset.kind)
            model = host.spawn(asset.prefab, {
                translation = { 1, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
            })
        end)
        again = host.assets.load("enemies/ogre", function() host.log("again") end)
        host.assets.load("room/floor", function(floor) host.log(floor.id) floor:release() end)
        host.assets.load("enemies/orc", function(_, problem) host.log(problem) end)
    end
    if tick == 35 then again:release() end
    if tick == 40 then ogre:release() end
    if tick == 45 then host.save.objects("models", { model }) end
    if tick == 50 then host.destroy(model) end
    if tick == 70 then
        gone = host.assets.load("room/floor", function() host.log("never") end)
    end
    if tick == 75 then gone:release() end
    if tick == 105 then assert(host.save.restore("models")) end
end }"#;

/// What one tick shows: the logs, the names, and what is loaded.
pub(super) type Tick = (Vec<String>, Vec<String>, Vec<(String, LoadedState)>);

/// Each tick, and the most bytes that were loaded at a time.
fn play(mut engine: Engine, scene: &ComponentScene, ticks: usize) -> (Vec<Tick>, u64) {
    let mut run = engine.reset_component(scene, 0).unwrap();
    let (mut seen, mut most) = (Vec::new(), 0);
    for _ in 0..ticks {
        engine.step(&mut run).unwrap();
        let logs = run.take_script_logs().into_iter().map(|log| log.message);
        let objects = &run.component_scene().unwrap().objects;
        let names = objects.iter().map(|object| object.name.clone()).collect();
        let loaded = run.loaded_assets();
        most = most.max(loaded.iter().map(|asset| asset.bytes).sum());
        let loaded = loaded.into_iter();
        let loaded = loaded.map(|asset| (asset.address, asset.state)).collect();
        seen.push((logs.collect(), names, loaded));
    }
    (seen, most)
}

/// As the editor's worker starts Play.
pub(super) fn in_the_editor(
    scene: &ComponentScene,
    store: &AssetStore,
    ticks: usize,
) -> (Vec<Tick>, u64) {
    let addressed = PlayAddressed::capture(store).unwrap().unwrap();
    let (scene, _) = script_assets::resolved_with_open_scenes(scene, &[], Some(store)).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(Arc::new(store.mesh_snapshots()));
    engine.set_addressed(Some(addressed.assets));
    play(engine, &scene.unwrap(), ticks)
}

/// As the player starts the build at `folder`.
pub(super) fn in_a_build(folder: &Path, ticks: usize) -> (Vec<Tick>, u64) {
    let resources = rot_app::ResourceRoot::new(folder).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    let scene = manifest.load_runtime_scene(&resources).unwrap();
    let meshes = manifest.load_meshes(&resources).unwrap();
    let own = AssetFiles {
        meshes: meshes.keys().cloned().collect(),
        ..AssetFiles::default()
    };
    let game = AddressedGame::load(&resources).unwrap().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(Arc::new(meshes));
    engine.set_addressed(Some(game.for_scene(own)));
    play(engine, &scene.into_scene(), ticks)
}

/// The project's build, made as `rot-editor build` makes it.
pub(super) fn build(root: &Path) -> PathBuf {
    let output = root.with_extension("built");
    let player = player_fixture(root.parent().unwrap());
    headless(root, &output, false, &player).unwrap();
    output
}

#[test]
fn a_load_by_address_does_the_same_in_editor_play_and_in_a_build() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    ogre_project(&root);
    fs::write(root.join("Assets/Director.lua"), DIRECTOR).unwrap();
    fs::write(
        root.join("Assets/Director.lua.rotmeta"),
        r#"{"id":"director"}"#,
    )
    .unwrap();
    set_address(&root, "Ogre.prefab", "enemies/ogre");
    set_address(&root, "Floor.obj", "room/floor");
    let mut stage = empty("stage");
    let director = script("director", "director", BTreeMap::new());
    stage
        .objects
        .push(object("director", "Director", vec![director]));
    fs::remove_file(root.join("scene.json")).unwrap();
    stage.save_new(root.join("scene.json")).unwrap();
    let (store, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");

    let (editor, _) = in_the_editor(&stage, &store, 110);
    let (game, _) = in_a_build(&build(&root), 110);
    for (tick, (editor, game)) in editor.iter().zip(&game).enumerate() {
        assert_eq!(editor, game, "tick {}", tick + 1);
    }
    let said: Vec<_> = editor.iter().flat_map(|(logs, _, _)| logs).collect();
    assert_eq!(
        said,
        [
            "enemies/ogre room/floor",
            "No asset has the address \"enemies/orc\".",
            "1 prefab",
            "again",
            "room-mesh",
        ]
    );
    // Each at the end of a tick.
    let ogre = |state| vec![("enemies/ogre".to_owned(), state)];
    let floor = |state| vec![("room/floor".to_owned(), state)];
    let at = |tick: usize| editor[tick - 1].2.clone();
    let stands = |tick: usize| editor[tick - 1].1.contains(&"Ogre".to_owned());
    assert_eq!(at(37), ogre(LoadedState::Held), "the second load holds it");
    assert_eq!((at(47), stands(47)), (ogre(LoadedState::InUse), true));
    assert_eq!((at(69), stands(69)), (vec![], false));
    assert_eq!(at(72), floor(LoadedState::Loading));
    assert_eq!(at(77), []);
    assert_eq!((at(110), stands(110)), (ogre(LoadedState::InUse), true));
}

/// A picture that only the trail of an addressed prefab shows.
#[test]
fn a_trails_texture_comes_and_goes_with_its_addressed_prefab() {
    const LAUNCH: &str = r#"local comet
        return { on_update = function(_, _, _, host)
            if host.frame() == 1 then
                host.assets.load("comet", function(asset)
                    comet = host.spawn(asset.prefab, {
                        translation = { 0, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
                    })
                    asset:release()
                end)
            end
            if host.frame() == 40 then host.destroy(comet) end
        end }"#;
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Comets");
    ogre_project(&root);
    let assets = root.join("Assets");
    fs::write(assets.join("Launch.lua"), LAUNCH).unwrap();
    fs::write(assets.join("Launch.lua.rotmeta"), r#"{"id":"launch"}"#).unwrap();
    let file = fs::File::create(assets.join("Tail.png")).unwrap();
    let mut encoder = png::Encoder::new(file, 1, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[250, 200, 90]).unwrap();
    writer.finish().unwrap();
    let texture = {
        let (store, _) = AssetStore::open_project(&root).unwrap();
        let mut infos = store.infos();
        let tail = infos.find(|info| info.source == "Assets/Tail.png");
        tail.unwrap().id.clone()
    };
    let trail = rot_scene::ribbon::TrailRenderer {
        texture: Some(texture.clone()),
        ..Default::default()
    };
    let trail = rot_scene::component_scene::ComponentInstance {
        id: "comet-trail".into(),
        enabled: true,
        kind: Component::TrailRenderer(trail),
    };
    let mut comet = empty("comet");
    comet.objects.push(object("comet", "Comet", vec![trail]));
    let comet = rot_scene::component_scene::PrefabSource::from_selection(&comet, "comet");
    let bytes = comet.unwrap().bytes().unwrap();
    let source = "Assets/Comet.prefab";
    rot_assets::publish_project_prefab(&root, source, "comet", None, Some(&bytes)).unwrap();
    set_address(&root, "Comet.prefab", "comet");
    let mut stage = empty("stage");
    let launch = script("launch", "launch", BTreeMap::new());
    stage.objects.push(object("launch", "Launch", vec![launch]));
    fs::remove_file(root.join("scene.json")).unwrap();
    stage.save_new(root.join("scene.json")).unwrap();

    // The build has the picture, and only the comet's load brings it.
    let folder = build(&root);
    let resources = rot_app::ResourceRoot::new(&folder).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    let game = AddressedGame::load(&resources).unwrap().unwrap();
    assert!(game.textures().contains(&texture));
    let scene = manifest.load_runtime_scene(&resources).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_addressed(Some(game.for_scene(AssetFiles::default())));
    let mut run = engine.reset_component(&scene.into_scene(), 0).unwrap();
    let mut held = Vec::new();
    for _ in 0..70 {
        engine.step(&mut run).unwrap();
        let mut content = run.loaded_content();
        held.push(content.any(|content| content.files.textures.contains(&texture)));
    }
    assert!(!held[0], "not before its load");
    assert!(held[38], "while the comet is there");
    assert!(!held[69], "gone with the comet");
}

/// A Play Check runs with the addressed assets, and a changed one makes it
/// out of date though no scene names it.
#[test]
fn a_play_check_knows_the_addressed_assets() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    ogre_project(&root);
    let capture = || {
        let (store, _) = AssetStore::open_project(&root).unwrap();
        let assets = play_checks::component_check_assets(&empty("stage"), Some(&store));
        let addressed = assets.unwrap().addressed;
        addressed.map(|all| (all.identity, all.assets.starting("").len()))
    };
    assert_eq!(capture(), None);
    set_address(&root, "Ogre.prefab", "enemies/ogre");
    let (first, count) = capture().unwrap();
    assert_eq!(count, 1);
    assert_eq!(capture().unwrap().0, first);
    let rock = root.join("Assets/Rock.obj");
    let text = fs::read_to_string(&rock).unwrap();
    fs::write(&rock, text.replace("v 2 0 0", "v 4 0 0")).unwrap();
    assert_ne!(capture().unwrap().0, first, "the ogre throws the rock");
}

/// `examples/content/model-gallery`, built and played.
#[test]
fn model_gallery_sample_shows_twenty_models_with_two_in_memory() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/model-gallery");
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Gallery");
    crate::scene_editor::copy_canopy_sample(&sample, &root).unwrap();
    let (store, issues) = AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let ticks = 20 * 130;
    let scene = ComponentSession::open(root.join("gallery.scene.json")).unwrap();
    let (editor, one) = in_the_editor(scene.scene(), &store, ticks);
    let (game, _) = in_a_build(&build(&root), ticks);
    assert!(editor == game, "editor Play and the build differ");
    let mut shown = std::collections::BTreeSet::new();
    for (tick, (logs, names, loaded)) in game.iter().enumerate() {
        assert!(logs.is_empty(), "tick {tick}: {logs:?}");
        assert!(loaded.len() <= 2, "tick {tick}: {loaded:?}");
        let fixed = ["Stand", "Plinth", "Camera", "Sun", "HUD", "Title"];
        let models: Vec<_> = names
            .iter()
            .filter(|name| !fixed.contains(&name.as_str()))
            .collect();
        assert!(models.len() == 1 || tick < 35, "tick {tick}: {models:?}");
        shown.extend(models);
    }
    assert_eq!(shown.len(), 20, "{shown:?}");

    // The same with Load Everything on.
    let mut whole = scene.scene().clone();
    for component in whole.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::Script { binding, .. } = &mut component.kind {
            let on = rot_scene::PropertyValue::Bool(true);
            binding.properties.insert("load_everything".into(), on);
        }
    }
    let (_, everything) = in_the_editor(&whole, &store, 40);
    // The model that is read while another stands counts as nothing until its
    // tick, so the most at a time is two of this size.
    println!("{one} bytes for one, {everything} for all twenty");
    assert_eq!(one * 20, everything);
}

/// A recorded Play Check gives the same in the editor and in a Development
/// Build, and the build's own copy knows when an addressed file changed.
#[test]
fn a_play_check_is_told_on_the_same_tick_in_the_editor_and_in_a_build() {
    // The floor is loaded, released and loaded again. When the scene shows
    // it too, it is still there.
    play_check_of(&[], [35.0, 70.0]);
    play_check_of(&super::addressed_same_test::standing(), [35.0, 41.0]);
}

fn play_check_of(standing: &[rot_scene::component_scene::ObjectNode], told: [f64; 2]) {
    use rot_app::creation::component_play_check::{self, STAMP_PATH};
    use rot_behavior::play_check::{
        self, Comparison, Expectation, PlayCheck, Selection, Status, PACKAGED_PATH,
    };
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("Ogres");
    ogre_project(&root);
    let arrives = r#"local came, again = 0, 0
        return { on_update = function(pose, _, _, host)
            if host.frame() == 5 then
                host.assets.load("enemies/ogre", function() came = host.frame() end)
                host.assets.load("room/floor", function(floor) floor:release() end)
            end
            if host.frame() == 40 then
                host.assets.load("room/floor", function() again = host.frame() end)
            end
            pose.translation[1], pose.translation[2] = came, again
        end }"#;
    fs::write(root.join("Assets/Arrives.lua"), arrives).unwrap();
    let sidecar = root.join("Assets/Arrives.lua.rotmeta");
    fs::write(sidecar, r#"{"id":"arrives"}"#).unwrap();
    set_address(&root, "Ogre.prefab", "enemies/ogre");
    set_address(&root, "Floor.obj", "room/floor");
    let mut stage = empty("stage");
    let waits = script("waits", "arrives", BTreeMap::new());
    stage.objects.push(object("waits", "Waits", vec![waits]));
    stage.objects.extend_from_slice(standing);
    let path = root.join("scene.json");
    fs::remove_file(&path).unwrap();
    stage.save_new(&path).unwrap();
    let (store, _) = AssetStore::open_project(&root).unwrap();
    let session = ComponentSession::open(&path).unwrap();
    let saved = session.saved_pin().unwrap();
    let resources = play_checks::component_check_assets(saved.scene(), Some(&store)).unwrap();
    let physics = Default::default();
    let (identity, scripts) = resources.identity(&saved, &physics).unwrap();
    let case = PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "The ogre comes".into(),
        identity: identity.clone(),
        frames: vec![Default::default(); 80],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "waits".into(),
            },
            comparison: Comparison::Equals {
                expected: rot_scene::StateValue::Vec3([told[0], told[1], 0.0]),
                tolerance: None,
            },
        }],
        scene_load: None,
    };
    let scene = play_checks::component_check_runtime(
        &saved,
        scripts,
        &resources.prefabs,
        resources.actions(),
    )
    .unwrap();
    let report = play_check::run_component_with_resources(
        scene.scene(),
        &case,
        identity,
        &Default::default(),
        resources.for_run(&Arc::new(physics)),
        Arc::default(),
    );
    assert_eq!(report.status, Status::Passed, "{report:?}");

    let bytes = serde_json::to_vec_pretty(&case).unwrap();
    fs::write(play_check::sidecar_path(&path), &bytes).unwrap();
    let folder = scratch.path().join("Development");
    let player = player_fixture(scratch.path());
    let built = super::development_test::build(&root, &folder, true, &player);
    let warnings = built.warnings();
    let about = |line: &&String| line.contains("play-check");
    assert_eq!(warnings.iter().find(about), None);
    let stamp = fs::read(folder.join(STAMP_PATH)).unwrap();
    assert_eq!(fs::read(folder.join(PACKAGED_PATH)).unwrap(), bytes);
    let packaged = rot_app::ResourceRoot::new(&folder).unwrap();
    let run = || component_play_check::run(&packaged, &bytes, &stamp, Arc::default()).unwrap();
    let report = run();
    assert_eq!(report.status, Status::Passed, "{report:?}");
    if standing.is_empty() {
        let rock = folder.join("addressed/rock-mesh.rotmesh");
        fs::copy(folder.join("addressed/ogre-mesh.rotmesh"), rock).unwrap();
        assert_eq!(run().status, Status::Stale);
    }
}
