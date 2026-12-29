//! The material shader sample in the player: the flag's material moves its
//! vertices by `vertex_offset`, and two frames of Play hand the renderer
//! different clocks, so the flag is drawn in a different place in each.
use super::PlayerApp;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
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

/// `sway.wgsl` at the vertex `x` in the mesh's own space: how far it moves
/// along Z at `time` (Y moves by 0.4 of that). Mirrors the sample's WGSL,
/// which the renderer runs.
fn sway(x: f32, time: f32, amount: f32) -> f32 {
    let along = x + 0.5;
    (time * 4.0 - along * 5.0).sin() * along * amount
}

/// The sample in a player, with its script and its project's Shader Values.
fn start() -> (rot_app::Runtime<PlayerApp>, tempfile::TempDir) {
    let example =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/material-shader");
    let temp = tempfile::tempdir().unwrap();
    copy_dir(&example.join("Assets"), &temp.path().join("Assets"));
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example.join("crates.scene.json")).unwrap();
    let scripts = scene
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
    scene.bake_script_assets(scripts).unwrap();
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(example.join(".rot-project.json")).unwrap()).unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let mut app = PlayerApp::from_component_scene(
        "Material Shader".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    app.set_shader_values(serde_json::from_value(project["shader_values"].clone()).unwrap());
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    (runtime, temp)
}

/// One `host.shader.set` in the Rain script moves the one value both rocks
/// read; they share one shader and differ by its switch.
#[test]
fn material_shader_sample_rain_wets_both_rocks() {
    let (mut runtime, _temp) = start();
    let read = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let frame = game.draw_frame();
        let shared = frame.shader_values().unwrap();
        let rocks = ["mossy-rock-paint", "clean-rock-paint"].map(|id| {
            let material = &frame.scene().materials[id];
            (
                material.surface_shader.clone().unwrap(),
                material.shader_switches.get("moss").copied(),
            )
        });
        (shared.rows()[0][0], rocks)
    };
    let (dry, rocks) = read(&runtime);
    assert_eq!(dry, 0.0, "the project's default before the first tick");
    let [(mossy, on), (clean, off)] = &rocks;
    assert_eq!(mossy, clean, "one shader");
    assert_eq!((*on, *off), (None, Some(false)));
    assert!(mossy.contains("shared.wetness"));
    for _ in 0..60 {
        runtime.step().unwrap();
    }
    let (wet, still) = read(&runtime);
    assert!(wet > 0.05, "{wet}");
    assert_eq!(still, rocks, "the materials themselves do not change");
}

#[test]
fn material_shader_sample_flag_sways_between_two_frames_of_play() {
    let source = include_str!("../../../../examples/content/material-shader/sway.wgsl");
    assert!(source.contains("fn vertex_offset("));
    let (mut runtime, _temp) = start();
    // What the renderer reads for the flag in the current frame: its
    // material's source and sway amount, and the clock its shader sees.
    let read = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let frame = game.draw_frame();
        let flag = frame
            .scene()
            .objects
            .iter()
            .find(|drawn| drawn.id.starts_with("flag") && !drawn.id.starts_with("flag-pole"))
            .expect("the flag is drawn");
        let material = &frame.scene().materials[flag.material.as_deref().unwrap()];
        (
            material.surface_shader.as_deref().map(str::to_owned),
            material.shader_parameters["amount"][0],
            frame.shader_time(),
        )
    };
    for _ in 0..10 {
        runtime.step().unwrap();
    }
    let (first_source, amount, first) = read(&runtime);
    for _ in 0..20 {
        runtime.step().unwrap();
    }
    let (second_source, _, second) = read(&runtime);
    assert_eq!(first_source.as_deref(), Some(source));
    assert_eq!(second_source.as_deref(), Some(source));
    assert_eq!(amount, 0.25);
    assert!(second > first, "Play's clock advances: {first} -> {second}");
    // The flag's free edge sits at a different depth in the two frames.
    let (at_first, at_second) = (sway(0.5, first, amount), sway(0.5, second, amount));
    println!("free edge: {at_first} m at {first} s, {at_second} m at {second} s");
    assert!(
        (at_first - at_second).abs() > 0.05,
        "{at_first} -> {at_second}"
    );
}
