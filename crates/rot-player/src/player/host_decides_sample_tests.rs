//! The host-decides sample between two players on one thread over loopback.
//! Both start alike: the first hosts, and the second, which finds the port
//! taken, joins it. Hosts listen on 127.0.0.1 on a port the OS just handed
//! out; nothing announces or searches.
use std::{path::Path, time::Instant};

use rot_scene::component_scene::{
    Component, ComponentScene, PrefabSource, RuntimePrefab, ScriptFile,
};
use rot_scene::input::{ActionFrame, ActionValue};
use rot_scene::PropertyValue;

use super::{step_with_input, PlayerApp};

type Player = rot_app::Runtime<PlayerApp>;

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

fn bake(scene: &mut ComponentScene, assets: &rot_assets::AssetStore) {
    let file = |id: &str| {
        let (info, text) = assets.verify_script(id).unwrap();
        let file = ScriptFile {
            asset_id: id.to_owned(),
            path: info.source.clone(),
            text: text.to_string(),
        };
        (id.to_owned(), file)
    };
    let sources = scene.script_asset_ids().into_iter().map(file).collect();
    scene.bake_script_assets(sources).unwrap();
}

/// A game of the sample on `port`. Its assets are read from a copy, since
/// opening a project writes its catalog beside them.
fn player(port: u16) -> Player {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sample = crate_dir.join("../../examples/content/host-decides");
    let tmp = crate_dir.join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let root = tempfile::tempdir_in(tmp).unwrap();
    std::fs::create_dir(root.path().join("Assets")).unwrap();
    for entry in std::fs::read_dir(sample.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let copy = root.path().join("Assets").join(entry.file_name());
        std::fs::copy(entry.path(), copy).unwrap();
    }
    let mut scene = ComponentScene::read_project_scene(&sample.join("yard.scene.json")).unwrap();
    let (assets, issues) = rot_assets::AssetStore::open_project(root.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    bake(&mut scene, &assets);
    let (prefabs, issues) = assets.read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in prefabs {
        let mut prefab = PrefabSource::read_json(&file.bytes)
            .unwrap()
            .scene()
            .clone();
        bake(&mut prefab, &assets);
        let prefab = RuntimePrefab::new(&file.id, prefab).unwrap();
        scene.runtime_prefabs.insert(file.id.clone(), prefab);
    }
    let yard = scene.objects.iter_mut().find(|o| o.id == "yard").unwrap();
    for component in &mut yard.components {
        if let Component::Script { binding, .. } = &mut component.kind {
            let port = PropertyValue::Number(f64::from(port));
            binding.properties.insert("port".into(), port);
        }
    }
    let mut app = PlayerApp::from_component_scene(
        "Host Decides".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        DT,
    )
    .unwrap();
    app.enable_network(rot_app::Discovery::with_targets(
        "Host Decides",
        port,
        Vec::new(),
    ));
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn game(player: &Player) -> &rot_behavior::Runtime {
    player.app().runtime.as_ref().unwrap()
}

/// The object this session's peer 2 plays, once it was handed over.
fn played(player: &Player) -> Option<String> {
    let owners = game(player).net_owners()?;
    let mut owners = owners.into_iter();
    owners.find_map(|(id, (peer, _))| (peer == 2).then_some(id))
}

/// Steps both games once, with the stick of the second along z.
fn step(host: &mut Player, own: &mut Player, z: f64) {
    let action = ActionValue::Axis1d { value: z };
    let input = ActionFrame([("move_z".to_owned(), action)].into());
    for (player, input) in [(host, ActionFrame::default()), (own, input)] {
        let at = player.tick();
        step_with_input(player, at, input).unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(1));
}

#[test]
fn host_decides_sample_moves_a_player_at_once_and_agrees_with_the_host() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap()
        .port();
    let (mut host, mut own) = (player(port), player(port));
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    let id = loop {
        assert!(Instant::now() < deadline, "no player was handed over");
        step(&mut host, &mut own, 0.0);
        if let Some(id) = played(&own).filter(|id| played(&host).as_ref() == Some(id)) {
            break id;
        }
    };
    let place = |player: &Player| game(player).object_translation(&id).unwrap();
    for _ in 0..60 {
        step(&mut host, &mut own, 0.0);
    }
    // It moves in the tick of the key, before the host can have heard.
    let before = place(&own);
    step(&mut host, &mut own, -1.0);
    assert!((before[2] - place(&own)[2] - 5.0 / 60.0).abs() < 1.0e-3);
    assert!((before[2] - place(&host)[2]).abs() < 1.0e-3);
    assert!(game(&own).net_stats().corrections.is_some());
    // Over the sliding platform to the wall, whose near face is at -2.25.
    for _ in 0..150 {
        step(&mut host, &mut own, -1.0);
    }
    for _ in 0..90 {
        step(&mut host, &mut own, 0.0);
    }
    let (a, b) = (place(&host), place(&own));
    assert!((-1.76..-1.70).contains(&a[2]), "{a:?}");
    for (a, b) in a.into_iter().zip(b) {
        assert!((a - b).abs() < 0.006, "{a} {b}");
    }
}
