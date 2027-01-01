//! A built game with one World Part that has a mesh, a sound and a clip of
//! its own: what is in memory before it comes, while it is there and after.
use super::super::{AudioOutput, PlayerApp};
use rot_behavior::WorldPartState;
use rot_scene::component_scene::{
    scene_part_document, scene_part_key, ComponentScene, ObjectNode, RuntimePrefab, ScriptFile,
};
use rot_scene::{Scene, Session, Transform};
use std::{collections::BTreeMap, fs, sync::Arc};

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;
const FILE: &str = "yard.scene.json";

fn empty(id: &str) -> ComponentScene {
    ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap()).unwrap()
}

fn object(id: &str, components: &[serde_json::Value]) -> ObjectNode {
    let read = |value: &serde_json::Value| serde_json::from_value(value.clone()).unwrap();
    ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: components.iter().map(read).collect(),
    }
}

/// Half a second of a square wave.
fn wav() -> Vec<u8> {
    let samples = (0..4000).flat_map(|at| {
        let level: i16 = if at / 20 % 2 == 0 { 8000 } else { -8000 };
        level.to_le_bytes()
    });
    let mut wav = b"RIFF".to_vec();
    wav.extend(8036_u32.to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data");
    wav.extend(8000_u32.to_le_bytes());
    wav.extend(samples);
    wav
}

/// Write the mesh, the sound and the clip that the bell and the rig use.
fn write_files(folder: &std::path::Path) {
    let plate = b"v -1 0 -1\nv -1 0 1\nv 1 0 1\nv 1 0 -1\nf 1 2 3\nf 1 3 4\n";
    fs::write(folder.join("plate.obj"), plate).unwrap();
    fs::write(folder.join("hum.wav"), wav()).unwrap();
    let clip = serde_json::json!({
        "format": "rot-clip", "version": 1, "duration": 2.0,
        "tracks": [{"node": "Arm", "property": "translation", "interpolation": "linear",
            "times": [0.0, 2.0], "values": [[0.0, 0.0, 0.0], [0.0, 4.0, 0.0]]}]
    });
    let clip = serde_json::to_vec(&clip).unwrap();
    fs::write(folder.join("lift.json"), clip).unwrap();
}

/// A bell that hums and a rig whose arm goes up.
fn yard() -> ComponentScene {
    let mut yard = empty("yard");
    yard.objects = vec![
        object(
            "bell",
            &[
                serde_json::json!({"id": "bell-mesh", "enabled": true, "type": "mesh_renderer",
                    "geometry": {"type": "imported", "asset": "plate"}, "material": null, "tint": [1.0, 1.0, 1.0, 1.0]}),
                serde_json::json!({"id": "bell-hum", "enabled": true, "type": "audio_source",
                    "clip": "hum", "looping": true, "play_on_start": true}),
            ],
        ),
        object(
            "rig",
            &[
                serde_json::json!({"id": "arm-lift", "enabled": true, "type": "animator",
                "binding": {"clip": "lift", "looping": true, "targets": {"Arm": "arm"}},
                "start_playback": {"type": "on_play"}, "playback_speed": 1.0}),
            ],
        ),
    ];
    let mut arm = object("arm", &[]);
    arm.parent = Some("rig".into());
    yard.objects.push(arm);
    yard
}

fn manifest(scene: &str) -> rot_app::creation::CreationManifest {
    serde_json::from_value(serde_json::json!({
        "format": "rot-application", "version": 7, "title": "Yard",
        "scene": scene, "tick_nanos": DT.as_nanos() as u64,
        "meshes": {"plate": "plate.obj"}, "mesh_normal_policies": {"plate": "flat"}, "textures": {}, "texture_roles": {},
        "sounds": {"hum": "hum.wav"}, "animations": {"lift": "lift.json"},
    }))
    .unwrap()
}

/// The game as its package holds it. The walker is near the part for the
/// ticks from 5 to 200, and runs `also` in each.
fn game(also: &str) -> (tempfile::TempDir, rot_app::Runtime<PlayerApp>) {
    let folder = tempfile::tempdir().unwrap();
    write_files(folder.path());
    let mut world = empty("world");
    let mut east = object(
        "east",
        &[
            serde_json::json!({"id": "east-part", "enabled": true, "type": "world_part",
            "scene": FILE, "size": [10.0, 10.0, 10.0], "load_distance": 10.0,
            "unload_distance": 20.0, "from": "walker"}),
        ],
    );
    east.transform.translation = [100.0, 0.0, 0.0];
    world.objects = vec![
        object(
            "walker",
            &[
                serde_json::json!({"id": "walker-script", "enabled": true, "type": "script",
                "source_kind": "asset", "binding": {"object_id": "walker", "enabled": true,
                    "source_id": "walk", "properties": {}}}),
            ],
        ),
        east,
    ];
    let part = scene_part_document(FILE, yard()).unwrap();
    let key = scene_part_key(FILE);
    let part = RuntimePrefab::new(&key, part).unwrap();
    world.runtime_prefabs.insert(key, part);
    let text = format!(
        "return {{ on_update = function(t, _, _, host)
            local f = host.frame()
            t.translation[1] = f >= 5 and f < 200 and 88 or 0
            {also}
        end }}"
    );
    let file = ScriptFile {
        asset_id: "walk".into(),
        path: "Assets/walk.lua".into(),
        text,
    };
    world
        .bake_script_assets(BTreeMap::from([("walk".to_owned(), file)]))
        .unwrap();

    let manifest = manifest("world.scene.json");
    let root = rot_app::ResourceRoot::new(folder.path()).unwrap();
    let parts = manifest.part_files(&root, &world).unwrap();
    let own = parts.as_deref();
    let meshes = manifest.load_meshes_without(&root, own).unwrap();
    let textures = manifest.load_textures_without(&root, own).unwrap();
    let sounds = manifest.load_sounds_without(&root, own).unwrap();
    let clips = manifest
        .load_clips_without(&root, &Default::default(), own)
        .unwrap();
    assert!(meshes.is_empty() && sounds.is_empty() && clips.is_empty());
    let mut app =
        PlayerApp::from_component_scene("yard".into(), Box::new(world), meshes, textures, DT)
            .unwrap();
    app.audio = AudioOutput::offline(Default::default());
    app.set_sounds(sounds);
    app.set_clips(clips);
    app.set_part_files(parts);
    let mut run = rot_app::Runtime::new(app, DT).unwrap();
    run.reset().unwrap();
    run.set_running(true);
    (folder, run)
}

/// The part's state, and which of its mesh, sound, clip and voice there are.
fn held(run: &rot_app::Runtime<PlayerApp>) -> (WorldPartState, [bool; 4]) {
    let app = run.app();
    app.content.validate().unwrap();
    let runtime = app.runtime.as_ref().unwrap();
    let seen = [
        app.content.meshes().contains_key("plate"),
        app.held_sounds().contains_key("hum"),
        runtime.clips().unwrap().contains_key("lift"),
        !app.audio.source_positions().is_empty(),
    ];
    (runtime.world_parts()[0].1, seen)
}

fn steps(run: &mut rot_app::Runtime<PlayerApp>, ticks: usize) {
    for _ in 0..ticks {
        run.step().unwrap();
        // The device's clock: a tick's worth of what it plays.
        run.app_mut().audio.render(800);
    }
}

#[test]
fn a_part_brings_its_mesh_sound_and_clip_and_takes_them_with_it() {
    let (_folder, mut run) = game("");
    assert_eq!(held(&run), (WorldPartState::Away, [false; 4]));
    assert_eq!(
        run.app().sound_facts().0["hum"],
        0.5,
        "known from the start"
    );
    steps(&mut run, 40);
    assert!(matches!(
        held(&run),
        (WorldPartState::Coming { .. }, [false, false, false, false])
    ));
    steps(&mut run, 60);
    assert_eq!(held(&run), (WorldPartState::Placed, [true; 4]));
    let mesh = Arc::downgrade(&run.app().content.meshes()["plate"]);
    let sound = Arc::downgrade(&run.app().held_sounds()["hum"]);
    assert!(run.app_mut().audio.render(800).iter().any(|at| *at != 0.0));
    steps(&mut run, 150);
    assert_eq!(held(&run), (WorldPartState::Away, [false; 4]));
    assert!(mesh.upgrade().is_none(), "the mesh is let go");
    assert!(sound.upgrade().is_none(), "the sound is let go");

    // Started again in the middle, the run begins without the part.
    run.reset().unwrap();
    run.set_running(true);
    steps(&mut run, 100);
    assert_eq!(held(&run), (WorldPartState::Placed, [true; 4]));
    run.reset().unwrap();
    run.set_running(true);
    assert_eq!(held(&run), (WorldPartState::Away, [false; 4]));
    steps(&mut run, 100);
    assert_eq!(held(&run), (WorldPartState::Placed, [true; 4]));
}

#[test]
fn an_object_that_stays_when_its_part_leaves_keeps_its_mesh_and_sound() {
    let (_folder, mut run) = game("if f == 120 then host.keep(host.find('bell')) end");
    steps(&mut run, 260);
    assert_eq!(
        held(&run),
        (WorldPartState::Away, [true, true, false, true])
    );
}

/// What stands on the stage of [`stage_of`], and where the bell is.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Empty,
    /// The stage has a yard too, so its files are the scene's own.
    WithYard,
    /// The addressed prefab brings the yard as a World Part.
    YardInPart,
}

/// A build whose stage names nothing, with the yard under an address.
/// `code` runs on the stage as `tick(host, frame)`.
fn stage(code: &str) -> (tempfile::TempDir, rot_app::Runtime<PlayerApp>) {
    stage_of(code, Stage::Empty)
}

fn stage_of(code: &str, kind: Stage) -> (tempfile::TempDir, rot_app::Runtime<PlayerApp>) {
    use rot_app::creation::{AddressedGame, AddressedList, ADDRESSED_DIRECTORY, ADDRESSED_LIST};
    use rot_behavior::addressed::AddressedAsset;
    let folder = tempfile::tempdir().unwrap();
    write_files(folder.path());
    fs::create_dir(folder.path().join(ADDRESSED_DIRECTORY)).unwrap();
    let mut documents = empty("documents");
    let mut root = object("yard", &[]);
    root.name = "Yard".into();
    let mut prefab = yard();
    let part = scene_part_key(FILE);
    if kind == Stage::YardInPart {
        // Measured from itself, so it comes with the tick after.
        root = object(
            "yard",
            &[
                serde_json::json!({"id": "yard-part", "enabled": true, "type": "world_part",
                "scene": FILE, "size": [10.0, 10.0, 10.0], "load_distance": 10.0,
                "unload_distance": 20.0, "from": "yard"}),
            ],
        );
        let scene = scene_part_document(FILE, std::mem::replace(&mut prefab, empty("yard")));
        let scene = RuntimePrefab::new(&part, scene.unwrap()).unwrap();
        documents.runtime_prefabs.insert(part.clone(), scene);
    }
    for object in &mut prefab.objects {
        object.parent.get_or_insert_with(|| "yard".into());
    }
    prefab.objects.insert(0, root);
    let prefab = RuntimePrefab::new("yard", prefab).unwrap();
    documents.runtime_prefabs.insert("yard".into(), prefab);
    let mut text = Vec::new();
    documents.write_json(&mut text).unwrap();
    fs::write(folder.path().join("documents.scene.json"), text).unwrap();
    let address = rot_assets::AddressKind::Prefab;
    let mut asset = AddressedAsset::new("places/yard".into(), address, "yard".into());
    asset.prefabs.insert("yard".into());
    asset
        .prefabs
        .extend((kind == Stage::YardInPart).then_some(part));
    asset.files.meshes.insert("plate".into());
    asset.files.sounds.insert("hum".into());
    asset.files.clips.insert("lift".into());
    let resources = manifest("documents.scene.json");
    let root = rot_app::ResourceRoot::new(folder.path()).unwrap();
    let mut list = AddressedList::new(vec![asset], BTreeMap::new(), resources);
    list.check_files(&root).unwrap();
    fs::write(folder.path().join(ADDRESSED_LIST), list.to_bytes().unwrap()).unwrap();

    let mut world = empty("stage");
    world.objects = vec![object(
        "director",
        &[
            serde_json::json!({"id": "director-script", "enabled": true, "type": "script",
            "source_kind": "asset", "binding": {"object_id": "director", "enabled": true,
                "source_id": "direct", "properties": {}}}),
        ],
    )];
    let file = ScriptFile {
        asset_id: "direct".into(),
        path: "Assets/direct.lua".into(),
        text: format!(
            "local yard
            {code}
            return {{ on_update = function(_, _, _, host) tick(host, host.frame()) end }}"
        ),
    };
    world
        .bake_script_assets(BTreeMap::from([("direct".to_owned(), file)]))
        .unwrap();
    let (mut meshes, mut sounds, mut clips) = Default::default();
    if kind == Stage::WithYard {
        world.objects.extend(yard().objects);
        let own = manifest("stage.scene.json");
        meshes = own.load_meshes(&root).unwrap();
        sounds = own.load_sounds(&root).unwrap();
        clips = own.load_clips(&root, &Default::default()).unwrap();
    }
    let mut app = PlayerApp::from_component_scene(
        "stage".into(),
        Box::new(world),
        meshes,
        BTreeMap::new(),
        DT,
    )
    .unwrap();
    app.audio = AudioOutput::offline(Default::default());
    app.set_sounds(sounds);
    app.set_clips(clips);
    app.set_addressed(AddressedGame::load(&root).unwrap())
        .unwrap();
    let mut run = rot_app::Runtime::new(app, DT).unwrap();
    run.reset().unwrap();
    run.set_running(true);
    (folder, run)
}

/// Which of the mesh, the sound, the clip and a voice there are.
fn loaded(run: &rot_app::Runtime<PlayerApp>) -> [bool; 4] {
    let app = run.app();
    app.content.validate().unwrap();
    [
        app.content.meshes().contains_key("plate"),
        app.held_sounds().contains_key("hum"),
        app.runtime
            .as_ref()
            .unwrap()
            .clips()
            .unwrap()
            .contains_key("lift"),
        !app.audio.source_positions().is_empty(),
    ]
}

#[test]
fn a_load_by_address_brings_its_files_and_the_last_object_takes_them_with_it() {
    let (_folder, mut run) = stage(
        "function tick(host, f)
            if f == 5 then
                host.assets.load('places/yard', function(asset, problem)
                    assert(not problem, problem)
                    yard = host.spawn(asset.prefab,
                        { translation = { 0, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } })
                    asset:release()
                end)
            end
            if f == 100 then host.destroy(yard) end
        end",
    );
    assert_eq!(loaded(&run), [false; 4]);
    assert_eq!(
        run.app().sound_facts().0["hum"],
        0.5,
        "known from the start"
    );
    steps(&mut run, 30);
    assert_eq!(loaded(&run), [false; 4]);
    for _ in 0..2 {
        steps(&mut run, 40);
        assert_eq!(loaded(&run), [true; 4]);
        let mesh = Arc::downgrade(&run.app().content.meshes()["plate"]);
        let sound = Arc::downgrade(&run.app().held_sounds()["hum"]);
        assert!(run.app_mut().audio.render(800).iter().any(|at| *at != 0.0));
        steps(&mut run, 60);
        assert_eq!(loaded(&run), [false; 4]);
        assert!(mesh.upgrade().is_none(), "the mesh is let go");
        assert!(sound.upgrade().is_none(), "the sound is let go");
        // Started again, the run begins without it.
        run.reset().unwrap();
        run.set_running(true);
        assert_eq!(loaded(&run), [false; 4]);
        steps(&mut run, 30);
    }
}

#[test]
fn starting_again_during_a_load_leaves_nothing_behind() {
    let (_folder, mut run) = stage(
        "function tick(host, f)
            if f == 5 then
                host.assets.load('places/yard', function(asset)
                    host.log(host.frame() .. ' ' .. asset.address)
                end)
            end
        end",
    );
    steps(&mut run, 10);
    run.reset().unwrap();
    run.set_running(true);
    assert_eq!(run.app().runtime.as_ref().unwrap().loaded_assets(), []);
    steps(&mut run, 4);
    assert_eq!(loaded(&run), [false; 4]);
    steps(&mut run, 40);
    // Held by the script, with nothing on the stage.
    assert_eq!(loaded(&run), [true, true, true, false]);
}

#[test]
fn an_object_can_name_the_sound_of_a_loaded_asset_after_its_release() {
    let (_folder, mut run) = stage(
        "function tick(host, f)
            if f == 1 then
                host.assets.load('places/yard', function(asset)
                    host.self:add_component('AudioSource',
                        { clip = 'hum', looping = true, play_on_start = true })
                    asset:release()
                end, { ticks = 1 })
            end
            if f == 60 then host.self:remove_component('AudioSource') end
        end",
    );
    steps(&mut run, 40);
    // Only the sound is used, so only it stays.
    assert_eq!(loaded(&run), [false, true, false, true]);
    steps(&mut run, 40);
    assert_eq!(loaded(&run), [false; 4]);
}

const SPAWN_AND_RELEASE: &str = "function spawned(host, asset, problem)
            assert(not problem, problem)
            yard = host.spawn(asset.prefab,
                { translation = { 0, 0, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } })
            asset:release()
        end";

/// The scene of the part is in no scene of the build. Its files stay with
/// the prefab that can place it.
#[test]
fn a_world_part_of_a_released_prefab_is_drawn_and_heard() {
    let code = format!(
        "{SPAWN_AND_RELEASE}
        function tick(host, f)
            if f == 5 then
                host.assets.load('places/yard', function(...) spawned(host, ...) end, {{ ticks = 1 }})
            end
            if f == 100 then host.destroy(yard) end
        end"
    );
    let (_folder, mut run) = stage_of(&code, Stage::YardInPart);
    steps(&mut run, 60);
    let runtime = run.app().runtime.as_ref().unwrap();
    assert_eq!(runtime.world_parts()[0].1, WorldPartState::Placed);
    assert_eq!(loaded(&run), [true; 4]);
    steps(&mut run, 70);
    assert_eq!(loaded(&run), [false; 4]);
}

/// A scene that has the files itself still names them when the script lets
/// the asset go. So the next load is told with the next tick, as in the
/// editor's Play, though the build read none of them for the load.
#[test]
fn a_load_of_what_the_scene_has_itself_is_told_as_in_the_editor() {
    let code = format!(
        "{SPAWN_AND_RELEASE}
        local function say(host)
            return function() host.log('told on ' .. host.frame()) end
        end
        function tick(host, f)
            if f == 5 then
                host.assets.load('places/yard', function(...) spawned(host, ...) end, {{ ticks = 1 }})
            end
            if f == 20 then host.destroy(yard) end
            if f == 40 then host.assets.load('places/yard', say(host)) end
        end"
    );
    for (kind, tick) in [(Stage::Empty, 70), (Stage::WithYard, 41)] {
        let (_folder, mut run) = stage_of(&code, kind);
        let mut told = Vec::new();
        for _ in 0..80 {
            steps(&mut run, 1);
            let runtime = run.app().runtime.as_ref().unwrap();
            told.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
        }
        told.dedup();
        assert_eq!(told, [format!("told on {tick}")]);
        let own = kind == Stage::WithYard;
        let read = run.app().runtime.as_ref().unwrap().loaded_assets();
        assert_eq!(read[0].bytes == 0, own, "it reads no file twice");
    }
}
