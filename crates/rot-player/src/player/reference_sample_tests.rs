//! Reference projects in `examples/` that had no behavioural check of their
//! own. Each test plays the checked-in sample headlessly from its project
//! files and asserts what its README promises at a known fixed tick. The
//! inventory of every example and the route that checks it is in
//! `docs/REFERENCE-PROJECTS.md`.
#[path = "blend_shapes_sample_tests.rs"]
mod blend_shapes;

use super::{step_with_input, PlayerApp};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::game_ui::UiInput;
use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
use std::{fs, path::Path};

type Run = rot_app::Runtime<PlayerApp>;

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

/// Ticks in `seconds` of Play at the default fixed tick.
fn ticks(seconds: f64) -> u64 {
    (seconds / DT.as_secs_f64()).round() as u64
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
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

/// Play `scene` from `examples/content/<folder>` as the player does: the
/// project's Assets are imported from a scratch copy under `target/tmp`, its
/// scripts are baked in and its clips are decoded.
fn play(folder: &str, scene: &str) -> Run {
    play_with(folder, scene, |_| {})
}

fn play_with(folder: &str, scene: &str, configure: impl FnOnce(&mut PlayerApp)) -> Run {
    play_edited(folder, scene, |_| {}, configure)
}

/// [`play_with`] on the scene as `edit` leaves it.
fn play_edited(
    folder: &str,
    scene: &str,
    edit: impl FnOnce(&mut ComponentScene),
    configure: impl FnOnce(&mut PlayerApp),
) -> Run {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content")
        .join(folder);
    let mut scene = ComponentScene::read_project_scene(&example.join(scene)).unwrap();
    edit(&mut scene);
    let mut app = if example.join("Assets").is_dir() {
        let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&tmp).unwrap();
        let temp = tempfile::Builder::new()
            .prefix("reference-sample-")
            .tempdir_in(tmp.canonicalize().unwrap())
            .unwrap();
        copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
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
        let mut app = PlayerApp::from_component_scene(
            folder.into(),
            Box::new(scene),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            DT,
        )
        .unwrap();
        app.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
        app
    } else {
        PlayerApp::from_component_scene(
            folder.into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            DT,
        )
        .unwrap()
    };
    app.route_script_logs_to_stderr();
    if let Some(physics) = project_physics(&example) {
        app.set_physics_settings(physics);
    }
    if let Some(audio) = project_audio(&example) {
        audio.validate().unwrap();
        app.set_audio_settings(audio);
    }
    configure(&mut app);
    let mut run = rot_app::Runtime::new(app, DT).unwrap();
    run.reset().unwrap();
    run
}

/// A sample scene with its Lua assets baked in.
fn baked_scene(example: &Path, scene: &str) -> ComponentScene {
    let mut scene = ComponentScene::read_project_scene(&example.join(scene)).unwrap();
    // A copy of Assets, so opening the store writes nothing beside the sample.
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("reference-sample-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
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
    scene
}

/// A sample's sounds, read from a copy of its Assets.
fn sample_sounds(folder: &str) -> rot_app::audio::Sounds {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let assets = root.join("examples/content").join(folder).join("Assets");
    copy_dir(&assets, &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assets.sound_snapshots()
}

/// The project's collision and Sorting Layers, as a build carries them.
fn project_physics(example: &Path) -> Option<rot_scene::physics_settings::PhysicsSettings> {
    project_settings(example)?.physics
}

/// The project's audio buses, as a build carries them.
fn project_audio(example: &Path) -> Option<rot_scene::audio_mixer::AudioMixerSettings> {
    project_settings(example)?.audio
}

#[derive(serde::Deserialize)]
struct ProjectSettings {
    #[serde(default)]
    physics: Option<rot_scene::physics_settings::PhysicsSettings>,
    #[serde(default)]
    audio: Option<rot_scene::audio_mixer::AudioMixerSettings>,
}

fn project_settings(example: &Path) -> Option<ProjectSettings> {
    let example = example.canonicalize().unwrap();
    let text = fs::read_to_string(example.join(".rot-project.json")).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

fn game(run: &Run) -> &rot_behavior::Runtime {
    run.app().runtime.as_ref().unwrap()
}

/// The text a UiText component shows now.
fn text(run: &Run, component: &str) -> Option<String> {
    game(run)
        .draw_frame()
        .ui()?
        .overrides
        .get(component)?
        .text
        .as_deref()
        .map(str::to_owned)
}

fn enabled(run: &Run, object: &str) -> bool {
    let scene = game(run).component_scene().unwrap();
    scene.objects.iter().any(|o| o.id == object && o.enabled)
}

fn at(run: &Run, object: &str) -> [f32; 3] {
    run.app().object_translation(object).unwrap()
}

fn active_camera(run: &Run) -> String {
    let frame = game(run).draw_frame();
    frame.active_camera().unwrap().component_id.clone()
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

fn axes(values: &[(&str, f64)]) -> ActionFrame {
    let mut frame = ActionFrame::default();
    for &(action, value) in values {
        frame.0.insert(action.into(), ActionValue::Axis1d { value });
    }
    frame
}

fn step_input(run: &mut Run, frame: ActionFrame) {
    let tick = run.tick();
    step_with_input(run, tick, frame).unwrap();
}

fn step(run: &mut Run, count: u64) {
    for _ in 0..count {
        run.step().unwrap();
    }
}

#[test]
fn bridge_delivery_sample_carrier_jumps_the_missing_span_and_delivers() {
    let mut run = play("bridge-delivery", "loading-docks.scene.json");
    let start = at(&run, "carrier");
    assert_eq!(start[0], -5.0);
    assert!(enabled(&run, "onboard-parcel") && !enabled(&run, "received-parcel"));
    // Space calls the carrier on the first tick.
    step_input(&mut run, press("call_carrier"));
    let mut path = vec![at(&run, "carrier")];
    for _ in 0..ticks(6.0) {
        run.step().unwrap();
        path.push(at(&run, "carrier"));
    }
    // README: from takeoff at X = -2 the carrier reaches X = -1 after half a
    // second, the 1 m apex at X = 0 after one second and lands at X = 2
    // after two seconds.
    let takeoff = path
        .iter()
        .position(|p| p[0] > -2.0 + 1e-3)
        .expect("the carrier never left Dispatch");
    let after = |seconds: f64| path[takeoff + ticks(seconds) as usize];
    let near = |value: f32, wanted: f32| (value - wanted).abs() < 0.1;
    let (quarter, apex, landed) = (after(0.5), after(1.0), after(2.0));
    assert!(
        near(quarter[0], -1.0),
        "{quarter:?} half a second after takeoff"
    );
    assert!(near(apex[0], 0.0), "{apex:?} one second after takeoff");
    assert!(near(apex[1], start[1] + 1.0), "{apex:?} is the apex");
    assert!(near(landed[0], 2.0), "{landed:?} two seconds after takeoff");
    assert!(near(landed[1], start[1]), "{landed:?} is back on the bank");
    // The span has no deck: nothing walks across it at bank height.
    assert!(path
        .iter()
        .all(|p| p[0].abs() > 1.0 || p[1] > start[1] + 0.5));
    let end = *path.last().unwrap();
    assert!((end[0] - 5.0).abs() < 0.3, "{end:?} reached Receiving");
    assert!(!enabled(&run, "onboard-parcel") && enabled(&run, "received-parcel"));
    assert_eq!(
        text(&run, "delivery-status-ui_text").as_deref(),
        Some("Parcel delivered at Receiving")
    );
}

#[test]
fn signal_run_sample_directs_its_cameras_at_each_cue() {
    let mut run = play("signal-run", "signal-run.scene.json");
    // README cues: wide at 0.5 s, a hard cut to the tracking camera at
    // 1.25 s, a 1.5 s blend back to the wide camera from 3.25 s.
    let mut seen = Vec::new();
    for tick in 1..=ticks(6.5) {
        run.step().unwrap();
        let camera = active_camera(&run);
        let blend = game(&run).draw_frame().camera_blend().cloned();
        if tick == ticks(2.0) {
            // The directed shot rides with the cart: the Tracking Camera
            // keeps its authored offset from the moving cart.
            let cart = at(&run, "service-cart");
            let eye = game(&run).transform_camera().unwrap().eye;
            assert!(cart[0] > -2.6, "the cart is moving: {cart:?}");
            assert!((eye[0] - (cart[0] - 1.34)).abs() < 1e-3, "{eye:?} {cart:?}");
        }
        if tick == ticks(1.25) + 1 {
            assert_eq!(blend.as_ref().map(|b| b.seconds), None, "a hard cut");
        }
        if tick == ticks(3.25) + 1 {
            let blend = blend.expect("the cut back to wide blends");
            assert_eq!(blend.source_id.as_deref(), Some("tracking-camera"));
            assert_eq!(blend.seconds, 1.5);
        }
        seen.push(camera);
    }
    let shot = |seconds: f64| seen[ticks(seconds) as usize - 1].as_str();
    assert_eq!(
        [shot(0.5), shot(2.0), shot(4.0), shot(5.25)],
        [
            "wide-camera",
            "tracking-camera",
            "wide-camera",
            "wide-camera"
        ]
    );
}

#[test]
fn guard_patrol_sample_pursues_the_visitor_and_returns_to_patrol() {
    let mut run = play("guard-patrol", "guard-patrol.scene.json");
    let state = |run: &Run| game(run).ai_controller_states().remove("guard-ai").unwrap();
    // README: the guard patrols between the posts; the visitor arrives about
    // seven seconds in and the guard follows it until it leaves at 13 s.
    let mut states = Vec::new();
    for _ in 0..ticks(16.0) {
        run.step().unwrap();
        let [x, _, z] = at(&run, "guard");
        assert!(
            !(x.abs() < 0.4 && (z - 1.0).abs() < 2.9),
            "the guard went through the wall at {x},{z}"
        );
        states.push(state(&run));
    }
    let at_second = |seconds: f64| states[ticks(seconds) as usize - 1].as_str();
    assert!(at_second(1.0).starts_with("patrol-"), "{}", at_second(1.0));
    let first_pursuit = states.iter().position(|s| s == "pursue").unwrap();
    assert!(
        (ticks(6.6) as usize..ticks(8.0) as usize).contains(&first_pursuit),
        "pursuit began at tick {first_pursuit}"
    );
    assert_eq!(at_second(12.0), "pursue");
    assert_eq!(at_second(16.0), "patrol-south", "back on patrol");
}

#[test]
fn guard_patrol_tree_sample_chases_what_it_sees_and_loses_it_behind_the_wall() {
    const CHASE: &str = "root.children[0].children[1]";
    let walk = || {
        let mut run = play("guard-patrol", "guard-patrol-tree.scene.json");
        let mut path = Vec::new();
        for _ in 0..ticks(20.0) {
            run.step().unwrap();
            let state = game(&run).behavior_tree_states().remove("guard-tree");
            path.push((at(&run, "guard"), state.unwrap().running));
        }
        path
    };
    let path = walk();
    let at_second = |seconds: f64| &path[ticks(seconds) as usize - 1];
    let chasing = |running: &Option<String>| running.as_deref() == Some(CHASE);
    for (position, _) in &path {
        let [x, _, z] = *position;
        assert!(
            !(x.abs() < 0.75 && (z - 1.0).abs() < 3.25),
            "the guard went through the wall at {x},{z}"
        );
    }
    // README: the guard patrols the posts, chases the visitor once it
    // steps out at about seven seconds, and loses it behind the wall.
    let patrol = |seconds: f64| {
        let running = at_second(seconds).1.as_deref().unwrap_or_default();
        assert!(
            running.starts_with("root.children[1]"),
            "{seconds} s: {running}"
        );
    };
    patrol(1.0);
    patrol(6.0);
    let first = path
        .iter()
        .position(|(_, running)| chasing(running))
        .unwrap();
    assert!(
        (ticks(6.6) as usize..ticks(8.0) as usize).contains(&first),
        "the chase began at tick {first}"
    );
    let [x, _, z] = at_second(10.0).0;
    assert!(
        (x + 2.0).hypot(z + 6.5) < 1.0,
        "beside the visitor at {x},{z}"
    );
    let hidden = ticks(10.3) as usize..ticks(15.0) as usize;
    assert!(
        path[hidden].iter().all(|(_, running)| !chasing(running)),
        "the wall hides the visitor"
    );
    patrol(14.0);
    assert_eq!(walk(), path, "a second run is identical");

    // The saved Play Check passes on this scene.
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/guard-patrol");
    let case = rot_behavior::play_check::PlayCheck::decode(
        &fs::read(example.join("guard-patrol-tree.scene.play-check.json")).unwrap(),
    )
    .unwrap();
    // With its Assets script baked in, as a build has it.
    let scene = baked_scene(&example, "guard-patrol-tree.scene.json");
    let report = rot_behavior::play_check::run_component(
        &scene,
        &case,
        case.identity.clone(),
        &Default::default(),
        Default::default(),
    );
    assert_eq!(
        report.status,
        rot_behavior::play_check::Status::Passed,
        "{report:?}"
    );
}

#[test]
fn guard_patrol_tree_sample_counts_its_patrol_rounds_in_a_script_task() {
    // README: the Script Task after the second Wait adds one to rounds
    // each time the guard finishes a patrol of both posts.
    let mut run = play("guard-patrol", "guard-patrol-tree.scene.json");
    let rounds = |run: &Run| {
        game(run).behavior_tree_states()["guard-tree"]
            .blackboard
            .iter()
            .find(|(name, _, _)| name == "rounds")
            .and_then(|(_, _, value)| value.clone())
    };
    let zero = Some(rot_scene::behavior_tree::BlackboardValue::Number(0.0));
    assert_eq!(rounds(&run), zero);
    let mut counted = None;
    for tick in 0..ticks(24.0) {
        run.step().unwrap();
        assert!(
            game(&run).script_logs().is_empty(),
            "{:?}",
            game(&run).script_logs()
        );
        if counted.is_none() && rounds(&run) != zero {
            counted = Some(tick);
        }
    }
    // The chase at seven seconds breaks the first round; the guard
    // finishes one once it is back on patrol.
    assert!(counted.is_some(), "no round counted");
    let Some(rot_scene::behavior_tree::BlackboardValue::Number(count)) = rounds(&run) else {
        panic!("rounds is not a number");
    };
    assert!(count >= 1.0 && count.fract() == 0.0, "{count}");
}

#[test]
fn guard_senses_sample_sees_by_a_cone_investigates_a_noise_and_hides() {
    const CHASE: &str = "root.children[0]";
    const INVESTIGATE: &str = "root.children[1]";
    let walk = |angle: Option<f64>| {
        let narrow = |scene: &mut ComponentScene| {
            let Some(angle) = angle else { return };
            let guard = scene.objects.iter_mut().find(|o| o.id == "guard").unwrap();
            let tree = guard.components.iter_mut().find(|c| c.id == "guard-tree");
            let kind = &mut tree.unwrap().kind;
            let mut value = serde_json::to_value(&*kind).unwrap();
            value["root"]["children"][0]["children"][0]["angle"] = angle.into();
            *kind = serde_json::from_value(value).unwrap();
        };
        let mut run = play_edited("guard-senses", "guard-senses.scene.json", narrow, |_| {});
        let mut path = Vec::new();
        for _ in 0..ticks(90.0) {
            run.step().unwrap();
            let logs = game(&run).script_logs();
            assert!(logs.is_empty(), "{logs:?}");
            let states = game(&run).behavior_tree_states();
            path.push((state_hash(game(&run)), at(&run, "guard"), states));
        }
        path
    };
    type Walk = Vec<(
        u64,
        [f32; 3],
        std::collections::BTreeMap<String, rot_behavior::BehaviorTreeSnapshot>,
    )>;
    // The ticks in which the guard starts on a branch.
    let begins = |path: &Walk, branch: &str| -> Vec<u64> {
        let on = |tick: usize| {
            let running = path[tick].2["guard-tree"].running.as_deref();
            running.is_some_and(|node| node.starts_with(branch))
        };
        (0..path.len())
            .filter(|&tick| on(tick) && (tick == 0 || !on(tick - 1)))
            .map(|tick| tick as u64)
            .collect()
    };
    let path: Walk = walk(None);
    // README: the tile clatters at 6 s, and the guard goes to look.
    let heard = begins(&path, INVESTIGATE)[0];
    assert!(
        (ticks(6.0) - 2..=ticks(6.0) + 2).contains(&heard),
        "heard at tick {heard}"
    );
    // It sees the visitor as it rounds the wall, and loses it again.
    let chases = begins(&path, CHASE);
    assert!(
        (ticks(9.0)..ticks(10.0)).contains(&chases[0]),
        "chases begin at ticks {chases:?}"
    );
    // After the second clatter it reaches the tile.
    let nearest = path[ticks(20.0) as usize..ticks(28.0) as usize]
        .iter()
        .map(|(_, [x, _, z], _)| (x - 6.5).hypot(z - 6.5))
        .fold(f32::MAX, f32::min);
    assert!(nearest < 0.5, "it came within {nearest} of the tile");
    // The visitor scores its places and leaves out those in the guard's sight.
    let (node, report) = &path[0].2["visitor-tree"].spots[0];
    assert_eq!(node, "root.children[0]");
    assert!(report.best.is_some());
    assert!(report.candidates.iter().any(|spot| spot.score.is_none()));
    // With a narrower cone it walks past without seeing the visitor.
    assert!(begins(&walk(Some(90.0)), CHASE).is_empty());
    let again = walk(None);
    assert!(
        path.iter()
            .zip(&again)
            .all(|(a, b)| a.0 == b.0 && a.2 == b.2),
        "a second run is identical"
    );
}

#[test]
fn ui_slider_sample_shows_and_applies_the_music_volume() {
    let mut run = play("ui-slider", "slider.scene.json");
    let music = |run: &Run| {
        let mixer = game(run).audio_mixer();
        let bus = mixer.settings.buses.iter().find(|b| b.name == "Music");
        bus.unwrap().volume
    };
    assert_eq!(text(&run, "volume-label-text"), None, "authored Music 40%");
    run.app_mut()
        .dispatch_game_ui(
            UiInput::ValueChanged("object-18ed12c484b71691-0".into(), 4.0),
            Default::default(),
        )
        .unwrap();
    run.step().unwrap();
    assert_eq!(
        text(&run, "volume-label-text").as_deref(),
        Some("Music 80%")
    );
    assert!((music(&run) - 0.8).abs() < 1e-6, "{}", music(&run));
}

#[test]
fn canvas_design_sample_confirm_button_says_confirmed() {
    let mut run = play("canvas-design", "arrange-hud.scene.json");
    step(&mut run, 1);
    assert_eq!(text(&run, "confirm-button-text"), None, "authored Confirm");
    run.app_mut()
        .dispatch_game_ui(UiInput::Click("confirm-button".into()), Default::default())
        .unwrap();
    run.step().unwrap();
    assert_eq!(
        text(&run, "confirm-button-text").as_deref(),
        Some("Confirmed")
    );
}

#[test]
fn screen_color_sample_switch_asks_for_the_stock_view() {
    use rot_app::creation::{BuildScene, SceneCatalog};
    // Its Scenes in Build, as in its project file. Nothing is loaded from
    // the root: the test stops at the player's queued request.
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/screen-color");
    let entry = |id: &str, file: &str, manifest: &str| BuildScene {
        scene_id: id.into(),
        file: file.into(),
        manifest: manifest.into(),
    };
    let catalog = SceneCatalog::new(vec![
        entry("tinted-preview", "tinted.scene.json", "app.json"),
        entry("stock-preview", "stock.scene.json", "scenes/1/app.json"),
    ])
    .unwrap();
    let root = rot_app::ResourceRoot::new(example.canonicalize().unwrap()).unwrap();
    let mut run = play_with("screen-color", "tinted.scene.json", |app| {
        app.set_catalog(root, catalog)
    });
    step(&mut run, 1);
    run.app_mut()
        .dispatch_game_ui(UiInput::Click("switch".into()), Default::default())
        .unwrap();
    run.app_mut().collect_scene_request();
    assert_eq!(run.app().queued_load.as_deref(), Some("stock.scene.json"));
}

#[test]
fn screen_color_sample_outline_reads_neighbours_and_time_then_switches() {
    use rot_app::creation::{BuildScene, SceneCatalog};
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/screen-color");
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "outline-preview".into(),
            file: "outline.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "stock-preview".into(),
            file: "stock.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let root = rot_app::ResourceRoot::new(example.canonicalize().unwrap()).unwrap();
    let mut run = play_with("screen-color", "outline.scene.json", |app| {
        app.set_catalog(root, catalog)
    });
    step(&mut run, 1);
    // The game plays the outline shader: four neighbour taps and the clock.
    let scene = game(&run).component_scene().unwrap();
    let source = scene
        .screen_color
        .as_deref()
        .expect("the outline view has a shader");
    assert!(source.contains("time: f32) -> vec3<f32>"), "{source}");
    assert_eq!(source.matches("scene_color(uv").count(), 4, "{source}");
    let shapes = scene
        .objects
        .iter()
        .filter(|object| ["Crate", "Ball", "Pillar"].contains(&object.name.as_str()))
        .count();
    assert_eq!(shapes, 3, "the shapes the outline traces");
    run.app_mut()
        .dispatch_game_ui(UiInput::Click("switch".into()), Default::default())
        .unwrap();
    run.app_mut().collect_scene_request();
    assert_eq!(run.app().queued_load.as_deref(), Some("stock.scene.json"));
}

#[test]
fn screen_color_sample_depth_view_fogs_by_distance_and_outlines_in_its_second_camera() {
    use rot_app::creation::{BuildScene, SceneCatalog};
    use rot_scene::camera_post::CameraPostProcessing;
    use rot_scene::component_scene::Component;
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/screen-color");
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "depth-preview".into(),
            file: "depth.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "stock-preview".into(),
            file: "stock.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let root = rot_app::ResourceRoot::new(example.canonicalize().unwrap()).unwrap();
    let mut run = play_with("screen-color", "depth.scene.json", |app| {
        app.set_catalog(root, catalog)
    });
    step(&mut run, 1);
    // The scene's shader fogs by distance; the second camera draws its own
    // outline from depth. rot-render's sample test checks both compile.
    let scene = game(&run).component_scene().unwrap();
    let fog = scene.screen_color.as_deref().expect("the scene's shader");
    assert!(fog.contains("scene_depth(uv)"), "{fog}");
    let own: Vec<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::Camera {
                post_processing: CameraPostProcessing::Own(own),
                ..
            } => own
                .screen_color()
                .map(|source| (component.id.as_str(), source.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(own.len(), 1, "one camera has a shader of its own");
    let (camera, outline) = &own[0];
    assert_eq!(*camera, "outline-camera-camera");
    assert!(outline.contains("scene_position(uv)"), "{outline}");
    // Both cameras draw side by side, and the frame carries the outline
    // camera's choice for its view.
    let frame = game(&run).draw_frame();
    assert!(frame.has_screen_camera_outputs());
    let looks = frame.hierarchy().unwrap().camera_looks();
    assert!(matches!(
        rot_scene::camera_post::look_of(looks, "outline-camera-camera"),
        Some(CameraPostProcessing::Own(own)) if own.screen_color() == Some(outline)
    ));
    run.app_mut()
        .dispatch_game_ui(UiInput::Click("switch".into()), Default::default())
        .unwrap();
    run.app_mut().collect_scene_request();
    assert_eq!(run.app().queued_load.as_deref(), Some("stock.scene.json"));
}

#[test]
fn beacon_workshop_sample_rolls_the_cart_into_the_kiln_room() {
    // The kiln's baked Light Probe, as the built game draws it.
    let kiln_light = |run: &Run, point: [f32; 3]| {
        let frame = game(run).draw_frame();
        let probes = frame.hierarchy().unwrap().light_probes();
        assert_eq!(probes.len(), 1, "the kiln Light Probe ships baked");
        probes[0].weight_at(point)
    };
    // How fully the kiln room's Light Probe Volume lights a point: 1 inside
    // its box, easing to 0 over its blend distance outside.
    let room_light = |run: &Run, point: [f32; 3]| {
        let frame = game(run).draw_frame();
        let volumes = frame.hierarchy().unwrap().light_probe_volumes();
        assert_eq!(volumes.len(), 1, "the kiln Light Probe Volume ships baked");
        volumes[0].weight_at(point)
    };
    let mut run = play("beacon-workshop", "workshop.scene.json");
    // The room is Static and ships its baked lighting.
    let frame = game(&run).draw_frame();
    let rows = frame.hierarchy().unwrap().static_rows();
    assert!(rows.has_baked(), "the workshop draws its baked lighting");
    let texture = rows.texture().unwrap();
    let baked = run.app().content.textures().get(texture).cloned().unwrap();
    assert_eq!(baked.format, rot_assets::TextureFormat::Rgba16Float);
    // The volume's baked file ships too: 19 texels for each of its probes.
    let volume = frame.hierarchy().unwrap().light_probe_volumes()[0].clone();
    let file = run.app().content.textures().get(&volume.texture).cloned();
    let file = file.expect("the volume's baked file");
    assert_eq!(file.format, rot_assets::TextureFormat::Rgba16Float);
    let probes = volume.probes.iter().product::<u32>() as usize;
    assert!(
        file.mips[0].bytes.len() >= probes * 19 * 8,
        "{probes} probes"
    );
    // The Chrome Beacon's centre, 1.03 m above the cart: the renderer
    // lights each mesh from the centre of its bounds.
    let globe = |run: &Run| {
        let [x, y, z] = at(run, "cart");
        [x, y + 1.03, z]
    };
    let start = at(&run, "cart");
    assert_eq!(
        kiln_light(&run, globe(&run)),
        0.0,
        "the yard has the sky's light"
    );
    assert_eq!(room_light(&run, start), 0.0, "the yard has the sky's light");
    // Hold D for three seconds at three metres a second. On the way the
    // cart passes the kiln probe at the furnace window.
    let mut strongest: f32 = 0.0;
    for _ in 0..ticks(3.0) {
        step_input(&mut run, axes(&[("move_x", 1.0)]));
        strongest = strongest.max(kiln_light(&run, globe(&run)));
    }
    assert_eq!(strongest, 1.0, "the cart passes through the kiln probe");
    let end = at(&run, "cart");
    assert_eq!(
        kiln_light(&run, globe(&run)),
        0.0,
        "past the kiln probe at {end:?}"
    );
    assert_eq!(
        room_light(&run, globe(&run)),
        1.0,
        "the room's light at {end:?}"
    );
    // The cart rolls past the probe's centre (X 3.2) into the kiln room
    // and stops at the east Track Stop (X 5.63).
    assert!((4.4..5.63).contains(&end[0]), "{start:?} -> {end:?}");
    assert!(
        (end[1] - start[1]).abs() < 0.1,
        "stays on the track: {end:?}"
    );
}

#[test]
fn belt_crossing_sample_courier_crosses_both_conveyors_to_receiving() {
    let mut run = play("belt-crossing", "loading-bay.scene.json");
    assert_eq!(text(&run, "status-ui_text"), None);
    // W drives along the bay from Dispatch (Z 3.65) across both belts at
    // three metres a second. The radio reports the delivery when the courier
    // reaches the receiving pad (Z -3.86, within 0.66), and not before.
    let on_pad = |p: [f32; 3]| p[0].abs() < 1.15 && (p[2] + 3.86).abs() < 0.66;
    let mut reached = None;
    for tick in 1..=ticks(2.5) {
        step_input(&mut run, axes(&[("move_z", -1.0)]));
        let courier = at(&run, "courier");
        if on_pad(courier) {
            reached.get_or_insert(tick);
        }
        let reported = text(&run, "status-ui_text").is_some();
        assert!(!reported || reached.is_some(), "early at {courier:?}");
        // The script sees the position before this tick's move.
        assert!(
            reported || reached.is_none_or(|first| tick <= first + 1),
            "late at {courier:?}"
        );
        if tick == ticks(2.0) {
            assert!(courier[2] < -1.65, "past the eastbound belt: {courier:?}");
        }
    }
    let end = at(&run, "courier");
    assert!(on_pad(end), "{end:?}");
    assert_eq!(
        text(&run, "status-ui_text").as_deref(),
        Some("Delivery received")
    );
}

#[test]
fn belt_crossing_sample_crates_share_one_graph_in_two_colours() {
    use rot_scene::MaterialNodeKind;
    let run = play("belt-crossing", "loading-bay.scene.json");
    let scene = game(&run).component_scene().unwrap();
    let material = |id: &str| &scene.materials[id];
    let (red, teal) = (
        material("material-belt-crossing-red-crate"),
        material("material-belt-crossing-teal-crate"),
    );
    // One graph and one shader, with a Color parameter each instance sets.
    assert_eq!(red.surface_shader, teal.surface_shader);
    let shader = red.surface_shader.as_deref().expect("the graph compiles");
    assert!(shader.contains("paint: vec3<f32>"), "{shader}");
    assert_eq!(red.shader_parameters["paint"], [0.72, 0.12, 0.08, 0.0]);
    assert_eq!(teal.shader_parameters["paint"], [0.08, 0.48, 0.52, 0.0]);
    // Its Stripe Mask function places Belt Scroll.
    let graph = red.material_graph.as_ref().unwrap().authored();
    let inner: Vec<_> = graph
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            MaterialNodeKind::Function { function, body, .. }
                if function == "matfn-belt-crossing-stripe-mask" =>
            {
                Some(body)
            }
            _ => None,
        })
        .flat_map(|body| &body.nodes)
        .filter_map(|node| match &node.kind {
            MaterialNodeKind::Function { function, .. } => Some(function.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(inner, ["matfn-belt-crossing-belt-scroll"]);
    let painted = |id: &str| {
        scene
            .objects
            .iter()
            .filter(|object| {
                object.components.iter().any(|component| {
                    matches!(&component.kind,
                        rot_scene::component_scene::Component::MeshRenderer { material, .. }
                            if material.as_deref() == Some(id))
                })
            })
            .count()
    };
    assert_eq!(painted("material-belt-crossing-red-crate"), 1);
    assert_eq!(painted("material-belt-crossing-teal-crate"), 2);
}

#[test]
fn harbor_bell_sample_plays_its_cue_once_at_startup() {
    use rot_scene::component_audio::SourceAction;
    let mut run = play("harbor-bell", "harbor-bell.scene.json");
    let mut plays = Vec::new();
    for tick in 0..=ticks(7.0) {
        if tick > 0 {
            run.step().unwrap();
        }
        let batch = run.app().audio_batch();
        let commands = batch.map_or(&[][..], |batch| &batch.commands);
        plays.extend(
            commands
                .iter()
                .filter(|c| c.source_id == "cue-component" && c.action == SourceAction::Play)
                .map(|_| tick),
        );
    }
    assert_eq!(plays, [0], "one Play when Play starts");
}

#[test]
fn music_on_the_beat_sample_drums_on_a_beat_and_changes_the_music_on_a_bar() {
    use rot_scene::component_audio::{BeatOrder, SourceAction};
    let mut run = play_with("music-on-the-beat", "beat.scene.json", |app| {
        app.audio = rot_app::audio::Output::offline(Default::default());
        app.set_sounds(sample_sounds("music-on-the-beat"));
    });
    let mut orders = Vec::new();
    let mut second_bar = None;
    let shown = |run: &Run| text(run, "place-text").unwrap();
    while run.tick() < ticks(12.0) {
        let input = match run.tick() {
            tick if tick == ticks(0.8) => press("drum"),
            tick if tick == ticks(6.0) => press("battle"),
            _ => ActionFrame::default(),
        };
        step_input(&mut run, input);
        if shown(&run) == "Bar 2, beat 1" {
            second_bar.get_or_insert(run.tick());
        }
        let batch = run.app().audio_batch();
        for command in batch.map_or(&[][..], |batch| &batch.commands) {
            if let SourceAction::AtBeat(at) = command.action {
                orders.push((command.source_id.clone(), at.beat, at.what));
            }
        }
    }
    // Four beats at 96 a minute take 2.5 s.
    let second_bar = second_bar.expect("a second bar");
    assert!(second_bar.abs_diff(ticks(2.5)) <= 2, "{second_bar}");
    // Beat 3 is at 1.25 s, and bar 4 at 7.5 s.
    let [drum, calm, battle] = &orders[..] else {
        panic!("{orders:?}");
    };
    assert_eq!((drum.0.as_str(), drum.1), ("drum-source", 2));
    assert_eq!((calm.0.as_str(), calm.1), ("calm", 12));
    assert_eq!(calm.2, BeatOrder::FadeOut(1.0));
    assert_eq!((battle.0.as_str(), battle.1), ("battle", 12));
    // 4.5 s of battle at 150 a minute: bar 4 and 11 beats.
    assert_eq!(shown(&run), "Bar 6, beat 4");
}

#[test]
fn runner_wave_sample_masks_the_wave_to_the_right_arm() {
    // Bones, by scene order.
    const RIGHT_ARM: &str = "runner-rig-node-32";
    const LEFT_UP_LEG: &str = "runner-rig-node-4";
    let rotation = |run: &Run, id: &str| {
        let scene = game(run).component_scene().unwrap();
        let index = scene.objects.iter().position(|o| o.id == id).unwrap();
        game(run).component_transforms().unwrap()[index].rotation
    };
    let run_for = |presses: usize| {
        let mut run = play("runner-wave", "run-and-wave.scene.json");
        for _ in 0..presses {
            step_input(&mut run, press("wave"));
            run.step().unwrap();
        }
        while run.tick() < ticks(1.0) {
            run.step().unwrap();
        }
        run
    };
    let plain = run_for(0);
    // Two presses: Off -> Half -> Full.
    let waving = run_for(2);
    assert_eq!(
        text(&waving, "wave-label-ui_text").as_deref(),
        Some("Wave  ·  Full")
    );
    let (wave, still) = (rotation(&waving, RIGHT_ARM), rotation(&plain, RIGHT_ARM));
    let moved = (0..3)
        .map(|i| (wave[i] - still[i]).abs())
        .fold(0.0, f32::max);
    assert!(moved > 0.2, "the right arm waves: {moved} rad");
    // The Wave clip's extreme left-leg key is outside the shoulder mask.
    assert_eq!(
        rotation(&waving, LEFT_UP_LEG),
        rotation(&plain, LEFT_UP_LEG)
    );
}

#[test]
fn retarget_sample_points_both_characters_limbs_the_same_way() {
    // (Runner bone, its child, Mannequin bone, its child), by object name.
    const LIMBS: [(&str, &str, &str, &str); 4] = [
        ("LeftArm", "LeftForeArm", "upperarm_l", "lowerarm_l"),
        ("RightArm", "RightForeArm", "upperarm_r", "lowerarm_r"),
        ("LeftUpLeg", "LeftLeg", "thigh_l", "calf_l"),
        ("RightUpLeg", "RightLeg", "thigh_r", "calf_r"),
    ];
    let direction = |game: &rot_behavior::Runtime, from: &str, to: &str| {
        let scene = game.component_scene().unwrap();
        let index = |name: &str| {
            let found: Vec<_> = scene
                .objects
                .iter()
                .enumerate()
                .filter(|(_, object)| object.name == name)
                .collect();
            assert_eq!(found.len(), 1, "one {name}");
            found[0].0
        };
        let world = game.world_matrices().unwrap();
        (world[index(to)].w_axis.truncate() - world[index(from)].w_axis.truncate()).normalize()
    };
    // The Runner's limb directions, once each pair points the same way.
    let check = |game: &rot_behavior::Runtime, route: &str| {
        LIMBS.map(|(bone, child, other, other_child)| {
            let runner = direction(game, bone, child);
            let mannequin = direction(game, other, other_child);
            let degrees = runner.angle_between(mannequin).to_degrees();
            assert!(
                degrees < 1.0,
                "{route}: {bone} points {runner} and {other} {mannequin}, {degrees}° apart"
            );
            eprintln!("{route}: {bone} and {other} are {degrees:.4}° apart");
            runner
        })
    };

    // The built game's player, from the imported project.
    let mut run = play("retarget", "retarget.scene.json");
    while run.tick() < ticks(0.25) {
        run.step().unwrap();
    }
    let earlier = check(game(&run), "player at 0.25 s");
    while run.tick() < ticks(0.5) {
        run.step().unwrap();
    }
    let later = check(game(&run), "player");
    // The Run clip swings the limbs in between.
    let moved = earlier
        .iter()
        .zip(&later)
        .map(|(a, b)| a.angle_between(*b).to_degrees())
        .fold(0.0, f64::max);
    eprintln!("the limbs moved up to {moved:.1}° from 0.25 s to 0.5 s");
    assert!(moved > 10.0, "the limbs moved {moved}°");

    // Editor Play steps the same scene in the behaviour engine with the
    // clips the editor's asset snapshot holds.
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/retarget");
    let scene = ComponentScene::read_project_scene(&example.join("retarget.scene.json")).unwrap();
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("reference-sample-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..ticks(0.5) {
        engine.step(&mut editor).unwrap();
    }
    check(&editor, "editor Play");
}

#[test]
fn root_motion_sample_walks_its_route_from_the_clip_and_stops_at_the_wall() {
    // The figure starts at (-1.8, 0, -5) facing +Z. Its Route clip walks
    // 4.8 m, turns left, walks 3.6 m, turns right and walks on 6 m, which
    // the wall at z = 2.5 cuts short.
    let pose = |run: &Run, id: &str| {
        let scene = game(run).component_scene().unwrap();
        let index = scene.objects.iter().position(|o| o.id == id).unwrap();
        game(run).component_transforms().unwrap()[index].clone()
    };
    let mut run = play("root-motion", "route.scene.json");
    let close = |at: [f32; 3], x: f32, z: f32| (at[0] - x).abs() < 0.03 && (at[2] - z).abs() < 0.03;
    while run.tick() < ticks(4.0) {
        run.step().unwrap();
    }
    let walker = pose(&run, "walker");
    assert!(
        close(walker.translation, -1.8, -0.2),
        "first leg: {walker:?}"
    );
    assert!(walker.rotation[1].abs() < 1e-3, "{walker:?}");
    while run.tick() < ticks(8.0) {
        run.step().unwrap();
    }
    let walker = pose(&run, "walker");
    assert!(
        close(walker.translation, 1.8, -0.2),
        "after the left turn: {walker:?}"
    );
    assert!(
        (walker.rotation[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "facing +X: {walker:?}"
    );
    while run.tick() < ticks(15.0) {
        run.step().unwrap();
    }
    let walker = pose(&run, "walker");
    // The capsule's 0.3 m radius meets the wall's near face at z = 2.35.
    assert!(
        (walker.translation[0] - 1.8).abs() < 0.03 && (1.9..2.1).contains(&walker.translation[2]),
        "stopped at the wall instead of reaching z = 5.8: {walker:?}"
    );
    assert!(walker.rotation[1].abs() < 1e-3, "{walker:?}");
    // The bone keeps its place under the walker while the clip plays.
    let root = pose(&run, "walker-rig-root");
    assert_eq!([root.translation[0], root.translation[2]], [0.0, 0.0]);
    assert!(root.rotation[1].abs() < 1e-6, "{root:?}");
}

/// The Directions scene's bone poses at one tick, worked out from the clips
/// alone: the blend point and normalised time Play reports, the published
/// blend weights, and the Breathe layer added from its first frame inside
/// Torso. Returns (object index, expected pose) for every bone.
fn directions_expected(
    run: &Run,
    clips: &rot_behavior::Clips,
) -> Vec<(usize, rot_scene::Transform)> {
    use rot_scene::component_scene::Component;
    use rot_scene::{blend_space::BlendSpace, LayerPoseSample, MotionPoseSample, PoseSample};
    let scene = game(run).component_scene().unwrap();
    let animator = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::Animator {
                binding,
                state_machine: Some(machine),
                ..
            } => Some((binding, machine)),
            _ => None,
        })
        .unwrap();
    let (binding, machine) = animator;
    let index = |id: &str| scene.objects.iter().position(|o| o.id == id).unwrap();
    let bones: Vec<usize> = binding.targets.values().map(|id| index(id)).collect();
    let mut touched = bones.clone();
    touched.sort_unstable();
    let local = touched
        .iter()
        .enumerate()
        .map(|(local, &object)| (object, local))
        .collect();
    let authored: Vec<_> = scene.objects.iter().map(|o| o.transform.clone()).collect();
    let tracks = |clip: &rot_scene::Clip, inside: &dyn Fn(&str) -> bool| -> Vec<(usize, usize)> {
        clip.tracks()
            .iter()
            .enumerate()
            .filter(|(_, track)| inside(&track.node))
            .map(|(channel, track)| (channel, index(&binding.targets[&track.node])))
            .collect()
    };
    let snapshot = &game(run).animator_snapshots()[0];
    let float = |name: &str| match snapshot.params[name] {
        rot_behavior::RuntimeParamValue::Float(value) => f64::from(value),
        _ => unreachable!(),
    };
    let blend = machine.states[0].blend.as_ref().unwrap();
    let space = BlendSpace::new(
        blend
            .children
            .iter()
            .map(|child| [child.threshold, child.threshold_y]),
    )
    .unwrap();
    let mut weights = Vec::new();
    space.weights([float("move_x"), float("move_y")], &mut weights);
    let child_tracks: Vec<_> = blend
        .children
        .iter()
        .map(|child| tracks(&clips[&child.clip], &|_| true))
        .collect();
    let phase = f64::from(snapshot.normalized_time);
    let motion =
        MotionPoseSample::weighted(blend.children.iter().zip(&child_tracks).zip(&weights).map(
            |((child, tracks), weight)| {
                let clip = &clips[&child.clip];
                (
                    PoseSample {
                        clip,
                        tracks,
                        seconds: phase * f64::from(clip.duration()),
                        looping: true,
                    },
                    *weight,
                )
            },
        ))
        .unwrap();
    let layer = &machine.layers[0];
    let mask = format!("{}/", layer.mask_root);
    let layer_clip = &clips[&layer.clip];
    let layer_tracks = tracks(layer_clip, &|node| {
        node == layer.mask_root || node.starts_with(&mask)
    });
    let mut out = authored.clone();
    rot_scene::apply_layered_motion_poses_with(
        &authored,
        &touched,
        &local,
        None,
        motion,
        1.0,
        [LayerPoseSample {
            sample: PoseSample {
                clip: layer_clip,
                tracks: &layer_tracks,
                seconds: run.tick() as f64 * DT.as_secs_f64(),
                looping: true,
            },
            weight: float("breathe"),
            additive_reference: Some(0.0),
        }],
        &mut Default::default(),
        &mut out,
    )
    .unwrap();
    bones
        .into_iter()
        .map(|bone| (bone, out[bone].clone()))
        .collect()
}

#[test]
fn root_motion_directions_sample_blends_on_two_parameters_with_breathing_added() {
    // examples/content/root-motion/directions.scene.json: Assets/steer.lua
    // holds each point for 120 ticks: (0, 0), (0, 1), (1, 0), (0, -1),
    // (-1, 0), then (0.5, 0.5).
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/root-motion");
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("directions-clips-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, _) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    let clips = rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap();
    let points = [
        [0.0, 0.0],
        [0.0, 1.0],
        [1.0, 0.0],
        [0.0, -1.0],
        [-1.0, 0.0],
        [0.5, 0.5],
    ];

    let record = || {
        let mut run = play("root-motion", "directions.scene.json");
        let mut seen = Vec::new();
        for (hold, point) in points.iter().enumerate() {
            // Late in each hold, and one tick past its middle.
            for tick in [hold as u64 * 120 + 61, hold as u64 * 120 + 110] {
                while run.tick() < tick {
                    run.step().unwrap();
                }
                let snapshot = &game(&run).animator_snapshots()[0];
                let float = |name: &str| match snapshot.params[name] {
                    rot_behavior::RuntimeParamValue::Float(value) => value,
                    _ => unreachable!(),
                };
                assert_eq!([float("move_x"), float("move_y")], *point, "tick {tick}");
                let poses = game(&run).component_transforms().unwrap();
                for (bone, expected) in directions_expected(&run, &clips) {
                    let actual = &poses[bone];
                    for axis in 0..3 {
                        for (a, e) in [
                            (actual.translation[axis], expected.translation[axis]),
                            (actual.rotation[axis], expected.rotation[axis]),
                            (actual.scale[axis], expected.scale[axis]),
                        ] {
                            assert!(
                                (a - e).abs() < 1e-4,
                                "tick {tick} at {point:?}: bone {bone} is {actual:?}, expected {expected:?}"
                            );
                        }
                    }
                }
                seen.push(poses.to_vec());
            }
        }
        seen
    };
    let first = record();
    // Leaning forward at (0, 1) and back at (0, -1) differ; the hips, outside
    // the Breathe mask, never take Breathe's 0.2 m rise.
    let torso = |sample: &[rot_scene::Transform]| {
        let scene =
            ComponentScene::read_project_scene(&example.join("directions.scene.json")).unwrap();
        let at = |id: &str| scene.objects.iter().position(|o| o.id == id).unwrap();
        (
            sample[at("walker-rig-torso")].rotation[0],
            sample[at("walker-rig-hips")].translation[1],
        )
    };
    let (forward, forward_hips) = torso(&first[2]);
    let (back, back_hips) = torso(&first[6]);
    assert!(forward > back + 0.1, "lean {forward} vs {back}");
    for hips in [forward_hips, back_hips] {
        assert!(hips < 0.97, "the hips stay at about 0.95 m: {hips}");
    }
    // A second run from the same files poses every object identically.
    assert_eq!(record(), first);
}

#[test]
fn root_motion_climb_sample_reaches_its_ledge_the_same_in_editor_play_and_the_player() {
    // examples/content/root-motion/climb.scene.json: the figure starts at
    // (0, 0, -1). Its Climb layer walks 0.4 m, rises 0.52 m in place, walks
    // 1 m on over the 0.5 m ledge and stands; Assets/climb.lua turns the
    // layer off after 140 ticks.
    let walker = |runtime: &rot_behavior::Runtime| {
        let scene = runtime.component_scene().unwrap();
        let index = scene.objects.iter().position(|o| o.id == "walker").unwrap();
        runtime.component_transforms().unwrap()[index].translation
    };
    let checkpoints = [0.5, 1.3, 3.0];
    let mut run = play("root-motion", "climb.scene.json");
    let mut player = Vec::new();
    for seconds in checkpoints {
        while run.tick() < ticks(seconds) {
            run.step().unwrap();
        }
        player.push(walker(game(&run)));
    }
    let [floor, risen, ledge] = [player[0], player[1], player[2]];
    assert!(
        floor[1].abs() < 0.03 && (floor[2] + 0.6).abs() < 0.03,
        "{floor:?}"
    );
    assert!(
        (risen[1] - 0.52).abs() < 0.03 && (risen[2] + 0.6).abs() < 0.03,
        "{risen:?}"
    );
    assert!(
        (0.48..0.56).contains(&ledge[1]) && (ledge[2] - 0.4).abs() < 0.03,
        "on the ledge: {ledge:?}"
    );

    // Editor Play steps the same scene in the behaviour engine.
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/root-motion")
        .canonicalize()
        .unwrap();
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("climb-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &project.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example.join("climb.scene.json")).unwrap();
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
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
    let mut editor = engine.reset_component(&scene, 0).unwrap();
    let mut tick = 0;
    for (seconds, expected) in checkpoints.into_iter().zip(&player) {
        while tick < ticks(seconds) {
            engine.step(&mut editor).unwrap();
            tick += 1;
        }
        let at = walker(&editor);
        // The controller settles onto the ledge within 0.1 mm differently
        // in the two; the clip's travel itself matches to 1e-6.
        assert!(
            (0..3).all(|axis| (at[axis] - expected[axis]).abs() < 1e-3),
            "editor Play at {seconds} s: {at:?}, the player: {expected:?}"
        );
    }
}

#[test]
fn two_bone_ik_sample_keeps_the_hand_on_the_swinging_lever() {
    let position = |run: &Run, id: &str| {
        let scene = game(run).component_scene().unwrap();
        let index = scene.objects.iter().position(|o| o.id == id).unwrap();
        game(run).world_matrices().unwrap()[index].w_axis.truncate()
    };
    let mut run = play("two-bone-ik", "lever.scene.json");
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    while run.tick() < ticks(5.0) {
        run.step().unwrap();
        let grip = position(&run, "lever-grip");
        // RightHand reaches the grip on every tick.
        let gap = (position(&run, "runner-rig-node-34") - grip).length();
        assert!(
            gap < 0.01,
            "tick {}: the hand is {gap} m from the grip",
            run.tick()
        );
        low = low.min(grip.z);
        high = high.max(grip.z);
    }
    assert!(high - low > 0.15, "the lever swings: {low}..{high}");
    // The elbow (RightForeArm) bends back toward the hint, not forward.
    let elbow = position(&run, "runner-rig-node-33");
    let shoulder = position(&run, "runner-rig-node-32");
    let line = (position(&run, "lever-grip") - shoulder).normalize();
    let off = (elbow - shoulder) - line * (elbow - shoulder).dot(line);
    assert!(off.z < 0.0, "the elbow points back: {off}");
}

#[test]
fn two_bone_ik_sample_head_follows_the_ball_and_the_feet_stand_on_step_and_ramp() {
    use rot_scene::component_scene::Component;
    const HEAD: &str = "runner-rig-node-29";
    const HIPS: &str = "runner-rig-node-3";
    const FEET: [&str; 2] = ["runner-rig-node-6", "runner-rig-node-11"];
    // The origin and the unit X, Y and Z axes of an object, in the world.
    let world = |run: &Run, id: &str| {
        let scene = game(run).component_scene().unwrap();
        let index = scene.objects.iter().position(|o| o.id == id).unwrap();
        let matrix = game(run).world_matrices().unwrap()[index];
        let axis = |column: [f64; 3]| {
            let length = column.iter().map(|value| value * value).sum::<f64>().sqrt();
            column.map(|value| value / length)
        };
        (
            matrix.w_axis.truncate().to_array(),
            [
                axis(matrix.x_axis.truncate().to_array()),
                axis(matrix.y_axis.truncate().to_array()),
                axis(matrix.z_axis.truncate().to_array()),
            ],
        )
    };
    // The same sample with no Stick to Ground: the clip's feet.
    let mut animated = play_edited(
        "two-bone-ik",
        "look-and-stand.scene.json",
        |scene| {
            for object in &mut scene.objects {
                for component in &mut object.components {
                    if let Component::TwoBoneIk(ik) = &mut component.kind {
                        ik.stick_to_ground = None;
                    }
                }
            }
        },
        |_| {},
    );
    let mut run = play("two-bone-ik", "look-and-stand.scene.json");
    // The ground under a point: the Step's top on the left; the Ramp's top,
    // turned `TILT` about X through (0, -0.05, 0), on the right.
    const TILT: f64 = -0.22;
    let surface = |side: usize, z: f64| {
        if side == 0 {
            0.08
        } else {
            -0.05 - TILT.tan() * z
        }
    };
    // `v` turned by `TILT` about X: how Match Rotation tilts a foot there.
    let tilted = |v: [f64; 3]| {
        let (sin, cos) = TILT.sin_cos();
        [v[0], v[1] * cos - v[2] * sin, v[1] * sin + v[2] * cos]
    };
    let close =
        |a: [f64; 3], b: [f64; 3], within: f64| (0..3).all(|i| (a[i] - b[i]).abs() < within);
    let (mut on_target, mut counted) = (0, 0);
    let (mut left, mut right) = (f64::MAX, f64::MIN);
    while run.tick() < ticks(8.0) {
        run.step().unwrap();
        animated.step().unwrap();
        let tick = run.tick();
        for (side, foot) in FEET.into_iter().enumerate() {
            let (at, axes) = world(&run, foot);
            let (clip, clip_axes) = world(&animated, foot);
            assert!(clip[1] < 0.15, "tick {tick}: the clip lifts {foot}");
            // The ankle stands as high over its surface as the clip holds
            // it over the runner's own ground, straight above the clip's.
            let over = at[1] - surface(side, at[2]);
            assert!(
                (over - clip[1]).abs() < 2e-3 && (at[0] - clip[0]).hypot(at[2] - clip[2]) < 2e-3,
                "tick {tick}: {foot} at {at:?}, the clip's at {clip:?}"
            );
            for (axis, clip_axis) in axes.into_iter().zip(clip_axes) {
                let expected = if side == 0 {
                    clip_axis
                } else {
                    tilted(clip_axis)
                };
                assert!(close(axis, expected, 1e-3), "tick {tick}: {foot} {axis:?}");
            }
        }
        // The hips went down by the right foot's drop down the ramp.
        let drop = world(&animated, HIPS).0[1] - world(&run, HIPS).0[1];
        let ramp = -surface(1, world(&animated, FEET[1]).0[2]);
        assert!((drop - ramp).abs() < 2e-3, "tick {tick}: {drop} {ramp}");
        if tick > ticks(1.0) {
            let (head, [_, _, facing]) = world(&run, HEAD);
            let ball = world(&run, "ball").0;
            let to: Vec<f64> = (0..3).map(|i| ball[i] - head[i]).collect();
            let length = to.iter().map(|value| value * value).sum::<f64>().sqrt();
            let cos = (0..3).map(|i| facing[i] * to[i] / length).sum::<f64>();
            counted += 1;
            on_target += usize::from(cos.clamp(-1.0, 1.0).acos().to_degrees() < 8.0);
            let heading = facing[0].atan2(facing[2]).to_degrees();
            left = left.min(heading);
            right = right.max(heading);
        }
    }
    assert!(on_target * 10 >= counted * 8, "{on_target} of {counted}");
    assert!(right - left > 90.0, "the head turned {left}..{right}");
}

#[test]
fn ragdoll_sample_runner_goes_limp_and_comes_to_rest_on_the_track() {
    // The bones Create Ragdoll gave a Rigid Body: Hips, Spine, Head, the
    // arms and forearms, the upper and lower legs.
    const BONES: [&str; 11] = [
        "runner-rig-node-3",
        "runner-rig-node-14",
        "runner-rig-node-29",
        "runner-rig-node-18",
        "runner-rig-node-19",
        "runner-rig-node-32",
        "runner-rig-node-33",
        "runner-rig-node-4",
        "runner-rig-node-5",
        "runner-rig-node-9",
        "runner-rig-node-10",
    ];
    let positions = |run: &Run| {
        let scene = game(run).component_scene().unwrap();
        let world = game(run).world_matrices().unwrap();
        BONES
            .iter()
            .map(|id| {
                let index = scene.objects.iter().position(|o| o.id == *id).unwrap();
                world[index].w_axis.truncate()
            })
            .collect::<Vec<_>>()
    };
    let mut run = play("ragdoll", "swinging-log.scene.json");
    step(&mut run, ticks(1.0));
    let running = positions(&run);
    assert!(running[0].y > 0.4, "the runner is upright: {}", running[0]);
    let mut lowest = f64::MAX;
    let mut before = running;
    let mut moved = 0.0f64;
    while run.tick() < ticks(5.0) {
        run.step().unwrap();
        let now = positions(&run);
        lowest = now.iter().map(|p| p.y).fold(lowest, f64::min);
        if run.tick() > ticks(4.5) {
            let most = now
                .iter()
                .zip(&before)
                .map(|(a, b)| a.distance(*b))
                .fold(0.0, f64::max);
            moved = moved.max(most / DT.as_secs_f64());
        }
        before = now;
    }
    // No bone went below the track's surface, at y = 0.
    assert!(lowest > 0.0, "a bone went below the floor: {lowest}");
    for (id, at) in BONES.iter().zip(&positions(&run)) {
        assert!(at.y < 0.35, "{id} lies on the track: {at}");
        assert!(
            at.x.abs() < 1.3 && (-8.0..6.0).contains(&at.z),
            "{id} is on the track: {at}"
        );
    }
    assert!(moved < 0.05, "a bone still moves at {moved} m/s");
    let scene = game(&run).component_scene().unwrap();
    let rig = scene.objects.iter().find(|o| o.id == "runner-rig").unwrap();
    let animator = rig
        .components
        .iter()
        .find(|c| c.id == "runner-rig-animator")
        .unwrap();
    assert!(!animator.enabled, "the Animator is off");
}

/// The log's hit is what fells the runner, not a place on the track.
#[test]
fn ragdoll_sample_runner_runs_on_past_a_log_that_cannot_hit() {
    use rot_scene::component_scene::Component;
    let falls = |hits: bool| {
        let edit = |scene: &mut ComponentScene| {
            let bar = scene.objects.iter_mut().find(|o| o.id == "log-bar");
            for part in &mut bar.unwrap().components {
                if matches!(part.kind, Component::Collider { .. }) {
                    part.enabled = hits;
                }
            }
        };
        let mut run = play_edited("ragdoll", "swinging-log.scene.json", edit, |_| {});
        while run.tick() < ticks(3.0) {
            run.step().unwrap();
            let scene = game(&run).component_scene().unwrap();
            let rig = scene.objects.iter().find(|o| o.id == "runner-rig").unwrap();
            let mut parts = rig.components.iter();
            if parts.any(|part| part.id == "runner-rig-animator" && !part.enabled) {
                return Some((run.tick(), at(&run, "runner-rig")[2]));
            }
        }
        None
    };
    assert_eq!(falls(false), None);
    let (tick, z) = falls(true).expect("the log hits the runner");
    // Under the log's pivot, at z 0.42, or within its swing before it.
    assert!((-1.2..0.6).contains(&z), "hit at z {z}, tick {tick}");
}

#[test]
fn ragdoll_get_up_sample_runner_falls_gets_up_and_runs_on() {
    use rot_scene::component_scene::Component;
    let bones = |run: &Run| {
        let scene = game(run).component_scene().unwrap();
        let world = game(run).world_matrices().unwrap();
        let bodies = scene.objects.iter().zip(world).filter(|(object, _)| {
            object.id.starts_with("runner-rig-node-")
                && object
                    .components
                    .iter()
                    .any(|part| matches!(part.kind, Component::RigidBody { .. }))
        });
        bodies
            .map(|(_, world)| world.w_axis.truncate())
            .collect::<Vec<_>>()
    };
    let animating = |run: &Run| {
        let scene = game(run).component_scene().unwrap();
        let rig = scene.objects.iter().find(|o| o.id == "runner-rig").unwrap();
        rig.components
            .iter()
            .any(|part| part.enabled && matches!(part.kind, Component::Animator { .. }))
    };
    let mut run = play("ragdoll", "get-up.scene.json");
    let mut falls = 0;
    let mut rises = 0;
    let mut on = true;
    let mut before = bones(&run);
    assert_eq!(before.len(), 11);
    let mut seen = Vec::new();
    while run.tick() < ticks(30.0) {
        run.step().unwrap();
        let now = bones(&run);
        // The hips come first of the bones.
        let hips = now[0];
        let far = now
            .iter()
            .zip(&before)
            .map(|(a, b)| a.distance(*b))
            .fold(0.0, f64::max);
        assert!(far < 0.35, "a bone jumped {far} at {}", run.tick());
        let next = animating(&run);
        if on && !next {
            falls += 1;
        }
        if !on && next {
            rises += 1;
            assert!(far < 1e-3, "rises from the fallen pose: {far}");
            assert!(hips.y < 0.35, "the hips lie low: {hips:?}");
            seen.push(run.tick());
        }
        // Two and a half seconds later it stands or runs.
        if seen
            .last()
            .is_some_and(|tick| run.tick() == tick + ticks(2.4))
        {
            assert!(hips.y > 0.45, "up again: {hips:?}");
        }
        // The hips, spine and head stay on the track; nothing holds them
        // exactly at its surface. An arm or a leg turns the short way into
        // the clip and may pass through it.
        for bone in [now[0], now[5], now[8]] {
            assert!(bone.y > -0.1, "sinks into the track: {bone}");
            assert!(bone.x.abs() < 1.5, "off the track: {bone}");
        }
        on = next;
        before = now;
    }
    assert!(falls >= 2 && rises >= 2, "{falls} falls, {rises} rises");
}

#[test]
fn vehicle_sample_buggy_drives_over_the_bumps_and_ramp_to_the_finish() {
    let mut run = play("vehicle", "buggy-course.scene.json");
    step(&mut run, ticks(1.0));
    // Parked on its springs, its wheels on the ground.
    let parked = at(&run, "buggy");
    // Radius 0.38 plus rest length 0.3, less 0.07 m of spring under 900 kg.
    assert!((parked[1] - 0.61).abs() < 0.01, "{parked:?}");
    assert!(!enabled(&run, "finish-flag"));
    // Recorded input: full throttle, wheels straight. The bumps are at
    // z 30, 26 and 22, the 15° ramp runs from z 12 up to z 2.3, 2.6 m
    // high, and the finish box spans z -13.66 to -17.66 on the platform.
    let mut climbed = false;
    let mut finished = None;
    while run.tick() < ticks(13.0) {
        step_input(&mut run, axes(&[("throttle", 1.0)]));
        let buggy = at(&run, "buggy");
        assert!(buggy[0].abs() < 1.0, "stays in its lane: {buggy:?}");
        climbed |= buggy[2] < 2.0 && buggy[1] > 2.6 + 0.4;
        if enabled(&run, "finish-flag") {
            finished = Some((run.tick(), buggy));
            break;
        }
    }
    let (tick, buggy) = finished.expect("the banner goes up");
    assert!(climbed, "up the ramp and onto the platform");
    assert!(tick < ticks(12.0), "finished at tick {tick}");
    // The buggy's 3.1 m box reaches into the finish box.
    assert!(
        (-19.3..-12.1).contains(&buggy[2]),
        "at the finish box: {buggy:?}"
    );
}

#[test]
fn graphics_settings_sample_switches_levels_and_keeps_the_choice() {
    use rot_app::Application;
    use rot_scene::quality::PlayerQuality;
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/graphics-settings");
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(example.join(".rot-project.json")).unwrap()).unwrap();
    let player: rot_app::creation::PlayerWindow =
        serde_json::from_value(project["player"].clone()).unwrap();
    let saves = tempfile::tempdir().unwrap();
    let store = rot_support::save_data::SaveStore::for_game(
        &saves.path().canonicalize().unwrap(),
        "Graphics",
    )
    .unwrap();
    let start = |store: &rot_support::save_data::SaveStore| {
        let mut run = play_with("graphics-settings", "settings.scene.json", |app| {
            app.set_quality_settings(player.quality_settings());
            app.set_save_store(store.clone());
        });
        step(&mut run, 1);
        run
    };
    let level = |run: &Run| game(run).quality_choice().level;
    let click = |run: &mut Run, id: &str| {
        run.app_mut()
            .dispatch_game_ui(UiInput::Click(id.into()), Default::default())
            .unwrap();
        step(run, 1);
    };

    let mut run = start(&store);
    assert_eq!(level(&run), PlayerQuality::High);
    assert_eq!(
        text(&run, "status-text").as_deref(),
        Some("High  |  Scale 100%  |  4x AA  |  Shadows 2048  |  LOD 1.00")
    );
    click(&mut run, "low");
    let low = run.app().quality().unwrap();
    assert_eq!(level(&run), PlayerQuality::Low);
    assert_eq!(
        (
            low.anti_aliasing,
            low.render_scale.get(),
            low.shadow_resolution
        ),
        (Some(1), 0.7, Some(512))
    );
    assert_eq!(
        text(&run, "status-text").as_deref(),
        Some("Low  |  Scale 70%  |  1x AA  |  Shadows 512  |  LOD 0.50")
    );
    // The slider snaps to steps of 0.05.
    run.app_mut()
        .dispatch_game_ui(
            UiInput::ValueChanged("scale".into(), 0.61),
            Default::default(),
        )
        .unwrap();
    step(&mut run, 1);
    assert_eq!(run.app().quality().unwrap().render_scale.get(), 0.6);
    assert_eq!(level(&run), PlayerQuality::Low);
    click(&mut run, "medium");
    assert_eq!(run.app().quality().unwrap().render_scale.get(), 0.85);
    assert_eq!(run.app().quality().unwrap().anti_aliasing, Some(2));
    assert!(game(&run).flush_saves().is_empty());

    // The next launch with the same saves starts at Medium.
    let again = start(&store);
    assert_eq!(level(&again), PlayerQuality::Medium);
    assert_eq!(
        text(&again, "status-text").as_deref(),
        Some("Medium  |  Scale 85%  |  2x AA  |  Shadows 1024  |  LOD 0.75")
    );
}

#[test]
fn graphics_settings_sample_window_rows_ask_for_a_window_and_keep_the_choice() {
    use rot_app::Application;
    use rot_scene::window_settings::{WindowChange, WindowMode, WindowRequest, WindowState};
    let saves = tempfile::tempdir().unwrap();
    let store = rot_support::save_data::SaveStore::for_game(
        &saves.path().canonicalize().unwrap(),
        "Graphics",
    )
    .unwrap();
    let mut run = play_with("graphics-settings", "settings.scene.json", |app| {
        app.set_save_store(store.clone());
    });
    step(&mut run, 1);
    // Without a host window the rows read the fixed headless window.
    assert_eq!(
        text(&run, "window-status-text").as_deref(),
        Some("Windowed  |  1280 x 720  |  Display 1920 x 1080  |  Vertical Sync On")
    );
    // A host reports a 1280 x 720 display and window, as in the headless
    // gamescope check.
    let mut window = WindowState {
        mode: WindowMode::Windowed,
        width: 1280,
        height: 720,
        display_width: 1280,
        display_height: 720,
        refresh_rate: None,
        vsync: true,
    };
    run.app_mut().set_window_state(window);
    step(&mut run, 1);
    let click = |run: &mut Run, id: &str| {
        run.app_mut()
            .dispatch_game_ui(UiInput::Click(id.into()), Default::default())
            .unwrap();
        step(run, 1);
        run.app_mut().take_window_request()
    };
    let asked = |mode, size, vsync| {
        Some(WindowRequest {
            reset: false,
            change: WindowChange { mode, size, vsync },
        })
    };
    // 800 x 600, 960 x 540 and the display's own 1280 x 720 fit.
    assert_eq!(
        click(&mut run, "smaller"),
        asked(Some(WindowMode::Windowed), Some([960, 540]), None)
    );
    // The host applies it and reports.
    window.width = 960;
    window.height = 540;
    run.app_mut().set_window_state(window);
    step(&mut run, 1);
    assert_eq!(
        text(&run, "window-status-text").as_deref(),
        Some("Windowed  |  960 x 540  |  Display 1280 x 720  |  Vertical Sync On")
    );
    assert_eq!(
        click(&mut run, "smaller"),
        asked(Some(WindowMode::Windowed), Some([800, 600]), None)
    );
    assert_eq!(
        click(&mut run, "larger"),
        asked(Some(WindowMode::Windowed), Some([1280, 720]), None)
    );
    assert_eq!(
        click(&mut run, "window-mode"),
        asked(Some(WindowMode::Borderless), None, None)
    );
    assert_eq!(click(&mut run, "vsync"), asked(None, None, Some(false)));
    // The last of each field is saved for the next launch.
    assert!(game(&run).flush_saves().is_empty());
    assert_eq!(
        rot_behavior::saved_window(&store),
        Some(WindowChange {
            mode: Some(WindowMode::Borderless),
            size: Some([1280, 720]),
            vsync: Some(false),
        })
    );
}

#[test]
fn graphics_settings_sample_steps_through_the_anti_aliasing_choices() {
    use rot_scene::AntiAliasing;
    let mut run = play("graphics-settings", "settings.scene.json");
    step(&mut run, 1);
    let drawn = |run: &Run| {
        game(run)
            .draw_frame()
            .post_process()
            .cloned()
            .unwrap_or_default()
            .anti_aliasing
    };
    assert_eq!(
        text(&run, "anti-aliasing-text").as_deref(),
        Some("Anti-Aliasing: MSAA 4x")
    );
    assert_eq!(drawn(&run), AntiAliasing::Msaa4x);
    for (label, choice) in [
        ("MSAA 2x", AntiAliasing::Msaa2x),
        ("FXAA", AntiAliasing::Fxaa),
        ("TAA", AntiAliasing::Taa),
        ("Off", AntiAliasing::Off),
        ("MSAA 4x", AntiAliasing::Msaa4x),
    ] {
        run.app_mut()
            .dispatch_game_ui(UiInput::Click("anti-aliasing".into()), Default::default())
            .unwrap();
        step(&mut run, 1);
        assert_eq!(
            text(&run, "anti-aliasing-text").as_deref(),
            Some(format!("Anti-Aliasing: {label}").as_str())
        );
        assert_eq!(drawn(&run), choice, "{label}");
    }
}

#[test]
fn post_volumes_sample_changes_the_look_as_the_camera_enters_the_hall() {
    let mut run = play("post-volumes", "courtyard.scene.json");
    // What the Game camera draws: the frame's settings with the volumes
    // resolved at the camera's drawn eye, as the renderer does.
    let look = |run: &Run| {
        let frame = game(run).draw_frame();
        let base = frame.post_process().cloned().unwrap();
        let volumes = frame.hierarchy().unwrap().post_volumes();
        assert_eq!(volumes.len(), 1, "the Hall Look volume is in the frame");
        let eye = frame.transform_camera().unwrap().eye.map(f64::from);
        rot_scene::post_volume::resolve(&base, volumes, eye.into()).unwrap_or(base)
    };
    let courtyard = look(&run);
    assert_eq!(courtyard.grading.saturation, 1.1);
    assert!(!courtyard.bloom.enabled);
    // At 3.5 s the camera is at z 8.5, half a unit into the 3-unit blend.
    step(&mut run, ticks(3.5));
    assert!((at(&run, "camera")[2] - 8.5).abs() < 0.1);
    let approaching = look(&run);
    assert!(
        approaching.grading.saturation < 1.1 && approaching.grading.saturation > 0.8,
        "{}",
        approaching.grading.saturation
    );
    assert!(approaching.bloom.enabled && approaching.bloom.intensity < 0.2);
    // Well inside the hall the volume's look holds.
    step(&mut run, ticks(5.0));
    assert_eq!(at(&run, "camera")[2], -6.0);
    let hall = look(&run);
    assert_eq!(hall.grading.saturation, 0.2);
    assert_eq!(hall.grading.vignette, 0.4);
    assert!(hall.bloom.enabled);
    assert_eq!(hall.bloom.intensity, 0.6);
    // The frame keeps the scene's own settings; only the view resolves.
    assert_eq!(
        game(&run)
            .draw_frame()
            .post_process()
            .unwrap()
            .grading
            .saturation,
        1.1
    );
}

#[test]
fn camera_looks_sample_greys_the_right_view_and_keeps_the_left() {
    let run = play("camera-looks", "split.scene.json");
    let frame = game(&run).draw_frame();
    let base = frame.post_process();
    assert_eq!(base.unwrap().grading.saturation, 1.1);
    let looks = frame.hierarchy().unwrap().camera_looks();
    // What each split view draws, resolved as the renderer does for it.
    let look = |camera: &str| {
        let post = rot_scene::camera_post::look_of(looks, camera);
        rot_scene::camera_post::resolve_view(base, &[], None, post)
            .unwrap_or_else(|| base.cloned().unwrap())
    };
    assert_eq!(&*frame.active_camera().unwrap().component_id, "left-camera");
    let left = look("left-camera");
    let right = look("right-camera");
    assert_eq!(left.grading.saturation, 1.1, "the left view is the scene's");
    assert_eq!(right.grading.saturation, 0.0, "the right view is grey");
    assert_eq!(
        right.grading.vignette, 0.1,
        "unticked values are the scene's"
    );
    let outputs: Vec<_> = frame
        .camera_outputs()
        .iter()
        .map(|output| &*output.component_id)
        .collect();
    assert_eq!(
        outputs,
        ["right-camera"],
        "the right view is a split region"
    );
    // Culling Layers: the right view hides Marker, where the green block
    // is; the left view draws it, and both draw the other blocks.
    let culling = frame.hierarchy().unwrap().camera_culling();
    let layers = frame.object_layers().expect("the project's layers");
    let hides = |camera: &str, object: &str| {
        let hidden = rot_scene::camera_culling::hidden_of(culling, Some(camera));
        layers.hides(hidden, object)
    };
    assert!(hides("right-camera", "green-block"));
    assert!(!hides("left-camera", "green-block"));
    for block in ["red-block", "blue-block", "floor"] {
        assert!(!hides("right-camera", block) && !hides("left-camera", block));
    }
    // Affects Layers: the rim light reaches only Marker, the sun every layer.
    let lighting = frame.hierarchy().unwrap().lighting();
    let reaches = |light: &str, object: &str| {
        let affects = lighting.light(light).unwrap().affects_layers;
        affects & 1 << layers.layer_of(object) != 0
    };
    assert!(reaches("rim-light-spot", "green-block") && reaches("sun-light", "green-block"));
    for block in ["red-block", "blue-block", "floor"] {
        assert!(!reaches("rim-light-spot", block) && reaches("sun-light", block));
    }
}

#[test]
fn graded_look_sample_grades_the_frame_and_fades_its_colour() {
    let mut run = play_with("graded-look", "graded.scene.json", |_| {});
    // The scene's lookup table is an imported Linear data strip the
    // renderer can use.
    let table = run
        .app()
        .content
        .textures()
        .get("warm-grade")
        .cloned()
        .unwrap();
    assert_eq!(table.role, rot_assets::TextureRole::Data);
    assert_eq!(
        rot_scene::post_effects::lut_layout(table.width, table.height),
        Ok(16)
    );
    let drawn = |run: &Run| game(run).draw_frame().post_process().cloned().unwrap();
    let authored = game(&run)
        .draw_frame()
        .scene()
        .post_process
        .clone()
        .unwrap();
    assert_eq!(authored.color_lookup.texture.as_deref(), Some("warm-grade"));
    assert!(authored.film_grain.strength > 0.0);
    assert!(authored.chromatic_aberration.strength > 0.0);
    assert_eq!(authored.grading.saturation, 1.1);
    // Before the fade, after half of it and after it: the saturation
    // follows game time; everything else stays as authored.
    step(&mut run, ticks(1.5));
    assert_eq!(drawn(&run).grading.saturation, 1.1);
    step(&mut run, ticks(2.0));
    let halfway = drawn(&run).grading.saturation;
    assert!((halfway - 0.55).abs() < 0.02, "{halfway}");
    step(&mut run, ticks(2.0));
    let faded = drawn(&run);
    assert_eq!(faded.grading.saturation, 0.0);
    let mut expected = authored.clone();
    expected.grading.saturation = 0.0;
    assert_eq!(faded, expected);
    // The scene the game was loaded from keeps its own values.
    assert_eq!(
        game(&run).draw_frame().scene().post_process,
        Some(authored.clone())
    );
    // Reset starts from the scene's look again.
    run.reset().unwrap();
    assert_eq!(drawn(&run), authored);
}

#[test]
fn graded_look_turn_sample_swings_its_camera_with_motion_blur() {
    let turn = || {
        let mut run = play("graded-look", "turn.scene.json");
        let blur = game(&run).draw_frame().post_process().unwrap().motion_blur;
        assert_eq!(blur.strength, 1.0);
        assert_eq!(
            blur.quality,
            rot_scene::post_effects::MotionBlurQuality::Medium
        );
        let mut yaws = Vec::new();
        let mut times = Vec::new();
        for _ in 0..ticks(4.0) {
            run.step().unwrap();
            let frame = game(&run).draw_frame();
            let forward = frame.transform_camera().unwrap().forward;
            yaws.push((-forward[0]).atan2(-forward[2]));
            times.push(frame.shader_time());
        }
        (yaws, times)
    };
    let (yaws, times) = turn();
    // It swings 0.6 radians each way, 1.2 radians a second through the
    // middle: 0.02 a tick, a blur of about 26 pixels at 1080 lines.
    let widest = yaws.iter().fold(0_f32, |most, yaw| most.max(yaw.abs()));
    assert!((widest - 0.6).abs() < 0.01, "{widest}");
    let fastest = yaws
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0_f32, f32::max);
    assert!((fastest - 0.02).abs() < 0.001, "{fastest}");
    // Motion blur reads game time, one tick a step, and the same steps
    // turn the camera the same way.
    assert!(times
        .windows(2)
        .all(|pair| ((pair[1] - pair[0]) * 60.0 - 1.0).abs() < 1.0e-3));
    assert_eq!(turn(), (yaws, times));
}

#[test]
fn graded_look_moving_sample_slides_its_block_past_a_still_camera() {
    let slide = || {
        let mut run = play("graded-look", "moving.scene.json");
        let blur = game(&run).draw_frame().post_process().unwrap().motion_blur;
        assert_eq!(blur.strength, 1.0);
        let mut cameras = Vec::new();
        let mut xs = Vec::new();
        for _ in 0..ticks(4.0) {
            run.step().unwrap();
            let camera = game(&run).draw_frame().transform_camera().unwrap();
            cameras.push((camera.eye, camera.forward));
            xs.push(at(&run, "block")[0]);
        }
        (cameras, xs)
    };
    let (cameras, xs) = slide();
    // The camera holds still, so only the block's own motion blurs.
    assert!(cameras.iter().all(|camera| *camera == cameras[0]));
    // It slides 1.8 m each way, 5.4 m a second through the middle: 0.09 m
    // a tick, a blur of about 23 pixels at 1080 lines 5 m away.
    let widest = xs.iter().fold(0_f32, |most, x| most.max(x.abs()));
    assert!((widest - 1.8).abs() < 0.01, "{widest}");
    let fastest = xs
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0_f32, f32::max);
    assert!((fastest - 0.09).abs() < 0.001, "{fastest}");
    assert_eq!(slide(), (cameras, xs), "a second run is identical");
}

#[test]
fn navigation_slow_ground_sample_walks_to_the_nearer_goal_round_the_mud() {
    let walk = || {
        let mut run = play("navigation", "slow-ground.scene.json");
        let mut path = vec![at(&run, "walker")];
        let mut said = Vec::new();
        for _ in 0..ticks(10.0) {
            run.step().unwrap();
            said.extend(game(&run).script_logs().iter().map(|e| e.message.clone()));
            path.push(at(&run, "walker"));
        }
        (said, path)
    };
    let (said, path) = walk();
    // East is 12 units away in a straight line and north 13, but the wall
    // makes east about 25 to walk, so the script picks north.
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Walking to north, 1"), "{said:?}");
    let end = *path.last().unwrap();
    assert!(
        (end[0] + 6.0).abs() < 0.2 && (end[2] - 7.0).abs() < 0.2,
        "{end:?}"
    );
    // The mud covers x -7.5 to -4.5 and z -1 to 2, straight across the
    // shortest line. The walker passes beside it, never through it.
    let in_mud = |p: &[f32; 3]| (p[0] + 6.0).abs() < 1.4 && p[2] > -0.9 && p[2] < 1.9;
    assert!(!path.iter().any(in_mud), "through the mud");
    assert!(
        path.iter()
            .any(|p| p[0] > -4.6 && p[2] > -1.0 && p[2] < 2.0),
        "beside the mud"
    );
    assert_eq!(walk(), (said, path), "a second run is identical");
}

#[test]
fn navigation_sliding_gate_sample_goes_round_the_gate_and_arrives() {
    let walk = || {
        let mut run = play("navigation", "sliding-gate.scene.json");
        let mut walker = vec![at(&run, "walker")];
        let mut gate = vec![at(&run, "gate")];
        let mut said = Vec::new();
        for _ in 0..ticks(10.0) {
            run.step().unwrap();
            said.extend(game(&run).script_logs().iter().map(|e| e.message.clone()));
            walker.push(at(&run, "walker"));
            gate.push(at(&run, "gate"));
        }
        (said, walker, gate)
    };
    let (said, walker, gate) = walk();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Arrived at "), "{said:?}");
    let end = *walker.last().unwrap();
    assert!((end[0] - 6.0).abs() < 0.2 && end[2].abs() < 0.2, "{end:?}");
    // The Timeline slides the gate across the way and back.
    assert!(gate.iter().any(|p| p[2].abs() < 0.01), "across");
    assert!((gate.last().unwrap()[2] + 7.0).abs() < 0.01, "back");
    // While the gate is across (x ±0.3, z ±3) the walker never stands
    // within its 0.4 radius of it, and it leaves its straight line to go
    // round.
    for (step, (w, g)) in walker.iter().zip(&gate).enumerate() {
        let (dx, dz) = (
            ((w[0] - g[0]).abs() - 0.3).max(0.0),
            ((w[2] - g[2]).abs() - 3.0).max(0.0),
        );
        assert!(
            dx.hypot(dz) > 0.25,
            "tick {step}: {w:?} by the gate at {g:?}"
        );
    }
    assert!(walker.iter().any(|p| p[2].abs() > 3.0), "went round");
    assert_eq!(walk(), (said, walker, gate), "a second run is identical");
}

/// The Harbor Bell sample's sounds, imported from a scratch copy.
fn harbor_sounds() -> rot_app::audio::Sounds {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/harbor-bell");
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    let temp = tempfile::Builder::new()
        .prefix("harbor-sounds-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assets.sound_snapshots()
}

/// What Harbor Bell plays, rendered offline as the player feeds its output,
/// with the commands each tick sent.
struct HarborRender {
    samples: Vec<f32>,
    commands: Vec<(u64, rot_scene::component_audio::AudioCommand)>,
    /// The Audio Reverb Zone's reverb for SFX at the listener, each tick.
    zone: Vec<Option<f32>>,
    /// A hash of the game's state after each tick: every transform, the
    /// sound commands and cues, and each bus's level, volume and fade.
    states: Vec<u64>,
}

fn render_harbor(seconds: f64) -> HarborRender {
    render_harbor_with(seconds, |_| {}, true)
}

/// The game's state after a tick, hashed: what scripts, saves and other
/// players can see. The mixer's authored effects, Ducks among them, are
/// left out; their levels are not.
fn state_hash(game: &rot_behavior::Runtime) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", game.component_transforms()).hash(&mut hasher);
    if let Some(batch) = game.audio_batch() {
        format!("{:?}{:?}", batch.commands, batch.cues).hash(&mut hasher);
    }
    let mixer = game.audio_mixer();
    for bus in &mixer.settings.buses {
        format!("{} {} {}", bus.id, bus.volume, mixer.level(&bus.id)).hash(&mut hasher);
    }
    format!("{:?} {} {:?}", mixer.fades, mixer.paused, mixer.snapshot).hash(&mut hasher);
    for (id, fade) in &mixer.effect_fades {
        format!("{id} {} {}", fade.elapsed, fade.seconds).hash(&mut hasher);
    }
    hasher.finish()
}

/// Harbor Bell with its mixer changed by `audio`, rendered offline as the
/// player feeds its output, or with no output at all when `sound` is false.
fn render_harbor_with(
    seconds: f64,
    audio: impl FnOnce(&mut rot_scene::audio_mixer::AudioMixerSettings),
    sound: bool,
) -> HarborRender {
    render_harbor_edited(seconds, |_| {}, audio, sound)
}

/// [`render_harbor_with`] on the scene as `edit` leaves it.
fn render_harbor_edited(
    seconds: f64,
    edit: impl FnOnce(&mut ComponentScene),
    audio: impl FnOnce(&mut rot_scene::audio_mixer::AudioMixerSettings),
    sound: bool,
) -> HarborRender {
    use rot_app::audio::{Output, OutputStatus, OFFLINE_SAMPLE_RATE};
    let sounds = harbor_sounds();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/harbor-bell");
    let mut settings = project_audio(&example).unwrap();
    audio(&mut settings);
    settings.validate().unwrap();
    let mut run = play_edited("harbor-bell", "harbor-bell.scene.json", edit, |app| {
        app.set_sounds(sounds.clone());
        app.set_audio_settings(settings);
    });
    let mut output = Output::offline(sounds);
    let per_tick = (f64::from(OFFLINE_SAMPLE_RATE) * DT.as_secs_f64()) as usize;
    let mut rendered = HarborRender {
        samples: Vec::new(),
        commands: Vec::new(),
        zone: Vec::new(),
        states: Vec::new(),
    };
    for tick in 0..=ticks(seconds) {
        if tick > 0 {
            run.step().unwrap();
        }
        let game = game(&run);
        rendered.states.push(state_hash(game));
        // The player's own wiring, as in `live_step_committed`.
        let frame = game.draw_frame();
        if let Some(batch) = game.audio_batch() {
            rendered
                .commands
                .extend(batch.commands.iter().map(|command| (tick, command.clone())));
        }
        let listener = frame.audio_listener(std::time::Instant::now());
        let zones = frame.audio().map_or(&[][..], |audio| &audio.zones);
        rendered.zone.push(
            rot_scene::audio_zone::zone_reverbs(
                game.audio_mixer(),
                zones,
                listener.map(|pose| pose.position),
            )
            .get("sfx")
            .copied(),
        );
        if !sound {
            continue;
        }
        output.frame(frame, std::time::Instant::now());
        output.set_mixer(
            game.audio_mixer(),
            game.ui_session().paused || game.time_scale() == 0.0,
        );
        output.pause(false);
        if let Some(batch) = game.audio_batch() {
            output.consume_frame(
                batch.commit_revision,
                &batch.commands,
                batch
                    .cues
                    .iter()
                    .map(|cue| (cue.asset_id.as_str(), cue.gain, cue.pan, cue.position)),
            );
        }
        rendered.samples.extend(output.render(per_tick));
    }
    if sound {
        assert_ne!(output.status(), OutputStatus::Unavailable);
    }
    // The player's own output stays closed: the host is not running.
    assert_eq!(run.app_mut().audio.status(), OutputStatus::Idle);
    rendered
}

#[test]
fn harbor_bell_plays_the_same_ticks_with_or_without_its_duck_and_with_no_sound() {
    // Music ducks under Voice, where the bell rings at startup.
    let no_duck = |audio: &mut rot_scene::audio_mixer::AudioMixerSettings| {
        let music = audio
            .buses
            .iter_mut()
            .find(|bus| bus.id == "music")
            .unwrap();
        assert!(music.duck.is_some(), "the sample's Duck");
        music.duck = None;
    };
    let ducked = render_harbor_with(4.0, |_| {}, true);
    let plain = render_harbor_with(4.0, no_duck, true);
    let silent = render_harbor_with(4.0, |_| {}, false);
    let differing = ducked
        .samples
        .iter()
        .zip(&plain.samples)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    eprintln!(
        "duck: {} ticks hashed, {differing} of {} samples differ with the Duck",
        ducked.states.len(),
        ducked.samples.len()
    );
    assert!(differing > 0, "the Duck is heard");
    assert_eq!(ducked.states, plain.states, "the Duck changes no state");
    assert_eq!(ducked.states, silent.states, "nor does having no sound");
    assert!(silent.samples.is_empty());
}

#[test]
fn harbor_bell_plays_the_same_ticks_with_doppler_and_occlusion_on_or_off_and_with_no_sound() {
    use rot_scene::component_scene::Component;
    let mut found = (false, false);
    let off = |scene: &mut ComponentScene| {
        for component in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
            if let Component::AudioSource(source) = &mut component.kind {
                source.doppler = 0.0;
                source.occlusion = 0.0;
            }
        }
    };
    let check = |scene: &mut ComponentScene| {
        for component in scene.objects.iter().flat_map(|o| &o.components) {
            if let Component::AudioSource(source) = &component.kind {
                found.0 |= source.doppler > 0.0;
                found.1 |= source.occlusion > 0.0;
            }
        }
    };
    // Four seconds: the Motorboat passes the pier and the Walker rounds
    // the Sea Wall.
    let on = render_harbor_edited(4.0, check, |_| {}, true);
    assert_eq!(found, (true, true), "the sample's Motorboat and Radio");
    let plain = render_harbor_edited(4.0, off, |_| {}, true);
    let silent = render_harbor_edited(4.0, |_| {}, |_| {}, false);
    let differing = on
        .samples
        .iter()
        .zip(&plain.samples)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    eprintln!(
        "doppler and occlusion: {} ticks hashed, {differing} of {} samples differ with them on",
        on.states.len(),
        on.samples.len()
    );
    assert!(differing > 0, "both are heard");
    assert_eq!(on.states, plain.states, "they change no state");
    assert_eq!(on.states, silent.states, "nor does having no sound");
    assert_eq!(on.commands, plain.commands, "nor any sound command");
    assert!(silent.samples.is_empty());
}

#[test]
fn harbor_bell_sample_switches_its_mix_between_two_snapshots_on_a_key() {
    let mut run = play("harbor-bell", "harbor-bell.scene.json");
    let levels = |run: &Run| {
        let mixer = game(run).audio_mixer();
        ["music", "sfx", "voice"].map(|id| mixer.level(id))
    };
    assert_eq!(levels(&run), [1.0, 1.0, 1.0]);
    // M: Calm, over a second and a half.
    step_input(&mut run, press("switch_mix"));
    step(&mut run, ticks(0.75));
    let half = levels(&run);
    eprintln!("switch to Calm: half way {half:?}");
    assert!(half[0] < 0.95 && half[0] > 0.65, "{half:?}");
    step(&mut run, ticks(1.0));
    assert_eq!(levels(&run), [0.6, 0.5, 1.0]);
    // M again: Lively.
    step_input(&mut run, press("switch_mix"));
    step(&mut run, ticks(2.0));
    assert_eq!(levels(&run), [1.0, 1.0, 1.0]);
    // B rings the bell again, on the Voice bus.
    use rot_scene::component_audio::SourceAction;
    step_input(&mut run, press("ring_bell"));
    let batch = game(&run).audio_batch().unwrap();
    assert!(batch
        .commands
        .iter()
        .any(|c| c.source_id == "cue-component" && c.action == SourceAction::Play));
}

#[test]
fn harbor_bell_sample_muffles_its_mix_on_a_key_and_goes_back_to_the_mix_before() {
    let mut run = play("harbor-bell", "harbor-bell.scene.json");
    let ids = ["master", "music", "sfx", "ui", "voice"];
    let effects = |run: &Run| ids.map(|id| game(run).audio_mixer().effects(id));
    let last = |run: &Run| game(run).audio_mixer().snapshot.clone();
    let project = effects(&run);
    // M: Calm. It holds the project's effects, so nothing but volumes moves.
    step_input(&mut run, press("switch_mix"));
    step(&mut run, ticks(2.0));
    assert_eq!(effects(&run), project);
    // N: Muffled, over a second.
    step_input(&mut run, press("muffle_mix"));
    step(&mut run, ticks(0.5));
    let music = effects(&run)[1].low_pass_hz.unwrap();
    eprintln!("muffling: Music low-pass at {music:.0} Hz half way");
    assert!(music > 2_000.0 && music < 4_500.0, "{music}");
    step(&mut run, ticks(1.0));
    let muffled = effects(&run);
    let low_pass = muffled.map(|effects| effects.low_pass_hz);
    assert_eq!(
        low_pass,
        [None, Some(450.0), Some(600.0), None, Some(800.0)]
    );
    // The rest of the project's mix stays under it.
    assert_eq!(muffled[0], project[0]);
    assert_eq!(muffled[1].eq, project[1].eq);
    assert_eq!(last(&run).as_deref(), Some("Muffled"));
    // N again: back to Calm, with no filter left on.
    step_input(&mut run, press("muffle_mix"));
    step(&mut run, ticks(1.5));
    assert_eq!(effects(&run), project);
    assert_eq!(game(&run).audio_mixer().level("music"), 0.6);
    assert_eq!(last(&run).as_deref(), Some("Calm"));
    // M goes back from Muffled as well.
    step_input(&mut run, press("muffle_mix"));
    step(&mut run, ticks(1.5));
    step_input(&mut run, press("switch_mix"));
    step(&mut run, ticks(2.0));
    assert_eq!(effects(&run), project);
    assert_eq!(last(&run).as_deref(), Some("Lively"));
}

#[test]
fn harbor_bell_sample_goes_back_to_the_mix_a_restart_brought_back() {
    let saves = tempfile::tempdir().unwrap();
    let store = rot_support::save_data::SaveStore::for_game(
        &saves.path().canonicalize().unwrap(),
        "Harbor",
    )
    .unwrap();
    let start = || {
        play_with("harbor-bell", "harbor-bell.scene.json", |app| {
            app.set_save_store(store.clone());
        })
    };
    let press_and_wait = |run: &mut Run, action: &str| {
        step_input(run, press(action));
        step(run, ticks(2.0));
    };
    let mix = |run: &Run| {
        let mixer = game(run).audio_mixer();
        (
            ["music", "sfx", "voice"].map(|id| mixer.level(id)),
            mixer.effects("music").low_pass_hz,
        )
    };
    let (calm, lively) = (([0.6, 0.5, 1.0], None), ([1.0, 1.0, 1.0], None));
    let mut run = start();
    press_and_wait(&mut run, "switch_mix");
    assert_eq!(mix(&run), calm);
    assert!(game(&run).flush_saves().is_empty());
    drop(run);
    // The volumes are Calm's again: N muffles that mix and brings it back.
    let mut run = start();
    step(&mut run, 1);
    assert_eq!(mix(&run), calm);
    assert_eq!(game(&run).audio_mixer().snapshot, None);
    press_and_wait(&mut run, "muffle_mix");
    assert_eq!(mix(&run).1, Some(450.0));
    press_and_wait(&mut run, "muffle_mix");
    assert_eq!(mix(&run), calm);
    drop(run);
    // And M goes from Calm to Lively at the first press.
    let mut run = start();
    step(&mut run, 1);
    press_and_wait(&mut run, "switch_mix");
    assert_eq!(mix(&run), lively);
}

#[test]
fn harbor_bell_sample_steps_crossfades_at_the_boathouse_and_renders_the_same_twice() {
    use rot_scene::component_audio::SourceAction;
    let first = render_harbor(9.0);
    let second = render_harbor(9.0);
    assert_eq!(first.samples.len(), second.samples.len());
    let differing = first
        .samples
        .iter()
        .zip(&second.samples)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    let energy: f64 = first.samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    eprintln!(
        "harbor render: {} frames, energy {energy:.3}, samples differing between runs {differing}",
        first.samples.len() / 2
    );
    assert!(energy > 1.0, "the sample is heard: {energy}");
    assert_eq!(differing, 0, "two runs render the same output");
    // The project's EQ on Music and compressor on Master reach the game.
    let run = play("harbor-bell", "harbor-bell.scene.json");
    let mixer = &game(&run).audio_mixer().settings;
    let bus = |id: &str| mixer.buses.iter().find(|bus| bus.id == id).unwrap();
    assert!(bus("music").eq.is_some_and(|eq| eq.low_db < 0.0));
    assert!(bus("master").compressor.is_some());

    // Footsteps: every half second, never the same clip twice in a row.
    let steps: Vec<_> = first
        .commands
        .iter()
        .filter_map(|(tick, command)| match command.action {
            SourceAction::PlayVariation(variation) if command.source_id == "walker-steps" => {
                Some((*tick, variation))
            }
            _ => None,
        })
        .collect();
    eprintln!(
        "steps: {} plays, clips {:?}",
        steps.len(),
        steps.iter().map(|(_, v)| v.clip).collect::<Vec<_>>()
    );
    assert!(steps.len() >= 16, "{}", steps.len());
    assert!(steps
        .windows(2)
        .all(|pair| pair[0].1.clip != pair[1].1.clip));
    assert!((0..3).all(|clip| steps.iter().any(|(_, v)| v.clip == clip)));
    assert!(steps
        .iter()
        .all(|(_, v)| (0.92..=1.08).contains(&v.pitch) && (0.75..=1.0).contains(&v.volume)));

    // Music crossfades when the Walker enters the boathouse.
    let fades = |source: &str| -> Vec<u64> {
        first
            .commands
            .iter()
            .filter(|(_, c)| c.source_id == source && matches!(c.action, SourceAction::Fade(_)))
            .map(|(tick, _)| *tick)
            .collect()
    };
    let (pier, boathouse) = (fades("pier-music-source"), fades("boathouse-music-source"));
    eprintln!("crossfade ticks: pier {pier:?}, boathouse {boathouse:?}");
    assert!(
        !boathouse.is_empty() && boathouse[0] == pier[0],
        "{pier:?} {boathouse:?}"
    );
    assert!(
        (ticks(2.5)..ticks(3.5)).contains(&boathouse[0]),
        "{}",
        boathouse[0]
    );

    // The zone gives SFX its reverb inside the boathouse, and does not reach
    // the far end of the pier.
    let inside = first.zone[ticks(4.5) as usize];
    let start = first.zone[0];
    eprintln!("sfx zone reverb: start {start:?}, inside {inside:?}");
    assert_eq!(start, None);
    assert_eq!(inside, Some(0.7));
}

#[test]
fn waypoints_sample_visits_its_listed_stops_in_order_and_replays_the_same() {
    // README: the walker goes to the North, East, South and West posts in
    // the order of its `stops` list, two metres a second, then North again.
    let walk = || {
        let mut run = play("waypoints", "patrol.scene.json");
        let posts: Vec<(&str, [f32; 3])> = ["post-north", "post-east", "post-south", "post-west"]
            .into_iter()
            .map(|id| (id, at(&run, id)))
            .collect();
        let mut visited: Vec<(&str, u64)> = Vec::new();
        let mut path = Vec::new();
        for _ in 0..ticks(11.0) {
            run.step().unwrap();
            let translation = at(&run, "walker");
            // The walker's world matrix: its -Z axis is where it faces.
            let index = game(&run)
                .component_scene()
                .unwrap()
                .objects
                .iter()
                .position(|o| o.id == "walker")
                .unwrap();
            let matrix = game(&run).world_matrices().unwrap()[index];
            assert_eq!(
                Some(matrix.w_axis.truncate().to_array()),
                game(&run).object_world_position("walker"),
                "the matrix is the walker's"
            );
            let facing = (-matrix.z_axis.truncate()).normalize().to_array();
            path.push((translation, facing));
            if let Some((id, _)) = posts.iter().find(|(_, at)| *at == translation) {
                if visited.last().is_none_or(|(last, _)| last != id) {
                    visited.push((*id, run.tick()));
                }
            }
        }
        (visited, path)
    };
    let (visited, path) = walk();
    let order: Vec<_> = visited.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        order,
        [
            "post-north",
            "post-east",
            "post-south",
            "post-west",
            "post-north"
        ]
    );
    // The first leg is 3 m; the others are the 4.24 m diagonals.
    let seconds = |index: usize| visited[index].1 as f64 * DT.as_secs_f64();
    assert!((seconds(0) - 1.5).abs() < 0.05, "North at {}", seconds(0));
    let leg = 18.0_f64.sqrt() / 2.0;
    for index in 1..visited.len() {
        let took = seconds(index) - seconds(index - 1);
        assert!((took - leg).abs() < 0.05, "leg {index} took {took}");
    }
    // Halfway from North to East it faces East's way, +X and +Z.
    let (_, facing) = path[(visited[0].1 + ticks(leg / 2.0)) as usize];
    let expected = [0.5_f64.sqrt(), 0.0, 0.5_f64.sqrt()];
    assert!(
        (0..3).all(|axis| (facing[axis] - expected[axis]).abs() < 1e-4),
        "facing {facing:?}"
    );
    assert_eq!(walk(), (visited, path), "a second run is identical");
}

#[test]
fn curves_sample_platform_follows_its_lift_curve_and_replays_the_same() {
    // README: the platform's height over its start follows `lift`, looping
    // every four seconds: up two metres by 1.5 s, held to 2.5 s, down by 4 s.
    let lift = rot_scene::Curve {
        keys: vec![
            rot_scene::CurveKey::new(0.0, 0.0, rot_scene::CurveEase::Smooth),
            rot_scene::CurveKey::new(1.5, 2.0, rot_scene::CurveEase::Linear),
            rot_scene::CurveKey::new(2.5, 2.0, rot_scene::CurveEase::EaseIn),
            rot_scene::CurveKey::new(4.0, 0.0, rot_scene::CurveEase::Linear),
        ],
    };
    let ride = || {
        let mut run = play("curves", "lift.scene.json");
        let base = at(&run, "platform")[1];
        let mut heights = Vec::new();
        let mut time = 0.0_f64;
        for _ in 0..ticks(9.0) {
            run.step().unwrap();
            time = (time + DT.as_secs_f64()) % lift.duration();
            let height = at(&run, "platform")[1] - base;
            assert!(
                (f64::from(height) - lift.evaluate(time)).abs() < 1e-3,
                "at {time:.3} s: {height} against {}",
                lift.evaluate(time)
            );
            heights.push(height);
        }
        heights
    };
    let heights = ride();
    let at_seconds = |seconds: f64| heights[ticks(seconds) as usize - 1];
    // Halfway up the smooth rise is halfway; the top holds; a quarter of the
    // way down the ease-in fall has dropped only a sixteenth.
    assert!(
        (at_seconds(0.75) - 1.0).abs() < 0.01,
        "{}",
        at_seconds(0.75)
    );
    assert!((at_seconds(2.0) - 2.0).abs() < 1e-4, "{}", at_seconds(2.0));
    assert!(
        (at_seconds(2.875) - 1.875).abs() < 0.01,
        "{}",
        at_seconds(2.875)
    );
    // The next cycle starts again from the bottom.
    assert!(at_seconds(4.1) < 0.05, "{}", at_seconds(4.1));
    assert!((at_seconds(6.0) - 2.0).abs() < 1e-4);
    assert_eq!(ride(), heights, "a second run is identical");
}

#[test]
fn script_layout_sample_drones_walk_and_fly_and_replay_the_same() {
    // README: both drones go four metres right at two metres a second, wait
    // half a second and come back; the Flyer does it a metre and a half up,
    // bobbing, and logs "Flyer turned" at each end. The layout changes only
    // the Inspector.
    let fly = || {
        let mut run = play("script-layout", "drones.scene.json");
        let (walker, flyer) = (at(&run, "walker"), at(&run, "flyer"));
        let mut path = Vec::new();
        let mut said = Vec::new();
        for _ in 0..ticks(6.0) {
            run.step().unwrap();
            said.extend(game(&run).script_logs().iter().map(|e| e.message.clone()));
            let (w, f) = (at(&run, "walker"), at(&run, "flyer"));
            path.push((
                [w[0] - walker[0], w[1] - walker[1]],
                [f[0] - flyer[0], f[1] - flyer[1]],
            ));
        }
        (path, said)
    };
    let (path, said) = fly();
    let at_seconds = |seconds: f64| path[ticks(seconds) as usize - 1];
    for (seconds, x) in [(1.0, 2.0), (2.25, 4.0), (3.5, 2.0), (4.75, 0.0)] {
        let (walker, flyer) = at_seconds(seconds);
        assert!(
            (walker[0] - x).abs() < 0.05,
            "walker at {seconds} s: {walker:?}"
        );
        assert!(
            (flyer[0] - x).abs() < 0.05,
            "flyer at {seconds} s: {flyer:?}"
        );
    }
    for (walker, flyer) in &path {
        assert_eq!(walker[1], 0.0, "the walker stays on the ground");
        assert!(
            (1.29..=1.71).contains(&flyer[1]),
            "flyer height {}",
            flyer[1]
        );
    }
    assert_eq!(said, ["Flyer turned", "Flyer turned"]);
    assert_eq!(fly(), (path, said), "a second run is identical");
}

#[test]
fn script_calls_sample_lever_opens_the_door_and_the_camera_keeps_up() {
    // README: when the runner passes the lever at x -2, the lever calls the
    // door's `open` and logs what `is_open` and the door's properties say.
    // The door rises three metres in two seconds; the runner waits at x 1
    // until it is up, then walks to x 6. The camera follows in
    // `on_late_update` at {0, 3, 9} from the runner's pose of the same tick.
    let walk = || {
        let mut run = play("script-calls", "lever-door.scene.json");
        let (mut path, mut said) = (Vec::new(), Vec::new());
        for tick in 0..ticks(8.0) as usize {
            run.step().unwrap();
            let logs = game(&run).script_logs();
            said.extend(logs.iter().map(|e| (tick, e.message.clone())));
            let (runner, camera) = (at(&run, "runner"), at(&run, "camera"));
            let expected = [runner[0], runner[1] + 3.0, runner[2] + 9.0];
            assert!(
                (0..3).all(|axis| (camera[axis] - expected[axis]).abs() < 1e-5),
                "tick {tick}: camera {camera:?} for runner {runner:?}"
            );
            path.push((runner, at(&run, "door")));
        }
        (path, said)
    };
    let (path, said) = walk();
    let pulled = said[0].0;
    assert_eq!(
        said,
        [
            (pulled, "Door opened by Lever".to_owned()),
            (pulled, "Door open: true, rising 3 m".to_owned()),
        ]
    );
    let two_seconds = ticks(2.0) as usize;
    assert!(
        (two_seconds - 1..=two_seconds + 1).contains(&pulled),
        "pulled at tick {pulled}"
    );
    assert!(path[..=pulled].iter().all(|(_, door)| door[1] == 1.5));
    let door_at = |tick: usize| path[tick].1[1];
    let halfway = door_at(pulled + ticks(1.0) as usize);
    assert!((halfway - 3.0).abs() < 0.03, "{halfway}");
    // The runner never passes x 1 before the door is all the way up, and it
    // does wait there.
    for (runner, door) in &path {
        assert!(
            door[1] > 4.4999 || runner[0] <= 1.0 + 1e-5,
            "{runner:?} {door:?}"
        );
    }
    let waited = path.iter().filter(|(runner, _)| runner[0] == 1.0).count();
    assert!(waited > ticks(0.4) as usize, "waited {waited} ticks");
    let (runner, door) = *path.last().unwrap();
    assert_eq!(runner, [6.0, 0.5, 0.0]);
    assert!((door[1] - 4.5).abs() < 1e-4, "{door:?}");
    assert_eq!(walk(), (path, said), "a second run is identical");

    // A Play Check of the same eight seconds ends in the same place.
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/script-calls")
        .canonicalize()
        .unwrap();
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    let project = tempfile::Builder::new()
        .prefix("script-calls-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &project.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("lever-door.scene.json")).unwrap();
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
    use rot_behavior::play_check::{self, CheckIdentity, Comparison, Expectation, Selection};
    let identity = CheckIdentity::for_saved_scene(
        "a".repeat(64),
        &scene.actions,
        "b".repeat(64),
        DT.as_nanos() as u64,
    )
    .unwrap();
    let ends = [
        ("door", [2.0, 4.5, 0.0]),
        ("runner", [6.0, 0.5, 0.0]),
        ("camera", [6.0, 3.5, 9.0]),
    ];
    let case = play_check::PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "Script calls".into(),
        identity: identity.clone(),
        frames: vec![Default::default(); ticks(8.0) as usize],
        expectations: ends
            .iter()
            .map(|(object, expected)| Expectation {
                select: Selection::Translation {
                    object_id: (*object).into(),
                },
                comparison: Comparison::Equals {
                    expected: rot_scene::StateValue::Vec3(*expected),
                    tolerance: Some(1e-4),
                },
            })
            .collect(),
        scene_load: None,
    };
    let report = play_check::run_component(
        &scene,
        &case,
        identity,
        &Default::default(),
        Default::default(),
    );
    assert_eq!(report.status, play_check::Status::Passed, "{report:?}");
}

#[test]
fn stacked_floors_sample_walks_under_the_bridge_crosses_it_and_climbs_to_the_upper_floor() {
    let walk = || {
        let mut run = play("stacked-floors", "stacked-floors.scene.json");
        let (mut walker, mut climber) = (Vec::new(), Vec::new());
        for _ in 0..ticks(20.0) {
            run.step().unwrap();
            walker.push(at(&run, "walker"));
            climber.push(at(&run, "climber"));
        }
        (run, walker, climber)
    };
    let (run, walker, climber) = walk();
    // README: the walker stays on the path under the bridge, at floor
    // height, and goes back and forth.
    assert!(
        walker.iter().all(|p| p[1] == 0.6 && p[2] == 0.0),
        "{walker:?}"
    );
    assert!(walker.iter().any(|p| p[0] > 4.5) && walker.iter().any(|p| p[0] < -7.0));
    // The climber is on the deck in the middle of the bridge.
    assert!(
        climber
            .iter()
            .any(|p| p[0].abs() < 0.1 && p[2].abs() < 0.2 && (p[1] - 3.6).abs() < 1e-4),
        "never on the deck"
    );
    // The two pass each other at the bridge, one above the other, and
    // neither steps aside.
    let passing = walker
        .iter()
        .zip(&climber)
        .filter(|(w, c)| (w[0] - c[0]).hypot(w[2] - c[2]) < 0.8)
        .count();
    assert!(passing > 0, "they did not pass at the bridge");
    assert!(climber[..ticks(6.0) as usize].iter().all(|p| p[0] == 0.0));
    // It ends on the upper floor's marker.
    let end = *climber.last().unwrap();
    assert!(
        (end[0] - 10.0).abs() < 0.15 && (end[1] - 3.6).abs() < 1e-4 && (end[2] - 8.0).abs() < 0.15,
        "{end:?}"
    );
    let (_, again_walker, again_climber) = walk();
    assert_eq!(
        (again_walker, again_climber),
        (walker, climber),
        "a second run is identical"
    );

    // The saved Play Check passes on this scene.
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/stacked-floors");
    let case = rot_behavior::play_check::PlayCheck::decode(
        &fs::read(example.join("stacked-floors.scene.play-check.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(case.frames.len() as u64, ticks(20.0));
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    let project = tempfile::Builder::new()
        .prefix("stacked-floors-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(&example.join("Assets"), &project.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_json(
        fs::File::open(example.join("stacked-floors.scene.json")).unwrap(),
    )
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
    drop(run);
    let report = rot_behavior::play_check::run_component(
        &scene,
        &case,
        case.identity.clone(),
        &Default::default(),
        Default::default(),
    );
    assert_eq!(
        report.status,
        rot_behavior::play_check::Status::Passed,
        "{report:?}"
    );
}

/// The prefabs of a project and the Lua modules its scripts require.
fn add_project_files(project: &Path, scene: &mut ComponentScene) {
    use rot_scene::component_scene::{PrefabSource, RuntimePrefab};
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&project.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let (prefabs, issues) = assets.read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in prefabs {
        let source = PrefabSource::read_json(&file.bytes).unwrap();
        let prefab = RuntimePrefab::new(&file.id, source.scene().clone()).unwrap();
        scene.runtime_prefabs.insert(file.id, prefab);
    }
    let scripts = assets
        .infos()
        .filter(|info| info.kind == rot_assets::AssetKind::Script && info.source.ends_with(".lua"));
    for info in scripts {
        let (_, text) = assets.verify_script(&info.id).unwrap();
        let file = ScriptFile {
            asset_id: info.id.clone(),
            path: info.source.clone(),
            text: text.to_string(),
        };
        scene.script_modules.insert(info.source.clone(), file);
    }
}

/// Collecting a coin spawns a burst and destroys the coin. A trigger round
/// the player and the coins hears the player come in once all the same.
#[test]
fn platformer_trigger_hears_the_player_once_while_coins_are_collected() {
    let folder = "../rot-platformer";
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content")
        .join(folder);
    let edit = |scene: &mut ComponentScene| {
        add_project_files(&project, scene);
        let zone = serde_json::json!({
            "id": "zone", "name": "zone", "enabled": true, "parent": null,
            "transform": {"translation": [0.0, 1.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                "scale": [1.0, 1.0, 1.0]},
            "components": [
                {"id": "zone-collider", "enabled": true, "type": "collider", "role": "sensor",
                    "offset": [0.0, 0.0, 0.0],
                    "shape": {"type": "box", "half_extents": [2.0, 2.0, 3.0]}},
                {"id": "zone-script", "enabled": true, "type": "script",
                    "binding": {"object_id": "zone", "source_id": "zone-lua", "enabled": true,
                        "properties": {}}}
            ]
        });
        scene.objects.push(serde_json::from_value(zone).unwrap());
        let listener = ScriptFile {
            asset_id: "zone-lua".into(),
            path: "Assets/zone.lua".into(),
            text: r#"return {
  on_trigger_enter = function(_, _, other, h) h.log("zone in " .. other.id) end,
  on_trigger_exit = function(_, _, other, h) h.log("zone out " .. other.id) end,
}"#
            .into(),
        };
        scene.script_files.insert("zone-lua".into(), listener);
    };
    let mut run = play_edited(folder, "level-1.scene.json", edit, |_| {});
    let coins = |run: &Run| {
        let scene = game(run).component_scene().unwrap();
        let ids = scene.objects.iter().map(|object| object.id.as_str());
        ids.filter(|id| ["coin-01", "coin-02"].contains(id)).count()
    };
    let mut heard = Vec::new();
    let mut entered_with = None;
    let mut hear = |run: &Run| {
        let logs = game(run).script_logs().iter();
        heard.extend(
            logs.map(|log| log.message.clone())
                .filter(|line| line.starts_with("zone ")),
        );
        if heard.len() == 1 && entered_with.is_none() {
            entered_with = Some(coins(run));
        }
    };
    while coins(&run) > 0 {
        assert!(run.tick() < ticks(3.0), "two coins are on the way");
        step_input(&mut run, axes(&[("move_z", -1.0)]));
        hear(&run);
    }
    for _ in 0..5 {
        step_input(&mut run, ActionFrame::default());
        hear(&run);
    }
    assert!(at(&run, "player")[2] > -2.5, "still in the zone");
    assert_eq!(entered_with, Some(2), "the player came in before any coin");
    assert_eq!(heard, ["zone in player"]);
}
