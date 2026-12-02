//! The sprites sample in the player: an animated sheet and two ordered sprites.
use super::PlayerApp;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::sprite::SpriteRenderer;
use std::{fs, path::Path};

#[test]
fn sheet_sample_plays_its_runner_and_keeps_the_frame_over_the_disc() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/sprites");
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let scene =
        ComponentScene::read_json(fs::File::open(example.join("sheet.scene.json")).unwrap())
            .unwrap();
    let runner = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::SpriteRenderer(sprite) if component.id == "runner-sprite" => {
                Some(sprite.clone())
            }
            _ => None,
        })
        .unwrap();
    let textures = assets.texture_snapshots();
    assert!(textures.contains_key(runner.texture.as_deref().unwrap()));
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Sprites".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        textures,
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();

    // The cell the runner shows, by matching its texture transform.
    let shown = |runtime: &rot_app::Runtime<PlayerApp>| {
        let game = runtime.app().runtime.as_ref().unwrap();
        let sprites = game.draw_frame().sprites();
        let material = SpriteRenderer::material_id("runner-sprite");
        let uv = sprites
            .and_then(|sprites| sprites.get(&material)?.uv_transform)
            .unwrap_or_else(|| runner.uv_transform(runner.frame));
        (0..runner.cells()).find(|&cell| runner.uv_transform(cell) == uv)
    };
    let mut frames = vec![shown(&runtime).unwrap()];
    // Two seconds at six frames a second: every cell, then round again.
    for _ in 0..120 {
        runtime.step().unwrap();
        let frame = shown(&runtime).unwrap();
        if *frames.last().unwrap() != frame {
            frames.push(frame);
        }
        // The farther Frame keeps its Sorting Order on every tick.
        let game = runtime.app().runtime.as_ref().unwrap();
        let order = game
            .draw_frame()
            .sprites()
            .and_then(|sprites| sprites.get("sprite.frame-sprite"))
            .map(|draw| draw.sorting_order);
        assert_eq!(order, Some(1));
    }
    assert_eq!(frames[..9], [0, 1, 2, 3, 4, 5, 6, 7, 0], "{frames:?}");
    assert!(frames.len() >= 12, "{frames:?}");
}
