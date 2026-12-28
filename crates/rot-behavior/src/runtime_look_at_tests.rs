use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};
use glam::{DQuat, DVec3};
use rot_scene::component_scene::{
    CameraLookAt, CameraView, Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile,
    ScriptMovement, TransformCameraPose,
};
use rot_scene::{BehaviorBinding, BindingTarget, RigidBodyType};
use std::collections::BTreeMap;

fn looking(target: &str, damping: f32) -> CameraView {
    let mut view = CameraView::transform_perspective(60.0);
    let CameraView::Transform(lens) = &mut view else {
        unreachable!()
    };
    let mut look = CameraLookAt::new(target.into());
    look.damping = damping;
    *lens.look_at_mut() = Some(look);
    view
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
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    });
    object
}

fn script(scene: &mut ComponentScene, owner: &str, text: &str) {
    scene.script_files.insert(
        "probe".into(),
        ScriptFile {
            asset_id: "probe".into(),
            path: "Assets/probe.lua".into(),
            text: text.into(),
        },
    );
    let mut object = box_object(owner, [0.0; 3], [0.5; 3], None);
    object.components.clear();
    object.components.push(ComponentInstance {
        id: "probe-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: "probe".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene.objects.push(object);
}

/// A falling box, a floor, and a camera on a turned parent that aims at
/// the box.
fn tracking(damping: f32) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "cart",
        [4.0, 6.0, -6.0],
        [0.5; 3],
        Some(rb_component("cart-body", RigidBodyType::Dynamic)),
    ));
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [20.0, 0.5, 20.0],
        None,
    ));
    let mut rig = camera("rig", "rig-unused", CameraView::transform_perspective(60.0));
    rig.components.clear();
    rig.transform.translation = [0.0, 2.0, 0.0];
    rig.transform.rotation = [0.0, 0.5, 0.0];
    scene.objects.push(rig);
    let mut turret = camera("turret", "lens", looking("cart", damping));
    turret.parent = Some("rig".into());
    turret.transform.translation = [1.0, 0.0, 0.0];
    turret.transform.rotation = [0.3, 0.0, 0.2];
    scene.objects.push(turret);
    scene.gameplay_camera = Some("lens".into());
    scene
}

fn vec(value: [f32; 3]) -> DVec3 {
    DVec3::from_array(value.map(f64::from))
}

fn pose(runtime: &Runtime) -> TransformCameraPose {
    runtime.transform_camera().expect("a gameplay camera")
}

fn aim_error(runtime: &Runtime) -> f64 {
    let pose = pose(runtime);
    let target = DVec3::from_array(runtime.object_world_position("cart").unwrap());
    let wanted = (target - vec(pose.eye)).normalize();
    vec(pose.forward).normalize().angle_between(wanted)
}

#[test]
fn look_at_turns_toward_the_target_every_tick_and_keeps_the_parents_motion() {
    let scene = tracking(0.0);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let rig = DQuat::from_rotation_y(0.5);
    let expected_eye = DVec3::new(0.0, 2.0, 0.0) + rig * DVec3::X;
    let start = runtime.object_translation("cart").unwrap();
    for _ in 0..90 {
        let pose = pose(&runtime);
        assert!(
            (vec(pose.eye) - expected_eye).length() < 1e-5,
            "{:?}",
            pose.eye
        );
        assert!(aim_error(&runtime) < 1e-5, "{}", aim_error(&runtime));
        // Level: no roll, picture upright.
        let right = vec(pose.forward).cross(vec(pose.up)).normalize();
        assert!(right.y.abs() < 1e-5 && pose.up[1] > 0.0);
        engine.step(&mut runtime).unwrap();
    }
    assert!(runtime.object_translation("cart").unwrap()[1] < start[1] - 3.0);
    // The camera's own Transform is never written.
    let world = runtime.component_world.as_ref().unwrap();
    let index = world.object_indices["turret"];
    assert_eq!(world.local_transforms[index].rotation, [0.3, 0.0, 0.2]);
    assert_eq!(world.local_transforms[index].translation, [1.0, 0.0, 0.0]);
}

#[test]
fn damping_lags_behind_a_moving_target_closes_on_a_still_one_and_repeats() {
    let run = || {
        let scene = tracking(0.5);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        // Play starts aimed.
        assert!(aim_error(&runtime) < 1e-5);
        // The stopped preview aims at once, the same as the first tick.
        let world = runtime.component_world.as_ref().unwrap();
        let planned = world
            .draw_plan
            .camera_pose(
                "lens",
                &world.world_matrices,
                &world.world_rotations,
                &world.visual_overrides,
            )
            .unwrap()
            .unwrap();
        assert_eq!(planned, pose(&runtime));
        let mut poses = Vec::new();
        let mut largest: f64 = 0.0;
        for _ in 0..240 {
            engine.step(&mut runtime).unwrap();
            largest = largest.max(aim_error(&runtime));
            poses.push(pose(&runtime));
        }
        (poses, largest, aim_error(&runtime))
    };
    let (first, largest, settled) = run();
    // While the box falls the view trails it; once it rests the view
    // catches up.
    assert!(largest > 1e-3, "{largest}");
    assert!(largest < 0.5, "{largest}");
    assert!(settled < 1e-4, "{settled}");
    let (second, _, _) = run();
    assert_eq!(first, second);
}

#[test]
fn straight_up_or_at_the_eye_keeps_a_whole_view() {
    let mut scene = base_scene();
    scene
        .objects
        .push(box_object("above", [2.0, 9.0, 0.0], [0.5; 3], None));
    let mut turret = camera("turret", "lens", looking("above", 0.0));
    turret.transform.translation = [2.0, 1.0, 0.0];
    turret.transform.rotation = [0.0, 0.7, 0.0];
    scene.objects.push(turret);
    scene.gameplay_camera = Some("lens".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let up = pose(&runtime);
    assert!(
        (vec(up.forward) - DVec3::Y).length() < 1e-6,
        "{:?}",
        up.forward
    );
    // The top of the picture points where the camera's back pointed.
    let back = DQuat::from_rotation_y(0.7) * DVec3::Z;
    assert!((vec(up.up) - back).length() < 1e-5, "{:?}", up.up);

    // A target at the camera's own position gives no direction: the camera
    // keeps the one it had.
    scene.objects[0].transform.translation = [2.0, 1.0, 0.0];
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let held = pose(&runtime);
    let own = DQuat::from_rotation_y(0.7) * -DVec3::Z;
    assert!(
        (vec(held.forward) - own).length() < 1e-5,
        "{:?}",
        held.forward
    );
}

#[test]
fn a_destroyed_target_leaves_the_camera_facing_where_it_last_looked() {
    let mut scene = tracking(0.0);
    script(
        &mut scene,
        "probe",
        r#"local ticks = 0
        return {
            on_update = function(_, _, _, h)
                ticks = ticks + 1
                if ticks == 30 then h.destroy(h.find("cart")) end
            end
        }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut last = None;
    for tick in 1..=60 {
        engine.step(&mut runtime).unwrap();
        let present = runtime.object_translation("cart").is_some();
        if present {
            last = Some(pose(&runtime));
        } else {
            assert!(tick >= 30);
            assert_eq!(Some(pose(&runtime)), last, "tick {tick}");
        }
    }
    assert!(runtime.object_translation("cart").is_none());
    let world = runtime.component_world.as_ref().unwrap();
    let lens = world
        .scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find(|component| component.id == "lens")
        .unwrap();
    let Component::Camera {
        view: CameraView::Transform(lens),
        ..
    } = &lens.kind
    else {
        unreachable!()
    };
    assert_eq!(lens.look_at(), None);
}

#[test]
fn a_blend_into_an_aimed_camera_ends_on_its_aim() {
    let mut scene = tracking(0.0);
    let mut wide = camera("wide", "wide-lens", CameraView::transform_perspective(70.0));
    wide.transform.translation = [0.0, 3.0, 10.0];
    scene.objects.push(wide);
    scene.gameplay_camera = Some("wide-lens".into());
    script(
        &mut scene,
        "probe",
        r#"local ticks = 0
        return {
            on_update = function(_, _, _, h)
                ticks = ticks + 1
                if ticks == 2 then
                    h.set_active_camera(h.find("turret"):component("Camera"), { blend = 0.5 })
                end
            end
        }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
    }
    let draw = runtime.draw_frame();
    assert_eq!(draw.active_camera().unwrap().component_id, "lens");
    let blend = draw.camera_blend().expect("a blend");
    assert_eq!(blend.source_id.as_deref(), Some("wide-lens"));
    assert_eq!(
        blend.to,
        runtime.camera_pose_by_id("lens").unwrap().unwrap()
    );
    assert!(aim_error(&runtime) < 1e-5);
}

#[test]
fn a_missing_target_is_refused_when_the_scene_loads() {
    let mut scene = tracking(0.0);
    for component in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::Camera {
            view: CameraView::Transform(lens),
            ..
        } = &mut component.kind
        {
            if let Some(look) = lens.look_at_mut() {
                look.target = "nobody".into();
            }
        }
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let error = engine.reset_component(&scene, 0).unwrap_err().to_string();
    assert!(
        error.contains("Camera lens Look At target nobody is missing."),
        "{error}"
    );
}
