//! Animated tiles in Play: the frame follows game time, and nothing but the
//! drawn texture changes.
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::tilemap::{AnimatedTile, Tilemap};
use rot_scene::{BehaviorBinding, BindingTarget, RigidBodyType, Transform};
use std::sync::Arc;

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

const STILL: &str = "tilemap.ground-tiles";
const WATER: &str = "tilemap.ground-tiles~0";

/// One row of eight 1-unit cells with Collision: tile 1 in cells 0 to 6,
/// still tile 2 in cell 7. With `animated`, tile 1 plays tiles 5, 6 and 7
/// at four frames a second.
fn ground(animated: bool) -> ComponentInstance {
    let mut tilemap = Tilemap {
        columns: 4,
        rows: 2,
        width: 8,
        height: 1,
        ..Tilemap::default()
    };
    if animated {
        tilemap.animated_tiles = vec![AnimatedTile {
            tile: 1,
            frames: vec![5, 6, 7],
            fps: 4.0,
        }];
    }
    tilemap.layers[0].collision = true;
    tilemap.layers[0].cells = tilemap
        .painted(0, (0..8).map(|x| (x, 0, if x == 7 { 2 } else { 1 })))
        .unwrap();
    ComponentInstance {
        id: "ground-tiles".into(),
        enabled: true,
        kind: Component::Tilemap(tilemap),
    }
}

/// The ground, a box falling onto it and a script that checks the cells a
/// script reads every tick and runs `extra` from `on_update`.
fn scene(animated: bool, extra: &str) -> ComponentScene {
    let mut scene = base_scene();
    scene.script_files.insert(
        "reader".into(),
        ScriptFile {
            asset_id: "asset-reader".into(),
            path: "reader.lua".into(),
            text: format!(
                r#"local tick = 0
return {{
    on_update = function(_, _, _, host)
        tick = tick + 1
        local map = host.self:component("Tilemap")
        assert(map:get_cell(0, 0) == 1 and map:get_cell(7, 0) == 2, "cells")
        {extra}
    end,
}}"#
            ),
        },
    );
    scene.objects.push(ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "ground".into(),
        name: "Ground".into(),
        enabled: true,
        parent: None,
        transform: Transform::default(),
        components: vec![
            ground(animated),
            ComponentInstance {
                id: "script".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object("ground".into()),
                        source_id: "reader".into(),
                        enabled: true,
                        properties: Default::default(),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                    source_kind: None,
                    movement: ScriptMovement::Ordinary,
                },
            },
        ],
    });
    scene.objects.push(box_object(
        "crate",
        [1.5, 3.0, 0.0],
        [0.3, 0.3, 0.3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    scene
}

/// The texture transform the frame table gives a draw, if any.
fn uv(runtime: &Runtime, id: &str) -> Option<[f32; 4]> {
    runtime.draw_frame().sprites()?.get(id)?.uv_transform
}

fn tilemap(scene: &ComponentScene) -> &Tilemap {
    scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|part| match &part.kind {
            Component::Tilemap(tilemap) => Some(tilemap),
            _ => None,
        })
        .unwrap()
}

/// The frame shown, by position in the animated tile's frames.
fn shown(runtime: &Runtime, map: &Tilemap) -> usize {
    match uv(runtime, WATER) {
        None => 0,
        Some(uv) => (0..3)
            .find(|&frame| map.animated_uv(0, frame) == uv)
            .expect("a frame's offset"),
    }
}

fn saved(scene: &ComponentScene) -> Vec<u8> {
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    bytes
}

#[test]
fn an_animated_cell_changes_frame_at_its_time_and_nothing_else_changes() {
    let scene = scene(true, "");
    let still = self::scene(false, "");
    let map = tilemap(&scene).clone();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut plain = engine.reset_component(&still, 0).unwrap();
    let before = saved(&runtime.component_world.as_ref().unwrap().scene);
    let mesh = |runtime: &Runtime, id: &str| {
        runtime
            .draw_frame()
            .generated_meshes()
            .get(id)
            .cloned()
            .unwrap()
    };
    // Both draws exist from the start; the still cells' mesh holds only
    // the still cell, the animated draw the seven others.
    let (still_mesh, water_mesh) = (mesh(&runtime, STILL), mesh(&runtime, WATER));
    assert_eq!(
        (still_mesh.vertices.len(), water_mesh.vertices.len()),
        (4, 28)
    );
    assert_eq!(
        shown(&runtime, &map),
        0,
        "game time 0 shows the first frame"
    );
    let mut changes = Vec::new();
    for tick in 1..=60 {
        let frame = shown(&runtime, &map);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut plain).unwrap();
        if shown(&runtime, &map) != frame {
            changes.push((tick, shown(&runtime, &map)));
        }
        // The still cells never take a frame; neither mesh is rebuilt.
        assert_eq!(uv(&runtime, STILL), None, "tick {tick}");
        assert!(Arc::ptr_eq(&still_mesh, &mesh(&runtime, STILL)));
        assert!(Arc::ptr_eq(&water_mesh, &mesh(&runtime, WATER)));
        // Physics is the same as on a map without the animated tile.
        assert_eq!(
            runtime.object_translation("crate"),
            plain.object_translation("crate"),
            "tick {tick}"
        );
    }
    // At 60 ticks a second a new frame shows every 15 ticks, the first
    // after a quarter second of game time.
    assert_eq!(changes, [(16, 1), (31, 2), (46, 0)]);
    let rest = runtime.object_translation("crate").unwrap()[1];
    assert!((1.2..=1.4).contains(&rest), "landed on the tiles: {rest}");
    // The running scene, and so a save of it, is the same as at the start.
    assert_eq!(
        saved(&runtime.component_world.as_ref().unwrap().scene),
        before
    );
}

#[test]
fn animated_tiles_hold_at_time_scale_zero_and_follow_a_slower_scale() {
    // Half speed from tick 10; frozen from tick 40. At time scale 0 the
    // script's updates stop too, so the freeze lasts.
    let scene = scene(
        true,
        r#"if tick == 10 then host.set_time_scale(0.5)
        elseif tick == 40 then host.set_time_scale(0) end"#,
    );
    let map = tilemap(&scene).clone();
    let item = &map.animated_tiles[0];
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut changes = Vec::new();
    for tick in 1..=200 {
        let frame = shown(&runtime, &map);
        let time = runtime.scene_flow.time();
        engine.step(&mut runtime).unwrap();
        // Every tick shows the frame of the game time it started at.
        assert_eq!(shown(&runtime, &map), item.frame_at(time), "tick {tick}");
        if shown(&runtime, &map) != frame {
            changes.push((tick, (time * 1000.0).round() as i64));
        }
    }
    // A scale set in tick n applies from tick n + 1, so 0.25 s of game
    // time comes after 10 ticks at full speed and 10 at half: tick 21,
    // where unscaled it is tick 16. The next frame, at 0.5 s, would come
    // at tick 51, but game time stops at 10/60 + 30/120 s after tick 40.
    assert_eq!(changes, [(21, 250)], "half speed, then held");
    let stopped = runtime.scene_flow.time();
    assert!(
        (stopped - (10.0 / 60.0 + 30.0 / 120.0)).abs() < 1e-9,
        "{stopped}"
    );
    assert_eq!(shown(&runtime, &map), 1);
}

#[test]
fn a_scene_without_animated_tiles_publishes_no_frame_table() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene(false, ""), 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
        assert!(runtime.draw_frame().sprites().is_none());
    }
    let world = runtime.component_world.as_ref().unwrap();
    assert!(world.sprites.current().is_none());
}

/// A tick's cost with one 256 by 256 layer, every cell painted, with no
/// animated tile or with all eight of its tiles animated at 60 frames a
/// second, so every tick shows a new frame.
#[test]
#[ignore = "timing of ticks with a 256 by 256 layer of animated tiles"]
fn tick_cost_of_a_full_layer_with_and_without_animated_tiles() {
    use std::time::Instant;
    let mut report = Vec::new();
    for animated in [false, true] {
        let mut tilemap = Tilemap {
            columns: 4,
            rows: 2,
            width: 256,
            height: 256,
            cell_size: 0.1,
            ..Tilemap::default()
        };
        let cells =
            (0..256u32).flat_map(|y| (0..256u32).map(move |x| (x, y, ((x + y) % 8 + 1) as u16)));
        tilemap.layers[0].cells = tilemap.painted(0, cells).unwrap();
        if animated {
            tilemap.animated_tiles = (1..=8u16)
                .map(|tile| AnimatedTile {
                    tile,
                    frames: vec![tile, tile % 8 + 1],
                    fps: 60.0,
                })
                .collect();
        }
        let mut scene = base_scene();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "ground".into(),
            name: "Ground".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "ground-tiles".into(),
                enabled: true,
                kind: Component::Tilemap(tilemap),
            }],
        });
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..10 {
            engine.step(&mut runtime).unwrap();
        }
        let mut moved = false;
        let mut samples: Vec<f64> = (0..120)
            .map(|_| {
                let start = Instant::now();
                engine.step(&mut runtime).unwrap();
                let took = start.elapsed().as_secs_f64() * 1000.0;
                moved |= uv(&runtime, "tilemap.ground-tiles~0").is_some();
                took
            })
            .collect();
        assert_eq!(moved, animated, "frames change only with animated tiles");
        samples.sort_by(f64::total_cmp);
        report.push(format!(
            "{}: tick median {:.3} ms, p95 {:.3} ms",
            if animated {
                "every cell animated"
            } else {
                "no animated tile"
            },
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        ));
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("animated tile tick cost ({profile}); load {}", load.trim());
    for line in report {
        println!("{line}");
    }
}
