//! What placing one part of a world costs the tick that places it. Run with
//! `cargo test -p rot-behavior --lib -- --ignored --nocapture bench_place`.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use rot_scene::component_scene::{scene_part, scene_part_key, Component, ComponentScene, Geometry};
use rot_scene::PropertyValue;

use crate::lua_component_tests::{attach_file_script, simple_object};
use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};

/// `objects` boxes with colliders, every tenth with a script, and a terrain
/// of 257 by 257 samples to stand on.
fn fill(scene: &mut ComponentScene, prefix: &str, objects: usize, terrain: bool) {
    for index in 0..objects {
        let id = format!("{prefix}-{index}");
        let (x, z) = ((index % 50) as f32 * 2.0, (index / 50) as f32 * 2.0);
        scene
            .objects
            .push(box_object(&id, [x, 4.0, z], [0.5; 3], None));
        if index % 10 == 0 {
            attach_file_script(
                scene,
                &id,
                &format!("{id}-script"),
                "spin",
                "Assets/Spin.lua",
                "return { on_start = function() end, on_update = function(t) t.rotation[2] = t.rotation[2] + 1 end }",
                BTreeMap::new(),
            );
        }
    }
    if terrain {
        let mut ground = box_object(&format!("{prefix}-ground"), [0.0; 3], [0.5; 3], None);
        for component in &mut ground.components {
            match &mut component.kind {
                Component::MeshRenderer { geometry, .. } => {
                    *geometry = Geometry::Imported {
                        asset: format!("{prefix}-ground"),
                    }
                }
                Component::Collider { shape, .. } => {
                    *shape = rot_scene::ColliderShape::Mesh { convex: false }
                }
                _ => {}
            }
        }
        scene.objects.push(ground);
    }
}

fn ground() -> Arc<rot_assets::Mesh> {
    let terrain = rot_assets::Terrain::flat([100.0, 100.0], 8.0, 257, 257).unwrap();
    Arc::new(terrain.to_mesh().unwrap())
}

/// A scene of `live` boxes that adds a part of `part` boxes in its fifth
/// tick, carrying `others` more parts it never adds.
fn world(live: usize, part: usize, others: usize, terrain: bool) -> (Engine, Runtime) {
    let mut hub = base_scene();
    hub.id = "hub".into();
    fill(&mut hub, "live", live, terrain);
    hub.objects.push(simple_object("loader", None));
    attach_file_script(
        &mut hub,
        "loader",
        "loader-script",
        "loader",
        "Assets/Loader.lua",
        r#"
        return {
            properties = { part = "scene" },
            on_update = function(_, props, _, host)
                if host.frame() == 5 then host.load_additive(props.part) end
            end,
        }
        "#,
        BTreeMap::from([(
            "part".into(),
            PropertyValue::SceneRef(Some("part.scene.json".into())),
        )]),
    );
    for index in 0..=others {
        let file = if index == 0 {
            "part.scene.json".to_owned()
        } else {
            format!("other-{index}.scene.json")
        };
        let mut scene = base_scene();
        scene.id = format!("part-{index}");
        fill(&mut scene, "part", part, terrain);
        hub.runtime_prefabs
            .insert(scene_part_key(&file), scene_part(&file, scene).unwrap());
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(Arc::new(BTreeMap::from([
        ("live-ground".to_owned(), ground()),
        ("part-ground".to_owned(), ground()),
    ])));
    let run = engine.reset_component(&hub, 0).unwrap();
    (engine, run)
}

fn measure(live: usize, part: usize, others: usize, terrain: bool) {
    let (mut engine, mut run) = world(live, part, others, terrain);
    let mut ticks = Vec::new();
    for _ in 0..10 {
        let start = Instant::now();
        engine.step(&mut run).unwrap();
        ticks.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let quiet = ticks[1..4].iter().copied().fold(f64::MAX, f64::min);
    eprintln!(
        "PLACE live={live} part={part} others={others} terrain={terrain} quiet={quiet:.1}ms place={:.1}ms next={:.1}ms",
        ticks[4], ticks[5]
    );
}

#[test]
fn a_population_that_grows_cooks_only_the_new_shapes() {
    let (mut engine, mut run) = world(2, 2, 0, true);
    let cooked = |run: &Runtime| {
        let world = run.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        Arc::clone(&physics.cooked)
    };
    let before = cooked(&run);
    assert_eq!(before.shared_with(&before), 1, "the terrain's shape");
    for _ in 0..6 {
        engine.step(&mut run).unwrap();
    }
    let after = cooked(&run);
    assert_eq!(after.shared_with(&after), 2, "the part's terrain joined it");
    assert_eq!(before.shared_with(&after), 1, "the first was cooked again");
}

#[test]
#[ignore = "a measurement, not a check"]
fn bench_place_a_part() {
    measure(5_000, 1_000, 0, false);
    measure(5_000, 100, 0, false);
    measure(1_000, 1_000, 0, false);
    measure(1_000, 1_000, 20, false);
    measure(1_000, 1_000, 0, true);
}
