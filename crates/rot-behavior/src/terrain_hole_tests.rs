//! A hole cut in a terrain, seen by bodies, rays and Nav Agents in Play.
use std::sync::Arc;

use rot_assets::{Terrain, TerrainBrush, TerrainBrushMode};
use rot_scene::component_scene::Geometry;

use super::*;

const LEVEL: f32 = 2.0;

/// Level ground 32 by 32 at height 2 in half-unit squares, with a hole
/// about 8 across around the origin, or whole again.
fn meshes(filled: bool) -> crate::CollisionMeshes {
    let mut terrain = Terrain::flat([32.0, 32.0], LEVEL * 4.0, 65, 65).unwrap();
    let whole = terrain.to_mesh().unwrap();
    let hole = |fill| TerrainBrush {
        mode: TerrainBrushMode::Hole { fill },
        center: [0.0, 0.0],
        radius: 4.0,
        strength: 1.0,
        height: 0.0,
    };
    assert!(terrain.sculpt(&hole(false)).unwrap());
    if filled {
        assert!(terrain.sculpt(&hole(true)).unwrap());
        assert_eq!(terrain.to_mesh().unwrap(), whole);
    }
    // Through the file, as a project would have it.
    let mesh = Terrain::parse(&terrain.to_bytes().unwrap())
        .unwrap()
        .to_mesh()
        .unwrap();
    Arc::new(BTreeMap::from([("ground".to_owned(), Arc::new(mesh))]))
}

fn terrain_scene() -> ComponentScene {
    let mut scene = base_scene();
    let mut ground = box_object("terrain", [0.0; 3], [0.5; 3], None);
    for component in &mut ground.components {
        match &mut component.kind {
            Component::MeshRenderer { geometry, .. } => {
                *geometry = Geometry::Imported {
                    asset: "ground".into(),
                }
            }
            Component::Collider { shape, .. } => {
                *shape = rot_scene::ColliderShape::Mesh { convex: false }
            }
            _ => {}
        }
    }
    scene.objects.push(ground);
    scene
}

#[test]
fn a_body_and_a_ray_pass_through_a_hole_and_not_through_filled_ground() {
    for filled in [false, true] {
        let mut scene = terrain_scene();
        for (id, x) in [("over-hole", 1.0), ("beside", 8.0)] {
            scene.objects.push(box_object(
                id,
                [x, 5.0, 1.0],
                [0.5; 3],
                Some(crate::physics::tests::rb_component(
                    &format!("{id}-rb"),
                    rot_scene::RigidBodyType::Dynamic,
                )),
            ));
        }
        let probe = agent(
            &mut scene,
            "probe",
            [-14.0, 2.5, -14.0],
            r#"return { on_update = function(o, props, dt, host)
                local down = host.raycast({-1, 10, -1}, {0, -1, 0}, 50)
                local beside = host.raycast({-8, 10, -1}, {0, -1, 0}, 50)
                host.log((down and down.object_id or "through") .. " " .. beside.object_id)
            end }"#,
        );
        scene.objects.push(probe);
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_collision_meshes(meshes(filled));
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..120 {
            engine.step(&mut runtime).unwrap();
        }
        let height = |id: &str| runtime.object_translation(id).unwrap()[1];
        assert!((height("beside") - LEVEL - 0.5).abs() < 0.05);
        if filled {
            assert_eq!(last_log(&runtime), "terrain terrain");
            assert!((height("over-hole") - LEVEL - 0.5).abs() < 0.05);
        } else {
            assert_eq!(last_log(&runtime), "through terrain");
            assert!(height("over-hole") < -5.0, "{}", height("over-hole"));
        }
    }
}

#[test]
fn an_agent_plans_around_a_hole_and_straight_over_filled_ground() {
    for filled in [false, true] {
        let mut scene = terrain_scene();
        let walker = agent(
            &mut scene,
            "walker",
            [-10.0, LEVEL + 0.5, 0.0],
            r#"local sent = false
            return { on_update = function(o, props, dt, host)
                local agent = host.self:component("NavAgent")
                if not sent then
                    sent = true
                    agent:set_destination({10, 2, 0})
                end
                host.log(agent.status)
            end }"#,
        );
        scene.objects.push(walker);
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_collision_meshes(meshes(filled));
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut widest: f32 = 0.0;
        for _ in 0..900 {
            engine.step(&mut runtime).unwrap();
            let at = runtime.object_translation("walker").unwrap();
            if !filled {
                assert!(at[0].hypot(at[2]) > 3.7, "over the hole at {at:?}");
            }
            assert!((at[1] - LEVEL - 0.5).abs() < 0.1, "{at:?}");
            widest = widest.max(at[2].abs());
            if last_log(&runtime) == "arrived" {
                break;
            }
        }
        assert_eq!(last_log(&runtime), "arrived", "filled {filled}");
        if filled {
            assert!(widest < 0.5, "it walks straight: {widest}");
        } else {
            assert!(widest > 3.7, "it goes round: {widest}");
        }
    }
}
