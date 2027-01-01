use std::{collections::BTreeMap, sync::Arc, time::Instant};

use rot_assets::{Mesh, Vertex};
use rot_scene::{
    component_scene::{
        Component, ComponentInstance, Geometry, ObjectNode, ScriptFile, ScriptMovement,
    },
    BehaviorBinding, BindingTarget, ColliderRole, ColliderShape, RigidBodyType,
};

use crate::{Engine, Limits, LiveComponentPatch, Runtime};

use super::{
    tests::{base_scene, box_object, rb_component},
    RigidBodyWrite,
};

fn grid(width: u32, depth: u32) -> Arc<Mesh> {
    let stride = width + 1;
    let mut vertices = Vec::new();
    for z in 0..=depth {
        for x in 0..=width {
            vertices.push(Vertex {
                position: [
                    x as f32 - width as f32 * 0.5,
                    0.0,
                    z as f32 - depth as f32 * 0.5,
                ],
                normal: [0.0, 1.0, 0.0],
            });
        }
    }
    let mut indices = Vec::new();
    for z in 0..depth {
        for x in 0..width {
            let a = z * stride + x;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    Arc::new(Mesh {
        vertices,
        indices,
        texcoords: None,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    })
}

fn set_collider(
    object: &mut ObjectNode,
    shape: ColliderShape,
    role: ColliderRole,
    friction: f32,
    bounciness: f32,
) {
    object.components[1].kind = Component::Collider {
        role,
        offset: [0.0; 3],
        shape,
        friction,
        bounciness,
        one_way: None,
        material: None,
    };
}

fn mesh_floor() -> ObjectNode {
    let mut floor = box_object("floor", [0.0; 3], [0.5; 3], None);
    floor.components[0].kind = Component::MeshRenderer {
        geometry: Geometry::Imported {
            asset: "floor-mesh".into(),
        },
        tint: [1.0; 4],
        material: None,
        lod_levels: Vec::new(),
        cross_fade: false,
        shapes: Default::default(),
        cast_shadows: Default::default(),
        is_static: false,
    };
    set_collider(
        &mut floor,
        ColliderShape::Mesh { convex: false },
        ColliderRole::Blocker,
        0.5,
        0.0,
    );
    floor
}

fn dynamic(id: &str, translation: [f32; 3], shape: ColliderShape, friction: f32) -> ObjectNode {
    let mut node = box_object(
        id,
        translation,
        [0.5; 3],
        Some(rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic)),
    );
    set_collider(&mut node, shape, ColliderRole::Blocker, friction, 0.0);
    node
}

fn engine_with_mesh(mesh: Arc<Mesh>) -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(Arc::new([("floor-mesh".into(), mesh)].into()));
    engine
}

fn set_velocity(runtime: &Runtime, id: &str, v: [f32; 3]) {
    let writes = [(
        id.to_owned(),
        RigidBodyWrite {
            velocity: Some(v),
            ..RigidBodyWrite::default()
        },
    )]
    .into();
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .physics
        .as_ref()
        .unwrap()
        .borrow_mut()
        .apply_lua_writes(&writes);
}

#[test]
fn sphere_rests_on_imported_mesh_and_lua_reads_contact_and_shape_queries() {
    let mut scene = base_scene();
    let mut floor = mesh_floor();
    // A hidden renderer still supplies triangles.
    floor.components[0].enabled = false;
    scene.objects.push(floor);
    let mut ball = dynamic(
        "ball",
        [0.0, 3.0, 0.0],
        ColliderShape::Sphere { radius: 0.5 },
        0.5,
    );
    let mut capsule = box_object("capsule-sensor", [5.0, 0.0, 0.0], [0.5; 3], None);
    set_collider(
        &mut capsule,
        ColliderShape::Capsule {
            radius: 0.5,
            height: 2.0,
        },
        ColliderRole::Sensor,
        0.5,
        0.0,
    );
    let mut mesh_sensor = mesh_floor();
    mesh_sensor.id = "mesh-sensor".into();
    mesh_sensor.components[0].id = "mesh-sensor-renderer".into();
    mesh_sensor.components[1].id = "mesh-sensor-shape".into();
    mesh_sensor.transform.translation[0] = 12.0;
    set_collider(
        &mut mesh_sensor,
        ColliderShape::Mesh { convex: false },
        ColliderRole::Sensor,
        0.5,
        0.0,
    );

    scene.script_files.insert(
        "checks".into(),
        ScriptFile {
            asset_id: "checks".into(),
            path: "Scripts/checks.lua".into(),
            text: r#"
local queried = false
return {
    on_update = function(tr, props, dt, host)
        if queried then return end
        queried = true
        local down = {0, -1, 0}
        local ray = host.raycast({0, 4, 0}, down, 10, {exclude_self = true})
        assert(ray.object_id == "floor" and math.abs(ray.point[2]) < 0.01)
        local cast = host.shapecast({type = "sphere", radius = .2}, {0, 4, 0}, down, 10, {exclude_self = true})
        assert(cast.object_id == "floor" and math.abs(cast.distance - 3.8) < 0.01)
        local sensor = {include_sensors = true}
        local ray_capsule = host.raycast({5, 4, 0}, down, 10, sensor)
        assert(ray_capsule.object_id == "capsule-sensor" and math.abs(ray_capsule.point[2] - 1) < 0.01)
        local cast_capsule = host.shapecast({type = "sphere", radius = .2}, {5, 4, 0}, down, 10, sensor)
        assert(cast_capsule.object_id == "capsule-sensor" and math.abs(cast_capsule.distance - 2.8) < 0.01)
        assert(host.overlap(host.self, {5, .5, 0}, host.find("capsule-sensor")).overlapping)
        assert(host.overlap(host.self, {12, .25, 0}, host.find("mesh-sensor")).overlapping)
        assert(not host.overlap(host.self, {12, 1, 0}, host.find("mesh-sensor")).overlapping)
    end,
    on_collision_enter = function(tr, props, other, host, contact)
        assert(other.id == "floor")
        assert(math.abs(contact.point[1]) < 0.05)
        assert(math.abs(contact.point[2]) < 0.05)
        assert(math.abs(contact.point[3]) < 0.05)
        assert(contact.normal[2] > 0.99)
        assert(contact.impulse > 0)
        host.log("correct mesh contact")
    end,
}"#.into(),
        },
    );
    ball.components.push(ComponentInstance {
        id: "ball-checks".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("ball".into()),
                source_id: "checks".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene.objects.extend([ball, capsule, mesh_sensor]);
    let mut engine = engine_with_mesh(grid(6, 6));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut contact_count = 0;
    for _ in 0..150 {
        engine.step(&mut runtime).unwrap();
        contact_count += runtime
            .script_logs()
            .iter()
            .filter(|log| log.message == "correct mesh contact")
            .count();
    }
    assert!(contact_count > 0);
    let position = runtime.object_translation("ball").unwrap();
    assert!((position[1] - 0.5).abs() < 0.04, "{position:?}");
}

#[test]
fn capsule_rolls_then_falls_off_mesh_edge() {
    let mut scene = base_scene();
    scene.objects.push(mesh_floor());
    let mut capsule = dynamic(
        "roller",
        [0.0, 0.27, 0.35],
        ColliderShape::Capsule {
            radius: 0.25,
            height: 1.5,
        },
        0.5,
    );
    capsule.transform.rotation[0] = std::f32::consts::FRAC_PI_2;
    scene.objects.push(capsule);
    let mut engine = engine_with_mesh(grid(4, 6));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    set_velocity(&runtime, "roller-rb", [5.0, 0.0, 0.0]);
    let mut rolled = false;
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
        let t = &runtime.component_transforms().unwrap()[1];
        rolled |= t.translation[0] > 0.25
            && (t.translation[1] - 0.25).abs() < 0.04
            && t.rotation[2].abs() > 0.2;
    }
    let position = runtime.object_translation("roller").unwrap();
    assert!(
        rolled && position[0] > 2.5 && position[1] < -1.0,
        "{position:?}, rolled={rolled}"
    );
}

#[test]
fn bounciness_recovers_half_the_drop_height_after_live_edit() {
    let mut scene = base_scene();
    scene.objects.push(mesh_floor());
    scene.objects.push(dynamic(
        "ball",
        [0.0, 3.0, 0.0],
        ColliderShape::Sphere { radius: 0.5 },
        0.5,
    ));
    let mut engine = engine_with_mesh(grid(6, 6));

    for bounciness in [0.0, 0.8] {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..15 {
            engine.step(&mut runtime).unwrap();
        }
        let mut update = scene.objects[0].components[1].clone();
        if let Component::Collider {
            bounciness: value, ..
        } = &mut update.kind
        {
            *value = bounciness;
        }
        let patch = LiveComponentPatch {
            components: vec![("floor".into(), update)],
            ..LiveComponentPatch::default()
        };
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        let mut rebound = 0.0_f32;
        for tick in 16..150 {
            engine.step(&mut runtime).unwrap();
            if tick >= 46 {
                rebound = rebound.max(runtime.object_translation("ball").unwrap()[1]);
            }
        }
        if bounciness == 0.0 {
            assert!(rebound < 0.55, "{rebound}");
        } else {
            assert!(rebound >= 0.5 + (3.0 - 0.5) * 0.5, "{rebound}");
        }
    }
}

#[test]
fn friction_zero_slides_farther_than_friction_one_on_existing_mesh_contacts() {
    let mut scene = base_scene();
    scene.objects.push(mesh_floor());
    scene.objects.push(dynamic(
        "box",
        [0.0, 0.5, 0.3],
        ColliderShape::Box {
            half_extents: [0.5; 3],
        },
        1.0,
    ));
    let mut engine = engine_with_mesh(grid(30, 6));
    let mut distance = Vec::new();
    for friction in [0.0, 1.0] {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..30 {
            engine.step(&mut runtime).unwrap();
        }
        let mut update = scene.objects[0].components[1].clone();
        if let Component::Collider {
            friction: value, ..
        } = &mut update.kind
        {
            *value = friction;
        }
        let patch = LiveComponentPatch {
            components: vec![("floor".into(), update)],
            ..LiveComponentPatch::default()
        };
        engine.apply_live_patch(&mut runtime, &patch).unwrap();
        set_velocity(&runtime, "box-rb", [3.0, 0.0, 0.0]);
        for _ in 0..90 {
            engine.step(&mut runtime).unwrap();
        }
        distance.push(runtime.object_translation("box").unwrap()[0]);
    }
    assert!(distance[0] > 4.0 && distance[1] < 2.0, "{distance:?}");
}

#[test]
fn dynamic_mesh_uses_convex_hull_even_through_compound_parent() {
    let mut scene = base_scene();
    let mut body = box_object(
        "body",
        [0.0; 3],
        [0.5; 3],
        Some(rb_component("body-rb", RigidBodyType::Dynamic)),
    );
    body.components.drain(..2);
    scene.objects.push(body);
    let mut child = box_object("child", [0.0; 3], [0.5; 3], None);
    child.parent = Some("body".into());
    set_collider(
        &mut child,
        ColliderShape::Mesh { convex: false },
        ColliderRole::Blocker,
        0.5,
        0.0,
    );
    scene.objects.push(child);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let physics = runtime
        .component_world
        .as_ref()
        .unwrap()
        .physics
        .as_ref()
        .unwrap()
        .borrow();
    let handle = physics.component_to_collider["child-col"];
    let collider = &physics.world.colliders[handle];
    assert!(collider.shape().as_convex_polyhedron().is_some());
}

#[test]
#[ignore = "release physics budget for a 100,000-triangle floor with 1,000 boxes"]
fn bench_100k_triangle_mesh_with_1k_boxes() {
    let mut scene = base_scene();
    scene.objects.push(mesh_floor());
    for i in 0..1_000 {
        let x = (i % 50) as f32 * 2.5 - 62.125;
        let z = (i / 50) as f32 * 3.0 - 29.375;
        scene.objects.push(dynamic(
            &format!("box-{i}"),
            [x, 0.42, z],
            ColliderShape::Box {
                half_extents: [0.4; 3],
            },
            if i % 2 == 0 { 0.0 } else { 0.5 },
        ));
    }
    let mesh = grid(250, 200);
    assert_eq!(mesh.indices.len() / 3, 100_000);
    let mut engine = engine_with_mesh(mesh);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for i in (0..1_000).step_by(2) {
        set_velocity(&runtime, &format!("box-{i}-rb"), [0.0, 0.0, 1.75]);
    }
    for _ in 0..15 {
        engine.step(&mut runtime).unwrap();
    }
    let measure = |engine: &mut Engine, runtime: &mut Runtime| {
        let mut samples = [0.0; 120];
        for sample in &mut samples {
            let start = Instant::now();
            engine.step(runtime).unwrap();
            *sample = start.elapsed().as_secs_f64() * 1000.0;
        }
        samples.sort_by(f64::total_cmp);
        (
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
        )
    };
    let (settling_p50, settling_p95) = measure(&mut engine, &mut runtime);
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
    }
    let before = runtime.object_translation("box-0").unwrap()[2];
    let (p50, p95) = measure(&mut engine, &mut runtime);
    let sliding = runtime.object_translation("box-0").unwrap();
    let displacement = sliding[2] - before;
    let phys = runtime
        .component_world
        .as_ref()
        .unwrap()
        .physics
        .as_ref()
        .unwrap()
        .borrow();
    let contacts = phys
        .world
        .narrow_phase
        .contact_pairs()
        .filter(|pair| pair.has_any_active_contact())
        .count();
    let sleeping = phys
        .world
        .bodies
        .iter()
        .filter(|(_, body)| body.is_sleeping())
        .count();
    let moving = phys
        .world
        .bodies
        .iter()
        .filter(|(_, body)| body.linvel().z > 1.5)
        .count();
    eprintln!("BENCH_100K_MESH_1K_BOXES settling_p50={settling_p50:.3}ms settling_p95={settling_p95:.3}ms steady_p50={p50:.3}ms steady_p95={p95:.3}ms contacts={contacts} sleeping={sleeping} moving={moving} sliding_m={displacement:.3}");
    assert_eq!(sleeping, 500, "stationary boxes should settle naturally");
    assert_eq!(moving, 500, "sliding boxes should remain in motion");
    assert!(
        contacts >= 990,
        "expected boxes resting against the mesh, got {contacts} simultaneous contacts"
    );
    assert!(
        displacement > 3.0,
        "{sliding:?}, displacement {displacement}"
    );
    assert!(runtime.component_transforms().unwrap()[1..]
        .iter()
        .all(|t| (0.35..0.45).contains(&t.translation[1])));
    assert!(p95 <= 4.0, "physics step exceeded 4 ms at p95: {p95:.3} ms");
}
