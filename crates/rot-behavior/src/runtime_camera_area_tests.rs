use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};
use rot_scene::camera_area::CameraArea;
use rot_scene::component_scene::{
    CameraSelectionReason, CameraView, Component, ComponentInstance, ComponentScene, ObjectNode,
    ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget};
use std::collections::BTreeMap;

fn node(id: &str, at: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
    let mut object = box_object(id, at, [0.5; 3], None);
    object.components = components;
    object
}

fn camera(id: &str, priority: i32) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Camera {
            view: CameraView::transform_perspective(60.0),
            priority,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    }
}

fn area(
    id: &str,
    camera: &str,
    size: [f32; 3],
    priority: i32,
    blends: [f32; 2],
) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::CameraArea(CameraArea {
            size,
            camera: Some(camera.into()),
            target: Some("player".into()),
            tag: None,
            priority,
            blend_in: blends[0],
            blend_out: blends[1],
        }),
    }
}

/// Main (priority 5) over a room (0) and an upstairs camera (0). A room box
/// spans x 8..12 and a higher-priority inner box x 10..12 inside it. The
/// player's script puts it at `xs[frame - 1]` and runs `extra` each frame.
fn scene(start: f32, xs: &[f32], extra: &str) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.extend([
        node("main", [0.0, 0.0, 10.0], vec![camera("main-camera", 5)]),
        node("room", [20.0, 0.0, 10.0], vec![camera("room-camera", 0)]),
        node(
            "upstairs",
            [20.0, 5.0, 10.0],
            vec![camera("upstairs-camera", 0)],
        ),
        node(
            "room-box",
            [10.0, 0.0, 0.0],
            vec![area("room-area", "room-camera", [4.0; 3], 0, [1.0, 2.0])],
        ),
        node(
            "inner-box",
            [11.0, 0.0, 0.0],
            vec![area(
                "inner-area",
                "upstairs-camera",
                [2.0, 4.0, 4.0],
                3,
                [0.25, 0.75],
            )],
        ),
        node("player", [start, 0.0, 0.0], Vec::new()),
    ]);
    let xs = xs.iter().map(f32::to_string).collect::<Vec<_>>().join(", ");
    scene.script_files.insert(
        "walk".into(),
        ScriptFile {
            asset_id: "walk".into(),
            path: "Assets/walk.lua".into(),
            text: format!(
                r#"local xs = {{ {xs} }}
return {{
    on_update = function(o, props, dt, h)
        local x = xs[h.frame()]
        if x then
            local pose = h.self.transform
            pose.translation[1] = x
            h.self:set_transform(pose)
        end
        {extra}
    end,
}}"#
            ),
        },
    );
    let player = scene.objects.last_mut().unwrap();
    player.components.push(ComponentInstance {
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
    });
    scene
}

fn active(runtime: &Runtime) -> (String, CameraSelectionReason) {
    let camera = runtime.draw_frame().active_camera().unwrap();
    (camera.component_id.clone(), camera.reason)
}

fn blend_seconds(runtime: &Runtime) -> Option<f64> {
    runtime
        .draw_frame()
        .camera_blend()
        .map(|blend| blend.seconds)
}

#[test]
fn entering_blends_in_overlaps_follow_priority_and_leaving_restores_the_camera_beneath() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let scene = scene(0.0, &[9.0, 11.0, 9.0, 20.0], "");
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(active(&runtime).0, "main-camera");
    assert_eq!(blend_seconds(&runtime), None);

    // In the room: its camera over Main's higher priority, with Blend In.
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        active(&runtime),
        ("room-camera".into(), CameraSelectionReason::CameraArea)
    );
    let blend = runtime.draw_frame().camera_blend().unwrap();
    assert_eq!(blend.seconds, 1.0);
    assert_eq!(blend.source_id.as_deref(), Some("main-camera"));
    assert_eq!(blend.from.eye, [0.0, 0.0, 10.0]);
    assert_eq!(blend.to.eye, [20.0, 0.0, 10.0]);
    assert_eq!(
        runtime.draw_frame().camera_pose().unwrap().eye,
        [20.0, 0.0, 10.0]
    );

    // Inside both boxes the higher priority wins, with its own Blend In.
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime).0, "upstairs-camera");
    assert_eq!(blend_seconds(&runtime), Some(0.25));

    // Back in the room alone.
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime).0, "room-camera");
    assert_eq!(blend_seconds(&runtime), Some(1.0));

    // Out of every box: the camera beneath, with the room's Blend Out.
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        active(&runtime),
        ("main-camera".into(), CameraSelectionReason::HighestPriority)
    );
    assert_eq!(blend_seconds(&runtime), Some(2.0));
    assert_eq!(
        runtime.draw_frame().camera_pose().unwrap().eye,
        [0.0, 0.0, 10.0]
    );

    // Staying out keeps the camera and the running blend.
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime).0, "main-camera");
    assert_eq!(blend_seconds(&runtime), Some(2.0));
}

#[test]
fn set_active_camera_writes_beneath_a_holding_area() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let scene = scene(
        0.0,
        &[9.0, 9.0, 20.0],
        r#"if h.frame() == 2 then
            h.set_active_camera(h.find("upstairs"):component("Camera"), { blend = 0 })
        end"#,
    );
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime).0, "room-camera");
    // The script's choice applies beneath: the room camera stays.
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime).0, "room-camera");
    // Leaving shows the script's choice, with the room's Blend Out.
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        active(&runtime),
        (
            "upstairs-camera".into(),
            CameraSelectionReason::HighestPriority
        )
    );
    assert_eq!(blend_seconds(&runtime), Some(2.0));
}

#[test]
fn starting_inside_an_area_shows_its_camera_at_once_and_runs_repeat() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let scene = scene(9.0, &[9.0, 20.0], "");
    let poses = |engine: &mut Engine| {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut seen = vec![(active(&runtime).0, blend_seconds(&runtime))];
        for _ in 0..2 {
            engine.step(&mut runtime).unwrap();
            seen.push((active(&runtime).0, blend_seconds(&runtime)));
        }
        seen
    };
    let first = poses(&mut engine);
    assert_eq!(
        first,
        [
            ("room-camera".into(), None),
            ("room-camera".into(), None),
            ("main-camera".into(), Some(2.0)),
        ]
    );
    assert_eq!(poses(&mut engine), first);
}

#[test]
fn a_scene_without_scripts_holds_its_area_from_the_first_frame() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut scene = scene(11.0, &[], "");
    scene.objects.last_mut().unwrap().components.clear();
    scene.script_files.clear();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(active(&runtime).0, "upstairs-camera");
    engine.step(&mut runtime).unwrap();
    assert_eq!(active(&runtime).0, "upstairs-camera");
    assert_eq!(blend_seconds(&runtime), None);
}
