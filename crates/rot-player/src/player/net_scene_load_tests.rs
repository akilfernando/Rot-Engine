//! Scene loads a session's host chooses, between two players on one thread
//! over loopback. Each game hosts on 127.0.0.1 port 0's successor or joins
//! it by address; its driver can never send a datagram, and nothing
//! announces or searches.
use std::{fs, path::Path, time::Instant};

use rot_app::creation::{BuildScene, SceneCatalog};
use rot_app::ResourceRoot;
use rot_scene::component_scene::{
    Component, ComponentScene, PrefabSource, RuntimePrefab, ScriptFile,
};
use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
use rot_scene::PropertyValue;
use serde_json::json;

use super::{step_with_input, PlayerApp};

type Player = rot_app::Runtime<PlayerApp>;

/// Hosts or joins on a key, loads the other scene for everyone on B, loads
/// it alone on F, and shows its status, peers and the last load finished.
const SCRIPT: &str = r#"
local finished = "none"
return {
  properties = { port = 7777, address = "127.0.0.1", name = "", speed = 4.0, start = "", ball = "prefab" },
  on_start = function(_, _, h)
    h.on("net_scene_loaded", function(event) finished = event.scene .. "/" .. #event.waiting end)
  end,
  on_update = function(_, props, _, h)
    local status = h.net.status()
    local port = math.floor(props.port)
    if status == "offline" then
      if h.button("host").pressed then h.net.host(port, "127.0.0.1") end
      if h.button("join").pressed then h.net.join("127.0.0.1", port) end
    end
    local other = props.name == "room" and "session.scene.json" or "room.scene.json"
    if h.button("ball").pressed then h.net.load_scene(other) end
    if h.button("find").pressed then h.load_scene(other) end
    h.find("status"):component("UiText"):set_text(
      status .. " peers=" .. #h.net.peers() .. " finished=" .. finished)
  end,
}
"#;

/// The net-session sample's scene with `SCRIPT`, on `port`.
fn base_scene(port: u16, project: &Path) -> ComponentScene {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/net-session");
    fs::create_dir(project.join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), project.join("Assets").join(entry.file_name())).unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(project).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_json(fs::File::open(example.join("session.scene.json")).unwrap())
            .unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, _) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: SCRIPT.to_owned(),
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
    let session = scene
        .objects
        .iter_mut()
        .find(|o| o.id == "session")
        .unwrap();
    for component in &mut session.components {
        if let Component::Script { binding, .. } = &mut component.kind {
            binding
                .properties
                .insert("port".into(), PropertyValue::Number(f64::from(port)));
        }
    }
    scene
}

/// A game whose Scenes in Build are the session scene and, when `room`,
/// a second scene "net-room" with the same objects.
fn player(port: u16, room: bool) -> (Player, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let scene = base_scene(port, &root);
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let manifest = |title: &str| {
        serde_json::to_vec(&json!({
            "format": "rot-application", "version": 5, "title": title,
            "scene": "scene.json", "meshes": {}, "texture_roles": {},
            "tick_nanos": dt.as_nanos() as u64,
        }))
        .unwrap()
    };
    scene.clone().save_new(root.join("scene.json")).unwrap();
    fs::write(root.join("app.json"), manifest("Net Session")).unwrap();
    let mut listed = vec![BuildScene {
        scene_id: scene.id.clone(),
        file: "session.scene.json".into(),
        manifest: "app.json".into(),
    }];
    if room {
        let mut second = scene.clone();
        second.id = "net-room".into();
        let session = second
            .objects
            .iter_mut()
            .find(|o| o.id == "session")
            .unwrap();
        for component in &mut session.components {
            if let Component::Script { binding, .. } = &mut component.kind {
                binding
                    .properties
                    .insert("name".into(), PropertyValue::Text("room".into()));
            }
        }
        let dir = root.join("scenes/1");
        fs::create_dir_all(&dir).unwrap();
        second.save_new(dir.join("scene.json")).unwrap();
        fs::write(dir.join("app.json"), manifest("Room")).unwrap();
        listed.push(BuildScene {
            scene_id: "net-room".into(),
            file: "room.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        });
    } else {
        // This build lists a room by another ID only, so it cannot follow.
        listed.push(BuildScene {
            scene_id: "net-other-room".into(),
            file: "room.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        });
    }
    let mut app = PlayerApp::from_component_scene(
        "Net Session".into(),
        Box::new(scene),
        rot_app::MeshMap::new(),
        rot_app::TextureMap::new(),
        dt,
    )
    .unwrap();
    app.set_catalog(
        ResourceRoot::new(&root).unwrap(),
        SceneCatalog::new(listed).unwrap(),
    );
    app.enable_network(rot_app::Discovery::default());
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    (runtime, temp)
}

fn press(action: &str) -> ActionFrame {
    let mut frame = ActionFrame::default();
    frame.0.insert(
        action.into(),
        ActionValue::Button(ButtonState {
            held: true,
            pressed: true,
            released: false,
        }),
    );
    frame
}

fn step(runtime: &mut Player, frame: ActionFrame) {
    let tick = runtime.tick();
    step_with_input(runtime, tick, frame).unwrap();
}

fn status(runtime: &Player) -> String {
    let game = runtime.app().runtime.as_ref().unwrap();
    let ui = game.draw_frame().ui().unwrap();
    let text = ui
        .overrides
        .get("status-text")
        .and_then(|e| e.text.as_deref());
    text.unwrap_or_default().to_owned()
}

fn scene(runtime: &Player) -> &str {
    runtime.app().scene_id()
}

/// Steps both games, A first, until `done`; `input` gives each tick's
/// presses.
fn run(
    a: &mut Player,
    b: &mut Player,
    input: impl Fn(u32) -> (Option<&'static str>, Option<&'static str>),
    done: impl Fn(&Player, &Player) -> bool,
) -> u32 {
    let deadline = Instant::now() + std::time::Duration::from_secs(20);
    let mut tick = 0;
    while !done(a, b) {
        assert!(
            Instant::now() < deadline,
            "timed out: {} {:?} / {} {:?}",
            scene(a),
            status(a),
            scene(b),
            status(b)
        );
        let (fa, fb) = input(tick);
        step(a, fa.map(press).unwrap_or_default());
        step(b, fb.map(press).unwrap_or_default());
        tick += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    tick
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A hosts and B joins it.
fn connect(a: &mut Player, b: &mut Player) {
    run(
        a,
        b,
        |tick| ((tick == 0).then_some("host"), (tick == 2).then_some("join")),
        |a, b| {
            status(a).starts_with("hosting peers=1") && status(b).starts_with("connected peers=1")
        },
    );
}

#[test]
fn the_host_takes_every_game_to_its_scene_and_back_keeping_the_session() {
    let port = free_port();
    let (mut a, _ta) = player(port, true);
    let (mut b, _tb) = player(port, true);
    connect(&mut a, &mut b);
    run(
        &mut a,
        &mut b,
        |tick| ((tick == 0).then_some("ball"), None),
        |a, b| {
            scene(a) == "net-room"
                && scene(b) == "net-room"
                && status(a) == "hosting peers=1 finished=net-room/0"
                && status(b) == "connected peers=1 finished=net-room/0"
        },
    );
    // And back again, with the same session.
    run(
        &mut a,
        &mut b,
        |tick| ((tick == 0).then_some("ball"), None),
        |a, b| {
            scene(a) == "net-session"
                && scene(b) == "net-session"
                && status(a) == "hosting peers=1 finished=net-session/0"
                && status(b) == "connected peers=1 finished=net-session/0"
        },
    );
}

#[test]
fn a_game_without_the_hosts_scene_leaves_and_plays_on_alone() {
    let port = free_port();
    let (mut a, _ta) = player(port, true);
    let (mut b, _tb) = player(port, false);
    connect(&mut a, &mut b);
    run(
        &mut a,
        &mut b,
        |tick| ((tick == 0).then_some("ball"), None),
        |a, b| {
            status(a) == "hosting peers=0 finished=net-room/0" && status(b).starts_with("offline")
        },
    );
    assert_eq!(scene(&a), "net-room");
    assert_eq!(scene(&b), "net-session");
    // B keeps ticking in its own scene.
    let tick = b.tick();
    step(&mut b, ActionFrame::default());
    assert_eq!(b.tick(), tick + 1);
}

#[test]
fn an_ordinary_scene_load_still_leaves_the_session() {
    let port = free_port();
    let (mut a, _ta) = player(port, true);
    let (mut b, _tb) = player(port, true);
    connect(&mut a, &mut b);
    run(
        &mut a,
        &mut b,
        |tick| (None, (tick == 0).then_some("find")),
        |a, b| {
            scene(b) == "net-room"
                && status(b).starts_with("offline")
                && status(a).starts_with("hosting peers=0")
        },
    );
    assert_eq!(scene(&a), "net-session");
}
