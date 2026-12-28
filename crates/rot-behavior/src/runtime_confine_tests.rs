//! Confine To in Play: for each kind of view the eye never leaves the box
//! while the target walks out of it, moves no faster than the target as it
//! slides along a face, and comes back with it; a camera that looks at
//! something keeps looking at it; shake stays inside; and a camera pushed
//! against a face with Snap to Pixels draws from the same pixel every tick.
use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};
use glam::{DMat4, DVec3};
use rot_scene::camera_confine::CameraConfine;
use rot_scene::camera_follow_2d::CameraFollow2d;
use rot_scene::component_scene::{
    CameraLookAt, CameraView, Component, ComponentInstance, ComponentScene, OrthographicClip,
    ScriptFile, ScriptMovement, ThirdPersonFollowView, TransformCameraPose, TransformLens,
    TransformOrthographic,
};
use rot_scene::{BehaviorBinding, BindingTarget, PlayerAnchor, PlayerView};
use std::collections::BTreeMap;

/// Half the box: 10 across, 10 up, 20 deep, around the origin.
const HALF: DVec3 = DVec3::new(10.0, 10.0, 20.0);

fn confine() -> Option<Box<CameraConfine>> {
    Some(Box::new(CameraConfine {
        object: "room".into(),
        size: (HALF * 2.0).as_vec3().to_array(),
    }))
}

fn bare(scene: &mut ComponentScene, id: &str, at: [f32; 3], parent: Option<&str>) {
    let mut object = box_object(id, at, [0.5; 3], None);
    object.components.clear();
    object.parent = parent.map(str::to_owned);
    scene.objects.push(object);
}

/// A "walker" that walks out along +X to x 30 at 0.2 a tick, then back to
/// the origin, a "room" box at the origin, and a camera "eye" at `at` under
/// `parent` showing `view`. `shake` adds a shake on the tick the walker
/// turns back.
fn scene(view: CameraView, at: [f32; 3], parent: Option<&str>, shake: bool) -> ComponentScene {
    let mut scene = base_scene();
    bare(&mut scene, "room", [0.0; 3], None);
    bare(&mut scene, "walker", [0.0, 1.0, 0.0], None);
    bare(&mut scene, "eye", at, parent);
    let camera = scene.objects.last_mut().unwrap();
    camera.components.push(ComponentInstance {
        id: "eye-camera".into(),
        enabled: true,
        kind: Component::Camera {
            view,
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    });
    scene.gameplay_camera = Some("eye-camera".into());
    let shake = if shake {
        r#"if frame == 150 then h.find("eye"):component("Camera"):shake({ strength = 10, seconds = 2 }) end"#
    } else {
        ""
    };
    scene.script_files.insert(
        "walk".into(),
        ScriptFile {
            asset_id: "walk".into(),
            path: "Assets/walk.lua".into(),
            text: format!(
                r#"return {{
    on_update = function(o, props, dt, h)
        local frame = h.frame()
        local x = frame <= 150 and frame * 0.2 or math.max(0, 30 - (frame - 150) * 0.2)
        local pose = h.self.transform
        pose.translation = {{ x, 1, 0 }}
        h.self:set_transform(pose)
        {shake}
    end,
}}"#
            ),
        },
    );
    let walker = scene.objects.iter_mut().find(|o| o.id == "walker").unwrap();
    walker.components.push(ComponentInstance {
        id: "walk-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("walker".into()),
                source_id: "walk".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

fn walker(runtime: &Runtime) -> DVec3 {
    DVec3::from_array(runtime.object_translation("walker").unwrap().map(f64::from))
}

fn eye(pose: &TransformCameraPose) -> DVec3 {
    DVec3::from_array(pose.eye.map(f64::from))
}

fn inside(point: DVec3) -> bool {
    (point.abs() - HALF).max_element() <= 1e-4
}

/// The angle in degrees between the view and the line to `point`.
fn off_aim(pose: &TransformCameraPose, point: DVec3) -> f64 {
    let forward = DVec3::from_array(pose.forward.map(f64::from));
    forward.angle_between(point - eye(pose)).to_degrees()
}

/// Run 320 ticks: out, back and a while at the origin. Checks every tick
/// that the eye is inside and moved no more than the walker's 0.2 plus
/// `slack`, and returns each tick's pose.
fn walk(scene: &ComponentScene, slack: f64) -> (Vec<TransformCameraPose>, Vec<DVec3>) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut poses: Vec<TransformCameraPose> = Vec::new();
    let mut walkers = Vec::new();
    for tick in 0..320 {
        engine.step(&mut runtime).unwrap();
        walkers.push(walker(&runtime));
        let pose = runtime.camera_pose_by_id("eye-camera").unwrap().unwrap();
        assert!(inside(eye(&pose)), "tick {tick}: {:?}", pose.eye);
        if let Some(last) = poses.last() {
            let step = (eye(&pose) - eye(last)).length();
            assert!(step <= 0.2 + slack, "tick {tick} jumped {step}");
        }
        poses.push(pose);
    }
    (poses, walkers)
}

/// The walker reached x 30, well past the face at x 10.
fn pressed(poses: &[TransformCameraPose]) -> &TransformCameraPose {
    &poses[150]
}

#[test]
fn an_orthographic_follow_stops_at_the_face_and_comes_back() {
    let mut lens = TransformOrthographic::new(
        6.0,
        Some(1.5),
        OrthographicClip {
            near: 0.1,
            far: 100.0,
        },
    );
    lens.follow = Some(CameraFollow2d::new("walker".into()));
    lens.confine = confine();
    let view = CameraView::Transform(TransformLens::Orthographic(lens));
    let (poses, _) = walk(&scene(view, [0.0, 1.0, 10.0], None, false), 1e-4);
    assert!((pressed(&poses).eye[0] - 10.0).abs() < 1e-4);
    // Back with the walker at the origin.
    assert!(poses[319].eye[0].abs() < 1e-4);
    assert!((poses[319].eye[2] - 10.0).abs() < 1e-4, "its depth is kept");
}

#[test]
fn a_perspective_camera_carried_out_keeps_looking_at_its_target() {
    let mut view = CameraView::transform_perspective(50.0);
    if let CameraView::Transform(lens) = &mut view {
        *lens.look_at_mut() = Some(CameraLookAt::new("walker".into()));
    }
    *view.confine_mut() = confine();
    // Carried by the walker, 6 back and 3 up.
    let (poses, walkers) = walk(&scene(view, [0.0, 3.0, 6.0], Some("walker"), false), 1e-4);
    let held = pressed(&poses);
    assert!((held.eye[0] - 10.0).abs() < 1e-4);
    assert!(walkers[150].x > 29.0);
    assert!(off_aim(held, walkers[150]) < 0.01, "{held:?}");
    assert!((poses[319].eye[0]).abs() < 1e-4);
}

#[test]
fn a_third_person_follow_eye_stops_at_the_face_and_keeps_the_pivot_in_view() {
    let mut follow = ThirdPersonFollowView::new("walker".into());
    follow.confine = confine();
    let view = CameraView::ThirdPersonFollow(follow);
    let (poses, walkers) = walk(&scene(view, [0.0; 3], None, false), 1e-3);
    let held = pressed(&poses);
    assert!((held.eye[0] - 10.0).abs() < 1e-4, "{held:?}");
    // The pivot is 1.25 above the walker.
    let pivot = walkers[150] + DVec3::new(0.0, 1.25, 0.0);
    assert!(off_aim(held, pivot) < 0.01, "{held:?}");
    assert!((poses[319].eye[0]).abs() < 1e-3);
}

#[test]
fn an_orbit_eye_stops_at_the_face_and_keeps_the_anchor_in_view() {
    let view = CameraView::Orbit(PlayerView {
        anchor: PlayerAnchor::Follow {
            target_id: "walker".into(),
            offset: [0.0; 3],
        },
        yaw: 0.0,
        pitch: 0.3,
        distance: 8.0,
        vertical_fov_degrees: 50.0,
        confine: confine(),
    });
    let (poses, walkers) = walk(&scene(view, [0.0; 3], None, false), 1e-4);
    let held = pressed(&poses);
    assert!((held.eye[0] - 10.0).abs() < 1e-4, "{held:?}");
    assert!(off_aim(held, walkers[150]) < 0.01, "{held:?}");
    assert!((poses[319].eye[0]).abs() < 1e-4);
}

#[test]
fn shake_stays_in_the_box_and_a_snapped_camera_at_a_face_does_not_flicker() {
    let mut lens = TransformOrthographic::new(
        6.0,
        Some(1.5),
        OrthographicClip {
            near: 0.1,
            far: 100.0,
        },
    );
    lens.follow = Some(CameraFollow2d::new("walker".into()));
    lens.snap_to_pixels = true;
    lens.confine = confine();
    let view = CameraView::Transform(TransformLens::Orthographic(lens));
    let scene = scene(view, [0.0, 1.0, 10.0], None, true);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut snapped = Vec::new();
    let mut shaken_outward = false;
    for tick in 0..200 {
        engine.step(&mut runtime).unwrap();
        let frame = runtime.draw_frame();
        let drawn = frame.shaken_transform_camera().unwrap();
        assert!(inside(eye(&drawn)), "tick {tick}: {:?}", drawn.eye);
        let steady = frame.transform_camera().unwrap();
        shaken_outward |= drawn != steady;
        // Pressed against the face, walking on, before the shake.
        if (100..150).contains(&tick) {
            snapped.push(rot_scene::camera_screen::snap_to_pixels(steady, [480, 270]).eye);
        }
    }
    assert!(shaken_outward, "the shake moved the drawn view");
    assert!(
        snapped.windows(2).all(|pair| pair[0] == pair[1]),
        "{snapped:?}"
    );
    let box_matrix = DMat4::IDENTITY;
    let held = CameraConfine {
        object: "room".into(),
        size: (HALF * 2.0).as_vec3().to_array(),
    };
    assert!(held.holds(
        DVec3::from_array(snapped[0].map(f64::from)),
        box_matrix,
        0.02
    ));
}
