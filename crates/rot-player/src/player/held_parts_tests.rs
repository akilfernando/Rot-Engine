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

/// The game as its package holds it. The walker is near the part for the
/// ticks from 5 to 200, and runs `also` in each.
fn game(also: &str) -> (tempfile::TempDir, rot_app::Runtime<PlayerApp>) {
    let folder = tempfile::tempdir().unwrap();
    let plate = b"v -1 0 -1\nv -1 0 1\nv 1 0 1\nv 1 0 -1\nf 1 2 3\nf 1 3 4\n";
    fs::write(folder.path().join("plate.obj"), plate).unwrap();
    fs::write(folder.path().join("hum.wav"), wav()).unwrap();
    let clip = serde_json::json!({
        "format": "rot-clip", "version": 1, "duration": 2.0,
        "tracks": [{"node": "Arm", "property": "translation", "interpolation": "linear",
            "times": [0.0, 2.0], "values": [[0.0, 0.0, 0.0], [0.0, 4.0, 0.0]]}]
    });
    let clip = serde_json::to_vec(&clip).unwrap();
    fs::write(folder.path().join("lift.json"), clip).unwrap();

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
    let part = scene_part_document(FILE, yard).unwrap();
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

    let manifest: rot_app::creation::CreationManifest = serde_json::from_value(serde_json::json!({
        "format": "rot-application", "version": 7, "title": "Yard",
        "scene": "world.scene.json", "tick_nanos": DT.as_nanos() as u64,
        "meshes": {"plate": "plate.obj"}, "mesh_normal_policies": {"plate": "flat"}, "textures": {}, "texture_roles": {},
        "sounds": {"hum": "hum.wav"}, "animations": {"lift": "lift.json"},
    }))
    .unwrap();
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
