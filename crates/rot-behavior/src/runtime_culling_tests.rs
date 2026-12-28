use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::{BehaviorBinding, BindingTarget};
use std::collections::BTreeMap;

const WEAPON: u8 = 3;

fn settings() -> PhysicsSettings {
    let mut settings = PhysicsSettings::default();
    settings
        .set_layer_name(WEAPON, Some("Weapon".into()))
        .unwrap();
    settings
}

/// A camera hiding `hidden`, a sword on Weapon and a shield on Default.
fn scene(hidden: u32) -> ComponentScene {
    let mut scene = base_scene();
    let mut eye = box_object("eye", [0.0, 0.0, 5.0], [0.5; 3], None);
    eye.components = vec![ComponentInstance {
        id: "eye-camera".into(),
        enabled: true,
        kind: Component::Camera {
            view: CameraView::transform_perspective(60.0),
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: hidden,
        },
    }];
    scene.objects.push(eye);
    let mut sword = box_object("sword", [-1.0, 0.0, 0.0], [0.5; 3], None);
    sword.set_layer_assignment(settings().assignment(WEAPON).unwrap());
    scene.objects.push(sword);
    scene
        .objects
        .push(box_object("shield", [1.0, 0.0, 0.0], [0.5; 3], None));
    scene
}

fn with_script(mut scene: ComponentScene, text: &str) -> ComponentScene {
    scene.script_files.insert(
        "mover".into(),
        ScriptFile {
            asset_id: "mover".into(),
            path: "Assets/mover.lua".into(),
            text: text.into(),
        },
    );
    scene.objects[1].components.push(ComponentInstance {
        id: "sword-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("sword".into()),
                source_id: "mover".into(),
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

fn play(engine: &mut Engine, scene: &ComponentScene) -> Runtime {
    let session =
        crate::SceneSession::new(vec![], scene.id.clone()).with_physics_settings(settings());
    engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap()
}

/// Whether the camera's view leaves the object out in the published frame.
fn hidden(runtime: &Runtime, object: &str) -> bool {
    let frame = runtime.draw_frame();
    let culling = frame.hierarchy().unwrap().camera_culling();
    let mask = rot_scene::camera_culling::hidden_of(culling, Some("eye-camera"));
    frame
        .object_layers()
        .expect("a camera hides a layer")
        .hides(mask, object)
}

#[test]
fn culling_layers_reach_every_frame_and_follow_set_layer_on_the_next_frame() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    // No scripts: the static path keeps the layers from reset.
    let mut runtime = play(&mut engine, &scene(1 << WEAPON));
    assert!(hidden(&runtime, "sword") && !hidden(&runtime, "shield"));
    engine.step(&mut runtime).unwrap();
    assert!(hidden(&runtime, "sword") && !hidden(&runtime, "shield"));

    // A script moves the shield onto Weapon and the sword off it on the
    // second tick; the frame that tick publishes already shows it.
    let scene = with_script(
        scene(1 << WEAPON),
        r#"return {
    on_update = function(o, props, dt, host)
        if host.frame() == 2 then
            host.find("shield"):set_layer("Weapon")
            host.self:set_layer("Default")
        end
    end,
}"#,
    );
    let mut runtime = play(&mut engine, &scene);
    engine.step(&mut runtime).unwrap();
    assert!(hidden(&runtime, "sword") && !hidden(&runtime, "shield"));
    engine.step(&mut runtime).unwrap();
    assert!(!hidden(&runtime, "sword") && hidden(&runtime, "shield"));
    engine.step(&mut runtime).unwrap();
    assert!(!hidden(&runtime, "sword") && hidden(&runtime, "shield"));
}

#[test]
fn a_scene_whose_cameras_draw_every_layer_carries_no_layers() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = play(&mut engine, &scene(0));
    assert!(runtime.draw_frame().object_layers().is_none());
    assert!(runtime
        .draw_frame()
        .hierarchy()
        .unwrap()
        .camera_culling()
        .is_empty());
}
