use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};
use rot_scene::camera_follow_2d::{CameraFollow2d, FollowBounds};
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, OrthographicClip, ScriptFile,
    ScriptMovement, TransformLens, TransformOrthographic,
};
use rot_scene::{BehaviorBinding, BindingTarget};
use std::collections::BTreeMap;

/// An orthographic camera at z 10, 6 high at `aspect`, following "player".
fn following(follow: CameraFollow2d, aspect: Option<f32>) -> ComponentInstance {
    let mut lens = TransformOrthographic::new(
        6.0,
        aspect,
        OrthographicClip {
            near: 0.1,
            far: 100.0,
        },
    );
    lens.follow = Some(follow);
    ComponentInstance {
        id: "lens".into(),
        enabled: true,
        kind: Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    }
}

/// A camera and a player at `start` whose script runs `body` each frame,
/// with `x` and `y` set from it, and `frame` the frame number.
fn scene(camera: ComponentInstance, start: [f32; 3], body: &str) -> ComponentScene {
    let mut scene = base_scene();
    let mut holder = box_object("camera", [0.0, 0.0, 10.0], [0.5; 3], None);
    holder.components = vec![camera];
    let mut player = box_object("player", start, [0.5; 3], None);
    player.components = vec![ComponentInstance {
        id: "walk-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("player".into()),
                source_id: "walk".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    }];
    scene.objects.extend([holder, player]);
    scene.script_files.insert(
        "walk".into(),
        ScriptFile {
            asset_id: "walk".into(),
            path: "Assets/walk.lua".into(),
            text: format!(
                r#"return {{
    on_update = function(o, props, dt, h)
        local frame = h.frame()
        local x, y = nil, nil
        {body}
        if x then
            local pose = h.self.transform
            pose.translation[1] = x
            pose.translation[2] = y
            h.self:set_transform(pose)
        end
    end,
}}"#
            ),
        },
    );
    scene.gameplay_camera = Some("lens".into());
    scene
}

fn eye(runtime: &Runtime) -> [f32; 3] {
    runtime.transform_camera().expect("a gameplay camera").eye
}

#[test]
fn the_view_holds_in_the_dead_zone_and_covers_95_percent_of_a_step_in_the_damping_time() {
    let follow = CameraFollow2d {
        dead_zone: [4.0, 2.0],
        damping: [0.5, 0.25],
        ..CameraFollow2d::new("player".into())
    };
    let scene = scene(
        following(follow, Some(2.0)),
        [3.0, 0.0, 0.0],
        r#"local xs = { 3.5, 4.0, 4.9, 1.1, 3.0 }
        local ys = { 0.5, -0.9, 0.9, 0.0, 0.0 }
        x, y = xs[frame], ys[frame]
        if frame > 5 then x, y = 13.0, 3.0 end"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let dt = Limits::default().fixed_dt;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // Stopped or at the start, the view is centred on the target.
    assert_eq!(eye(&runtime), [3.0, 0.0, 10.0]);
    for frame in 1..=5 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(eye(&runtime), [3.0, 0.0, 10.0], "frame {frame}");
    }
    // The target leaves the dead zone by 8 across and 2 up.
    let share = |runtime: &Runtime| {
        let eye = eye(runtime);
        (f64::from(eye[0] - 3.0) / 8.0, f64::from(eye[1]) / 2.0)
    };
    let across = (0.5 / dt).round() as u32;
    let up = (0.25 / dt).round() as u32;
    for tick in 1..=across {
        engine.step(&mut runtime).unwrap();
        let (x, y) = share(&runtime);
        if tick + 1 == up {
            assert!(y < 0.95, "up {y} at tick {tick}");
        }
        if tick == up {
            assert!((y - 0.9502).abs() < 1e-3, "up {y} at tick {tick}");
        }
        if tick + 1 == across {
            assert!(x < 0.95, "across {x} at tick {tick}");
        }
    }
    let (x, _) = share(&runtime);
    assert!((x - 0.9502).abs() < 1e-3, "across {x}");
    assert_eq!(eye(&runtime)[2], 10.0);
}

/// Walks from x -20 to 40 at 30 units a second and jumps to y 9 halfway.
const WALK: &str = r#"x = -20.0 + 0.5 * frame
        if x > 40.0 then x = 40.0 end
        y = 0.0
        if frame > 60 then y = 9.0 end"#;

fn walk(aspect: Option<f32>) -> (Vec<[f32; 3]>, Runtime) {
    let follow = CameraFollow2d {
        dead_zone: [1.0, 1.0],
        damping: [0.2, 0.2],
        look_ahead: 0.25,
        bounds: Some(FollowBounds {
            min: [-10.0, -5.0],
            max: [30.0, 5.0],
        }),
        ..CameraFollow2d::new("player".into())
    };
    let scene = scene(following(follow, aspect), [-20.0, 0.0, 0.0], WALK);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut eyes = vec![eye(&runtime)];
    for _ in 0..180 {
        engine.step(&mut runtime).unwrap();
        eyes.push(eye(&runtime));
    }
    (eyes, runtime)
}

#[test]
fn bounds_keep_the_view_inside_the_level_look_ahead_leads_and_two_runs_match() {
    // 6 high at 2:1 is 12 by 6, so the centre stays within x -4..24, y -2..2.
    let (eyes, runtime) = walk(Some(2.0));
    assert_eq!(eyes[0], [-4.0, 0.0, 10.0]);
    for (tick, eye) in eyes.iter().enumerate() {
        assert!(
            (-4.0..=24.0).contains(&eye[0]) && (-2.0..=2.0).contains(&eye[1]),
            "tick {tick}: {eye:?}"
        );
    }
    // Mid-walk the view leads the target by up to 7.5 (30 a second for a
    // quarter second), less the dead zone and damping lag.
    let target = -20.0 + 0.5 * 40.0;
    assert!(eyes[40][0] > target, "{:?}", eyes[40]);
    assert_eq!(*eyes.last().unwrap(), [24.0, 2.0, 10.0]);
    // A stopped view of the settled frame, centred on the target at once,
    // agrees with Play's.
    let world = runtime.component_world.as_ref().unwrap();
    let stopped = world
        .draw_plan
        .camera_pose(
            "lens",
            &world.world_matrices,
            &world.world_rotations,
            &world.visual_overrides,
        )
        .unwrap()
        .unwrap();
    assert_eq!(stopped.eye, [24.0, 2.0, 10.0]);
    assert_eq!(walk(Some(2.0)).0, eyes);
}

#[test]
fn under_viewport_adaptive_bounds_hold_the_centre_only() {
    let (eyes, _) = walk(None);
    assert_eq!(eyes[0], [-10.0, 0.0, 10.0]);
    for (tick, eye) in eyes.iter().enumerate() {
        assert!(
            (-10.0..=30.0).contains(&eye[0]) && (-5.0..=5.0).contains(&eye[1]),
            "tick {tick}: {eye:?}"
        );
    }
    assert_eq!(*eyes.last().unwrap(), [30.0, 5.0, 10.0]);
}

#[test]
fn a_destroyed_target_leaves_the_view_where_it_was() {
    let follow = CameraFollow2d {
        damping: [0.3, 0.3],
        ..CameraFollow2d::new("player".into())
    };
    let mut scene = scene(
        following(follow, Some(2.0)),
        [0.0, 0.0, 0.0],
        r#"x, y = 0.2 * frame, 0.0
        if frame == 20 then h.destroy(h.self) end"#,
    );
    scene.gameplay_camera = Some("lens".into());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut last = None;
    for tick in 1..=40 {
        engine.step(&mut runtime).unwrap();
        if runtime.object_translation("player").is_some() {
            last = Some(eye(&runtime));
        } else {
            assert!(tick >= 20);
            assert_eq!(Some(eye(&runtime)), last, "tick {tick}");
        }
    }
    assert!(runtime.object_translation("player").is_none());
    let world = runtime.component_world.as_ref().unwrap();
    let camera = world
        .scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find(|component| component.id == "lens")
        .unwrap();
    let Component::Camera { view, .. } = &camera.kind else {
        unreachable!()
    };
    assert_eq!(view.follow_2d_target(), None);
    // The camera did move before the target went.
    assert!(last.unwrap()[0] > 1.0);
}

#[test]
fn a_missing_target_or_look_at_beside_follow_is_refused_when_the_scene_loads() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut missing = following(CameraFollow2d::new("nobody".into()), Some(2.0));
    let error = engine
        .reset_component(&scene(missing.clone(), [0.0; 3], ""), 0)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Camera lens Follow target nobody is missing."),
        "{error}"
    );
    let Component::Camera {
        view: CameraView::Transform(TransformLens::Orthographic(lens)),
        ..
    } = &mut missing.kind
    else {
        unreachable!()
    };
    lens.follow = Some(CameraFollow2d::new("player".into()));
    lens.look_at = Some(rot_scene::component_scene::CameraLookAt::new(
        "player".into(),
    ));
    let error = engine
        .reset_component(&scene(missing, [0.0; 3], ""), 0)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Camera lens has Look At and Follow; choose one."),
        "{error}"
    );
}
