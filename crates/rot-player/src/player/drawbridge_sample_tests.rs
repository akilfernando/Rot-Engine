//! The drawbridge sample in the player and in editor Play: a walker waits
//! for a bridge that comes down and for a wall that falls, and nothing tells
//! it that they did.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::path::Path;

/// The scene with its scripts baked in, as a build holds it.
fn sample() -> ComponentScene {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/drawbridge");
    let folder = folder.canonicalize().unwrap();
    let mut scene =
        ComponentScene::read_project_scene(&folder.join("drawbridge.scene.json")).unwrap();
    let files = ["castle", "walker"].map(|name| {
        let path = format!("Assets/{name}.lua");
        let file = ScriptFile {
            asset_id: format!("drawbridge-{name}-lua"),
            text: std::fs::read_to_string(folder.join(&path)).unwrap(),
            path,
        };
        (file.asset_id.clone(), file)
    });
    scene.bake_script_assets(files.into()).unwrap();
    scene
}

/// Where the walker is and what the line at the top says.
fn shown(game: &rot_behavior::Runtime) -> ([f32; 3], String) {
    let frame = game.draw_frame();
    let line = (frame.ui())
        .and_then(|ui| ui.overrides.get("line-text"))
        .and_then(|text| text.text.clone())
        .unwrap_or_default();
    (game.object_translation("walker").unwrap(), line.to_string())
}

#[test]
fn drawbridge_sample_walker_crosses_once_the_bridge_is_down_and_the_wall_has_fallen() {
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let (none, no_textures) = (Default::default(), Default::default());
    let scene = Box::new(sample());
    let app =
        PlayerApp::from_component_scene("Drawbridge".into(), scene, none, no_textures, dt).unwrap();
    let mut player = rot_app::Runtime::new(app, dt).unwrap();
    player.reset().unwrap();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: dt.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&sample(), 0).unwrap();
    let mut seen = Vec::new();
    for tick in 0..30 * 60 {
        player.step().unwrap();
        engine.step(&mut editor).unwrap();
        let now = shown(player.app().runtime.as_ref().unwrap());
        assert_eq!(now, shown(&editor), "editor Play tick {tick}");
        seen.push(now);
    }
    let at = |seconds: f64| &seen[(seconds * 60.0) as usize];
    let near = |seconds: f64, x: f32| {
        let (place, line) = at(seconds);
        assert!(
            (place[0] - x).abs() < 0.15 && (place[1] - 0.6).abs() < 0.01,
            "{seconds} s: {place:?} {line}"
        );
    };
    // README: it waits for the bridge, then for the wall, then walks home.
    near(4.0, -10.0);
    assert!(at(4.0)
        .1
        .starts_with("Walker: unreachable. Ground: updating"));
    near(10.9, 5.5);
    near(12.9, 5.5);
    assert!(at(12.9)
        .1
        .starts_with("Walker: unreachable. Ground: up to date"));
    near(17.9, 13.5);
    near(27.9, -10.0);
    // It walks over the bridge and over the wall that lies there.
    assert!(seen.iter().all(|(place, _)| (0.4..1.0).contains(&place[1])));
    let on_the_wall = |(place, _): &&([f32; 3], String)| place[0] > 9.0 && place[0] < 10.0;
    let mut across = seen.iter().filter(on_the_wall).peekable();
    assert!(across.peek().is_some());
    assert!(across.all(|(place, _)| (place[1] - 0.85).abs() < 0.02));
}
