//! The dive sample in the player and in editor Play: the camera goes under
//! the lagoon and comes back, and its script says so with `Water:contains`.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::path::Path;

/// The scene with its script baked in, as a build holds it.
fn sample() -> ComponentScene {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/dive");
    let folder = folder.canonicalize().unwrap();
    let mut scene = ComponentScene::read_project_scene(&folder.join("dive.scene.json")).unwrap();
    let path = "Assets/dive.lua";
    let file = ScriptFile {
        asset_id: "dive-camera-lua".into(),
        path: path.into(),
        text: std::fs::read_to_string(folder.join(path)).unwrap(),
    };
    scene
        .bake_script_assets([(file.asset_id.clone(), file)].into())
        .unwrap();
    scene
}

/// The height of the camera, whether the lagoon holds it at the time the
/// frame draws, and what the script says.
fn shown(game: &rot_behavior::Runtime) -> (f32, bool, String) {
    let frame = game.draw_frame();
    let eye = frame.transform_camera().unwrap().eye;
    let [lagoon] = frame.hierarchy().unwrap().waters() else {
        panic!("one Water with Underwater on")
    };
    let at = eye.map(f64::from).into();
    let under = lagoon.volume.contains(at, frame.shader_time());
    let text = (frame.ui())
        .and_then(|ui| ui.overrides.get("place-text"))
        .and_then(|text| text.text.clone())
        .unwrap_or_default();
    (eye[1], under, text.to_string())
}

#[test]
fn dive_sample_goes_under_and_comes_up_the_same_in_editor_play() {
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let (none, no_textures) = (Default::default(), Default::default());
    let app =
        PlayerApp::from_component_scene("Dive".into(), Box::new(sample()), none, no_textures, dt)
            .unwrap();
    let mut player = rot_app::Runtime::new(app, dt).unwrap();
    player.reset().unwrap();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: dt.as_secs_f64(),
        ..Default::default()
    })
    .unwrap();
    let mut editor = engine.reset_component(&sample(), 0).unwrap();
    let mut seen = Vec::new();
    for tick in 0..960 {
        player.step().unwrap();
        engine.step(&mut editor).unwrap();
        let now = shown(player.app().runtime.as_ref().unwrap());
        assert_eq!(now, shown(&editor), "editor Play tick {tick}");
        seen.push(now);
    }
    // One turn: down through the surface, then up to rest in the waves, which
    // go over the camera a few times.
    let crossings = seen.windows(2).filter(|pair| pair[0].1 != pair[1].1);
    let crossings = crossings.count();
    assert!((2..20).contains(&crossings), "{crossings}");
    assert!((240..420).all(|tick| seen[tick].1), "under at the bottom");
    let deepest = seen.iter().map(|at| at.0).fold(f32::MAX, f32::min);
    assert!(!seen[0].1 && !seen[959].1 && deepest < -2.4, "{deepest}");
    // The script asks a tick ahead of the frame's clock, so only a tick
    // beside a crossing may differ.
    let differ = seen
        .iter()
        .filter(|(_, under, text)| *text != if *under { "Under water" } else { "Above water" });
    assert!(differ.count() <= crossings);
}
