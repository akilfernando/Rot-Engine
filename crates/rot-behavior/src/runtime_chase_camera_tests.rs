use super::take_sweep_count;
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits};
use glam::Vec3;
use rot_scene::camera_output::CameraOutput;
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile,
    ScriptMovement, ThirdPersonFollowView,
};
use rot_scene::timeline::TimelineCameraCut;
use rot_scene::{BehaviorBinding, BindingTarget, ColliderRole, RigidBodyType};
use std::collections::BTreeMap;
use std::time::Instant;

fn course() -> ComponentScene {
    ComponentScene::read_json(
        &include_bytes!("../../../examples/content/chase-camera/cart-course.scene.json")[..],
    )
    .unwrap()
}

fn arm(runtime: &crate::Runtime, id: &str) -> (Vec3, Vec3, f32) {
    let pose = runtime.camera_pose_by_id(id).unwrap().unwrap();
    let eye = Vec3::from(pose.eye);
    let pivot = Vec3::from(runtime.object_translation("cart").unwrap()) + Vec3::Y * 1.25;
    (eye, pose.forward.into(), eye.distance(pivot))
}

#[test]
fn chase_camera_course_clears_the_wall_recovers_at_fixed_rate_and_turns() {
    let scene = course();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut last_distance = arm(&runtime, "chase-view").2;
    assert!((last_distance - 4.5).abs() < 1e-5);
    let mut blocked = None;
    for tick in 1..=330 {
        engine.step(&mut runtime).unwrap();
        let (eye, forward, distance) = arm(&runtime, "chase-view");
        assert!(
            distance - last_distance <= 3.0 / 60.0 + 1e-5,
            "tick {tick}, {last_distance} to {distance}"
        );
        assert_eq!(
            runtime.draw_frame().camera_pose(),
            runtime.draw_frame().chase_camera_pose("chase-view")
        );
        if matches!(tick, 60 | 120 | 165 | 240 | 330) {
            eprintln!("chase checkpoint {tick}: eye={eye:?} forward={forward:?} arm={distance:.6}");
        }
        match tick {
            60 | 240 | 330 => assert!((distance - 4.5).abs() < 1e-5),
            120 => {
                // The wall's front surface is z = -0.975. Include the radius,
                // independently of the caster report, and reject a false no-hit.
                assert!(
                    eye.z + 0.25 <= -0.975,
                    "camera probe intersects wall: {eye:?}"
                );
                assert!(
                    eye.z > -1.27 && distance > 1.5 && distance < 2.0,
                    "{eye:?} {distance}"
                );
                blocked = Some(distance);
            }
            165 => assert!(distance > blocked.unwrap() && distance < 4.5, "{distance}"),
            _ => (),
        }
        if tick == 330 {
            assert!(forward.abs_diff_eq(Vec3::X, 1e-4));
        } else if tick < 240 {
            assert!(forward.abs_diff_eq(-Vec3::Z, 1e-4));
        }
        last_distance = distance;
    }
}

fn camera(owner: &str, id: &str, view: CameraView) -> ObjectNode {
    let mut object = box_object(owner, [0.0; 3], [0.5; 3], None);
    object.components.clear();
    object.components.push(ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Camera {
            view,
            priority: 0,
            output: None,
        },
    });
    object
}

fn follow() -> CameraView {
    let mut view = ThirdPersonFollowView::new("cart".into());
    view.elevation_degrees = 0.0;
    CameraView::ThirdPersonFollow(view)
}

#[test]
fn chase_camera_reset_ignores_target_and_sensors_and_handles_initial_overlap() {
    let mut scene = base_scene();
    scene
        .objects
        .push(box_object("cart", [0.0; 3], [2.0; 3], None));
    let mut sensor = box_object("sensor", [0.0, 1.25, 2.0], [2.0; 3], None);
    for component in &mut sensor.components {
        if let Component::Collider { role, .. } = &mut component.kind {
            *role = ColliderRole::Sensor;
        }
    }
    scene.objects.push(sensor);
    scene.objects.push(camera("chase", "chase-view", follow()));
    scene.gameplay_camera = Some("chase-view".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(arm(&runtime, "chase-view").2, 4.5);

    scene
        .objects
        .push(box_object("overlap", [0.0, 1.25, 0.0], [0.5; 3], None));
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let pose = runtime.transform_camera().unwrap();
    assert_eq!(pose.eye, [0.0, 1.25, 0.0]);
    assert_eq!(pose.forward, [0.0, 0.0, -1.0]);
    assert_eq!(pose.up, [0.0, 1.0, 0.0]);
    assert!(pose.clip.unwrap().near > 0.0);

    scene
        .objects
        .retain(|object| object.id == "cart" || object.id == "chase");
    scene.objects[0].components.clear();
    take_sweep_count();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(arm(&runtime, "chase-view").2, 4.5);
    assert_eq!(take_sweep_count(), 0);
}

#[test]
fn chase_camera_uses_post_physics_target_pose_without_a_script_or_timeline() {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "cart",
        [0.0, 3.0, 0.0],
        [0.5; 3],
        Some(rb_component("cart-body", RigidBodyType::Dynamic)),
    ));
    scene
        .objects
        .push(box_object("wall", [0.0, 3.5, 2.0], [1.0, 1.0, 0.5], None));
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    scene.objects.push(camera("chase", "chase-view", follow()));
    scene.gameplay_camera = Some("chase-view".into());

    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut distance = arm(&runtime, "chase-view").2;
    assert!((distance - 1.23).abs() < 1e-5);
    for _ in 0..150 {
        engine.step(&mut runtime).unwrap();
        let (eye, _, next_distance) = arm(&runtime, "chase-view");
        let target_y = runtime.object_translation("cart").unwrap()[1];
        assert!((eye.y - (target_y + 1.25)).abs() < 1e-5);
        assert!(next_distance - distance <= 3.0 / 60.0 + 1e-5);
        distance = next_distance;
    }
    assert!(runtime.object_translation("cart").unwrap()[1] < 0.6);
    assert!((distance - 4.5).abs() < 1e-5);
}

#[test]
fn chase_camera_rejected_tick_keeps_the_previous_pose() {
    let mut scene = course();
    scene.script_files.insert(
        "reject".into(),
        ScriptFile {
            asset_id: "reject".into(),
            path: "Assets/reject.lua".into(),
            text: r#"return { on_update = function(o, p, dt, host)
            if host.frame() == 165 then error("reject this tick") end
        end }"#
                .into(),
        },
    );
    scene
        .objects
        .iter_mut()
        .find(|object| object.id == "timeline")
        .unwrap()
        .components
        .push(ComponentInstance {
            id: "reject-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("timeline".into()),
                    source_id: "reject".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..164 {
        engine.step(&mut runtime).unwrap();
    }
    let committed = runtime.draw_frame().chase_camera_samples().unwrap().clone();
    let arm_before = arm(&runtime, "chase-view").2;
    assert!(arm_before > 2.0 && arm_before < 4.5, "{arm_before}");
    take_sweep_count();
    let rejected = engine
        .step(&mut runtime)
        .expect_err("script deliberately rejects the tick");
    assert!(
        rejected.to_string().contains("reject this tick"),
        "{rejected:?}"
    );
    assert_eq!(runtime.tick(), 164);
    assert!(std::sync::Arc::ptr_eq(
        &committed,
        runtime.draw_frame().chase_camera_samples().unwrap()
    ));
    assert_eq!(take_sweep_count(), 0);
}

#[test]
fn chase_camera_blends_share_physics_pose_in_both_directions_and_outputs() {
    let mut scene = course();
    scene.objects.push(camera(
        "ordinary",
        "ordinary-view",
        CameraView::transform_perspective(50.0),
    ));
    let mut auxiliary = camera("auxiliary", "auxiliary-view", follow());
    let Component::Camera { output, .. } = &mut auxiliary.components[0].kind else {
        unreachable!("camera")
    };
    *output = Some(CameraOutput::Viewport {
        rect: [0.65, 0.2, 0.3, 0.3],
        primary: false,
        order: 1,
    });
    scene.objects.push(auxiliary);
    let timeline = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "timeline")
        .unwrap();
    let Component::Timeline(timeline) = &mut timeline.components[0].kind else {
        unreachable!("timeline")
    };
    timeline.camera_cuts = vec![
        TimelineCameraCut {
            time: 2.0,
            camera: "ordinary-view".into(),
            blend: 0.5,
        },
        TimelineCameraCut {
            time: 2.15,
            camera: "chase-view".into(),
            blend: 0.5,
        },
    ];
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut ordinary = None;
    let mut restored = None;
    for _ in 0..142 {
        let previous = runtime
            .draw_frame()
            .active_camera()
            .unwrap()
            .component_id
            .clone();
        engine.step(&mut runtime).unwrap();
        let draw = runtime.draw_frame();
        assert_eq!(
            draw.chase_camera_pose("auxiliary-view"),
            Some(draw.camera_outputs()[0].pose)
        );
        let active = &draw.active_camera().unwrap().component_id;
        if active != &previous {
            let blend = draw.camera_blend().expect("requested blend is retained");
            let chase = runtime.camera_pose_by_id("chase-view").unwrap().unwrap();
            if active == "ordinary-view" {
                assert_eq!(blend.source_id.as_deref(), Some("chase-view"));
                assert_eq!(blend.from, chase);
                assert_eq!(
                    blend.to,
                    runtime.camera_pose_by_id("ordinary-view").unwrap().unwrap()
                );
                ordinary = Some(runtime.tick());
            } else {
                assert_eq!(active, "chase-view");
                assert_eq!(blend.to, chase);
                restored = Some(runtime.tick());
            }
        }
    }
    assert!(ordinary.is_some() && restored > ordinary);
}

#[test]
#[ignore = "release timing on a quiet CPU"]
fn bench_chase_camera_1000_static_colliders() {
    let mut scene = base_scene();
    let mut target = box_object("cart", [0.0; 3], [0.5; 3], None);
    target.components.clear();
    scene.objects.push(target);
    scene
        .objects
        .push(box_object("blocker", [0.0, 1.25, 2.0], [0.5; 3], None));
    for i in 0..999 {
        let x = 10.0 + (i % 40) as f32 * 3.0;
        let z = 2.0 + (i / 40) as f32 * 3.0;
        scene
            .objects
            .push(box_object(&format!("box-{i}"), [x, 0.0, z], [0.5; 3], None));
    }
    scene.gameplay_camera = Some("chase-view".into());
    scene.objects.push(camera("chase", "chase-view", follow()));
    for trial in 0..5 {
        for chase in [trial % 2 == 1, trial % 2 == 0] {
            let view = if chase {
                follow()
            } else {
                CameraView::transform_perspective(55.0)
            };
            let last = scene.objects.last_mut().unwrap();
            let Component::Camera { view: current, .. } = &mut last.components[0].kind else {
                unreachable!("camera")
            };
            *current = view;
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            for _ in 0..1_000 {
                engine.step(&mut runtime).unwrap();
            }
            take_sweep_count();
            let mut times = Vec::with_capacity(10_000);
            for _ in 0..10_000 {
                let now = Instant::now();
                engine.step(&mut runtime).unwrap();
                times.push(now.elapsed().as_nanos());
            }
            let sweeps = take_sweep_count();
            assert_eq!(sweeps, if chase { times.len() } else { 0 });
            times.sort_unstable();
            eprintln!(
                "trial {} {} 1000 colliders, {} ticks: p50 {} ns p95 {} ns max {} ns, sweeps {sweeps}",
                trial + 1, if chase { "chase" } else { "ordinary" }, times.len(),
                times[times.len() / 2], times[times.len() * 95 / 100], times[times.len() - 1],
            );
        }
    }
}
