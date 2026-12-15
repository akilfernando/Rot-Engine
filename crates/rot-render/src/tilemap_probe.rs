//! Offscreen check that each painted tile shows its own sheet cell, an
//! empty cell shows what is behind the map, and repainting one cell
//! changes only that cell's pixels.
use super::particle_probe::Harness;
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::tilemap::Tilemap;
use rot_scene::{ComponentDrawPlan, SceneDrawFrame, Transform};

/// Eight 1-pixel tiles, four across and two down, each a different colour.
/// One texel per tile: any sampling across a tile edge would show.
const TILES: [[u8; 3]; 8] = [
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [255, 0, 255],
    [0, 255, 255],
    [255, 255, 255],
    [0, 0, 0],
];

fn sheet() -> Arc<rot_assets::Texture> {
    let level = |width: u32, height: u32, bytes: Vec<u8>| rot_assets::TextureMip {
        width,
        height,
        bytes,
    };
    let full = TILES
        .iter()
        .flat_map(|[r, g, b]| [*r, *g, *b, 255])
        .collect();
    let texture = rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 4,
        height: 2,
        mips: vec![
            level(4, 2, full),
            level(2, 1, vec![128; 8]),
            level(1, 1, vec![128; 4]),
        ],
    };
    rot_assets::validate_texture(&texture).unwrap();
    Arc::new(texture)
}

/// A 3 by 2 map of 0.8-unit cells with its corner at (-1.2, -0.8).
fn frame(cells: &[(u32, u32, u16)]) -> SceneDrawFrame {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("tiles")).unwrap())
            .unwrap();
    let mut tilemap = Tilemap {
        texture: Some("sheet".into()),
        columns: 4,
        rows: 2,
        cell_size: 0.8,
        width: 3,
        height: 2,
        ..Tilemap::default()
    };
    tilemap.layers[0].cells = tilemap.painted(0, cells.iter().copied()).unwrap();
    scene.objects = vec![ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "ground".into(),
        name: "Ground".into(),
        parent: None,
        transform: Transform {
            translation: [-1.2, -0.8, 0.0],
            ..Transform::default()
        },
        enabled: true,
        components: vec![ComponentInstance {
            id: "ground-tiles".into(),
            enabled: true,
            kind: Component::Tilemap(tilemap),
        }],
    }];
    scene.validate().unwrap();
    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap()
}

fn close(found: [i32; 3], expected: [i32; 3]) -> bool {
    found
        .iter()
        .zip(expected)
        .all(|(found, expected)| (found - expected).abs() < 40)
}

#[test]
#[ignore = "offscreen Vulkan tilemap cell readback"]
fn tilemap_cells_probe() {
    let textures = [("sheet".into(), sheet())].into();
    let harness = Harness::new([256, 192], 1);
    // Cell (x, y) is centred at (-0.8 + 0.8x, -0.4 + 0.8y).
    let centre = |x: u32, y: u32| (-0.8 + 0.8 * x as f32, -0.4 + 0.8 * y as f32);
    // Tile n shows sheet cell n - 1; (1, 1) is left empty.
    let painted = [(0, 0, 1), (1, 0, 2), (2, 0, 7), (0, 1, 4), (2, 1, 6)];
    let image = harness.draw(&frame(&painted), &textures, true);
    let background = harness.pixel(&image, 1.8, 1.3);
    for &(x, y, tile) in &painted {
        let (px, py) = centre(x, y);
        let found = harness.pixel(&image, px, py);
        let expected = TILES[usize::from(tile) - 1].map(i32::from);
        assert!(
            close(found, expected),
            "cell ({x}, {y}) tile {tile}: {found:?}"
        );
        // Near the cell's edges too: no neighbouring texel bleeds in.
        for (dx, dy) in [(-0.35, -0.35), (0.35, 0.35)] {
            let edge = harness.pixel(&image, px + dx, py + dy);
            assert!(close(edge, expected), "cell ({x}, {y}) edge: {edge:?}");
        }
    }
    let (ex, ey) = centre(1, 1);
    let empty = harness.pixel(&image, ex, ey);
    assert!(
        empty.iter().zip(background).all(|(a, b)| (a - b).abs() < 8),
        "the empty cell shows the background {background:?}: {empty:?}"
    );
    assert!(
        !close(background, [0, 0, 255]),
        "background must differ from blue"
    );
    // Painting the empty cell blue changes that cell and no other.
    let mut repainted = painted.to_vec();
    repainted.push((1, 1, 3));
    let after = harness.draw(&frame(&repainted), &textures, true);
    let blue = harness.pixel(&after, ex, ey);
    assert!(close(blue, [0, 0, 255]), "the repainted cell: {blue:?}");
    for &(x, y, _) in &painted {
        let (px, py) = centre(x, y);
        assert_eq!(
            harness.pixel(&after, px, py),
            harness.pixel(&image, px, py),
            "cell ({x}, {y}) is unchanged"
        );
    }
}

/// A 256 by 256 map of 0.015-unit cells, its corner at (-1.92, -1.92),
/// with `full` of its four layers painted in every cell.
fn layered(full: usize) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(Scene::empty("tiles")).unwrap())
            .unwrap();
    let mut tilemap = Tilemap {
        texture: Some("sheet".into()),
        columns: 4,
        rows: 2,
        cell_size: 0.015,
        width: 256,
        height: 256,
        ..Tilemap::default()
    };
    for index in 0..4 {
        if index > 0 {
            let name = format!("Layer {}", index + 1);
            tilemap
                .layers
                .push(rot_scene::tilemap::TileLayer::new(name));
        }
        if index < full {
            let tile = move |x: u32, y: u32| ((x + y + index as u32) % 8 + 1) as u16;
            let cells = (0..256u32).flat_map(|y| (0..256u32).map(move |x| (x, y, tile(x, y))));
            tilemap.layers[index].cells = tilemap.painted(index, cells).unwrap();
        }
    }
    scene.objects = vec![ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "ground".into(),
        name: "Ground".into(),
        parent: None,
        transform: Transform {
            translation: [-1.92, -1.92, 0.0],
            ..Transform::default()
        },
        enabled: true,
        components: vec![ComponentInstance {
            id: "ground-tiles".into(),
            enabled: true,
            kind: Component::Tilemap(tilemap),
        }],
    }];
    scene.validate().unwrap();
    scene
}

#[test]
#[ignore = "timing of a 256 by 256 Tilemap with four full layers on the GPU"]
fn tilemap_four_layer_cost_probe() {
    use std::time::Instant;
    let textures = [("sheet".into(), sheet())].into();
    let harness = Harness::new([1280, 720], 1);
    let median = |mut samples: Vec<f64>| {
        samples.sort_by(f64::total_cmp);
        samples[samples.len() / 2]
    };
    let mut report = Vec::new();
    for full in [0, 4] {
        // The draw plan builds each visible layer's mesh; a fresh scene has
        // no cached mesh.
        let builds: Vec<f64> = (0..5)
            .map(|_| {
                let scene = layered(full);
                let start = Instant::now();
                let frame =
                    ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
                let took = start.elapsed().as_secs_f64() * 1000.0;
                let meshes = (0..4)
                    .filter(|&layer| {
                        let id = rot_scene::tilemap::Tilemap::layer_draw_id("ground-tiles", layer);
                        frame.generated_meshes().get(&id).is_some()
                    })
                    .count();
                assert_eq!(meshes, full);
                took
            })
            .collect();
        let scene = layered(full);
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
        let start = Instant::now();
        harness.draw(&frame, &textures, true);
        let first = start.elapsed().as_secs_f64() * 1000.0;
        let draws: Vec<f64> = (0..20)
            .map(|_| {
                let start = Instant::now();
                harness.draw(&frame, &textures, true);
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        report.push(format!(
            "{full} full layers: plan and mesh build median {:.2} ms, first draw {:.2} ms, \
             later draws median {:.2} ms (each with readback)",
            median(builds),
            first,
            median(draws)
        ));
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let adapter = harness.render.adapter.get_info();
    println!(
        "tilemap cost on {} ({:?}); load {}",
        adapter.name,
        adapter.backend,
        load.trim()
    );
    for line in report {
        println!("{line}");
    }
}
