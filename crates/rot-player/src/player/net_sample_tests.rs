//! The net-session sample's second room, its synced walker and its object
//! message, between two players on one thread over loopback. The host
//! listens on 127.0.0.1 on a port the OS just handed out, searches go only
//! to 127.0.0.1, and nothing else is reached.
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

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;
/// Ticks between two Sync Animator updates at the walker's Send Rate (20).
const SEND_INTERVAL: usize = 3;

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/net-session")
}

/// A sample scene with its scripts and prefabs baked in and the Session
/// script on `port`.
fn baked(assets: &rot_assets::AssetStore, file: &str, port: u16) -> ComponentScene {
    let mut scene =
        ComponentScene::read_json(fs::File::open(example().join(file)).unwrap()).unwrap();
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

/// A game that starts in the sample's second room, with the walker, and
/// whose Scenes in Build also list the first room as the build does. Its
/// files live in a scratch folder under `target/tmp`.
fn player(port: u16) -> (Player, tempfile::TempDir) {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("net-sample-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), root.join("Assets").join(entry.file_name())).unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let room = baked(&assets, "room.scene.json", port);
    let hall = baked(&assets, "session.scene.json", port);
    // Only the first room, which has primitive meshes alone, is loaded
    // from these files.
    let dir = root.join("scenes/1");
    fs::create_dir_all(&dir).unwrap();
    hall.save_new(dir.join("scene.json")).unwrap();
    let manifest = serde_json::to_vec(&json!({
        "format": "rot-application", "version": 5, "title": "Net Session",
        "scene": "scene.json", "meshes": {}, "texture_roles": {},
        "tick_nanos": DT.as_nanos() as u64,
    }))
    .unwrap();
    fs::write(dir.join("app.json"), &manifest).unwrap();
    // The scene a game starts in comes first in its list.
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "net-session-room".into(),
            file: "room.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "net-session".into(),
            file: "session.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let mut app = PlayerApp::from_component_scene(
        "Net Session".into(),
        Box::new(room),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        DT,
    )
    .unwrap();
    app.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
    app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
    let target = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    app.enable_network(rot_app::Discovery::with_targets(
        "Net Session",
        port,
        vec![target],
    ));
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    (runtime, temp)
}

fn press(action: Option<&str>) -> ActionFrame {
    let mut frame = ActionFrame::default();
    if let Some(action) = action {
        frame.0.insert(
            action.into(),
            ActionValue::Button(ButtonState {
                held: true,
                pressed: true,
                released: false,
            }),
        );
    }
    frame
}

fn game(runtime: &Player) -> &rot_behavior::Runtime {
    runtime.app().runtime.as_ref().unwrap()
}

fn status(runtime: &Player) -> String {
    let ui = game(runtime).draw_frame().ui().unwrap();
    let text = ui
        .overrides
        .get("status-text")
        .and_then(|e| e.text.as_deref());
    text.unwrap_or_default().to_owned()
}

/// The walker's Animator state and normalized time, while it is here.
fn walker(runtime: &Player) -> Option<(String, f32)> {
    game(runtime)
        .animator_snapshots()
        .into_iter()
        .find(|snapshot| snapshot.object_id == "walker-rig")
        .map(|snapshot| (snapshot.current_state, snapshot.normalized_time))
}

/// Steps both games, A first, until `done`; `input` gives each tick's
/// presses. Returns the walker in each game after every tick.
#[allow(clippy::type_complexity)]
fn run(
    a: &mut Player,
    b: &mut Player,
    input: impl Fn(usize, &Player) -> (Option<&'static str>, Option<&'static str>),
    done: impl Fn(&Player, &Player, usize) -> bool,
) -> Vec<(Option<(String, f32)>, Option<(String, f32)>)> {
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    let mut seen = Vec::new();
    let mut tick = 0;
    while !done(a, b, tick) {
        assert!(
            Instant::now() < deadline,
            "timed out at {tick}: {} {:?} / {} {:?}",
            a.app().scene_id(),
            status(a),
            b.app().scene_id(),
            status(b)
        );
        let (fa, fb) = input(tick, a);
        for (runtime, action) in [(&mut *a, fa), (&mut *b, fb)] {
            let at = runtime.tick();
            step_with_input(runtime, at, press(action)).unwrap();
        }
        seen.push((walker(a), walker(b)));
        tick += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    seen
}

fn states(trace: &[(String, f32)]) -> Vec<String> {
    let mut states: Vec<String> = Vec::new();
    for (state, _) in trace {
        if states.last() != Some(state) {
            states.push(state.clone());
        }
    }
    states
}

/// What one run of the sample showed, without the timings a real
/// connection changes from run to run.
#[derive(Debug, PartialEq)]
struct Outcome {
    host_states: Vec<String>,
    client_states: Vec<String>,
    host_after: (String, String),
    client_after: (String, String),
    client_capsule: Option<(u32, bool)>,
}

/// Hosts in A and joins from B in the second room; B asks the walker to
/// step aside with an object message; A takes both to the first room.
fn play_once() -> Outcome {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (mut a, _ta) = player(port);
    let (mut b, _tb) = player(port);
    assert_eq!(a.app().scene_id(), "net-session-room");
    run(
        &mut a,
        &mut b,
        |tick, _| ((tick == 0).then_some("host"), (tick == 2).then_some("join")),
        |a, b, _| {
            status(a).starts_with("Hosting as peer 1.")
                && status(a).ends_with("Others here: 1.")
                && status(b).starts_with("Connected as peer 2.")
        },
    );
    // The host walks the walker; B follows it. B presses G once, a second
    // into the host's first walk, and the host's walker steps aside. Run
    // for seven seconds: the step, the rest of the walk, the rest at the
    // mark and the walk back.
    let pressed = std::cell::Cell::new(false);
    let seen = run(
        &mut a,
        &mut b,
        |tick, a| {
            let walking = walker(a).is_some_and(|(state, _)| state == "Walk");
            if tick >= 60 && walking && !pressed.get() {
                pressed.set(true);
                return (None, Some("step_aside"));
            }
            (None, None)
        },
        |_, _, tick| tick >= 7 * 60,
    );
    assert!(pressed.get(), "the host's walker never walked");
    let host: Vec<(String, f32)> = seen.iter().filter_map(|(a, _)| a.clone()).collect();
    let client: Vec<(String, f32)> = seen.iter().filter_map(|(_, b)| b.clone()).collect();
    // From its first update on, B shows the host's Animator as it was a
    // few ticks earlier: the same state and normalized time within 1e-4.
    // A transition the host takes shows in B with the next update, so a
    // difference lasts less than one send interval.
    let first = client
        .iter()
        .position(|(state, time)| {
            host.iter()
                .any(|(s, t)| s == state && (t - time).abs() <= 1e-4)
        })
        .expect("B never showed the host's walker");
    let mut apart = 0;
    for (tick, (state, time)) in client.iter().enumerate().skip(first) {
        let earlier = &host[tick.saturating_sub(60)..=tick];
        let matched = earlier
            .iter()
            .any(|(s, t)| s == state && (t - time).abs() <= 1e-4);
        apart = if matched { 0 } else { apart + 1 };
        assert!(
            apart <= SEND_INTERVAL,
            "B at tick {tick} shows {state} {time} for more than one send interval"
        );
    }
    let outcome_states = (states(&host), states(&client[first..]));
    // The step aside arrived once in each game.
    for list in [&outcome_states.0, &outcome_states.1] {
        let steps = list.iter().filter(|state| *state == "Step Aside").count();
        assert_eq!(steps, 1, "{list:?}");
    }
    // The host takes both games to the first room; the session stays and
    // B gets a capsule again.
    run(
        &mut a,
        &mut b,
        |tick, _| ((tick == 0).then_some("next_room"), None),
        |a, b, _| {
            a.app().scene_id() == "net-session"
                && b.app().scene_id() == "net-session"
                && game(b)
                    .net_owners()
                    .is_some_and(|owners| owners.get("capsule-2") == Some(&(2, true)))
        },
    );
    // The role and the peers, without the ping, which varies.
    let after = |runtime: &Player| {
        let text = status(runtime);
        let role = text.split(". ").next().unwrap_or_default().to_owned();
        let others = text.rsplit(". ").next().unwrap_or_default().to_owned();
        (role, others)
    };
    assert!(walker(&a).is_none() && walker(&b).is_none());
    Outcome {
        host_states: outcome_states.0,
        client_states: outcome_states.1,
        host_after: after(&a),
        client_after: after(&b),
        client_capsule: game(&b)
            .net_owners()
            .and_then(|owners| owners.get("capsule-2").copied()),
    }
}

#[test]
fn net_sample_walker_follows_the_host_and_the_rooms_change_together() {
    let first = play_once();
    assert_eq!(
        first.host_states,
        ["Walk", "Step Aside", "Idle", "Walk", "Idle", "Walk"],
        "{first:?}"
    );
    assert_eq!(first.client_states, first.host_states, "{first:?}");
    assert_eq!(
        first.host_after,
        ("Hosting as peer 1".to_owned(), "Others here: 1.".to_owned())
    );
    assert_eq!(first.client_capsule, Some((2, true)));
    // A second run on a new port shows the same.
    assert_eq!(play_once(), first);
}
