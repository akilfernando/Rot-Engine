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

/// A lamp whose light affects `layers`, beside the sword on Weapon.
fn lit_scene(layers: u32) -> ComponentScene {
    let mut scene = scene(0);
    let light = rot_scene::Light::point(None);
    let mut lamp = box_object("lamp", [0.0, 3.0, 0.0], [0.5; 3], None);
    lamp.components = vec![ComponentInstance {
        id: "bulb".into(),
        enabled: true,
        kind: Component::Light {
            color: light.color,
            intensity: light.intensity,
            kind: light.kind,
            affects_layers: layers,
            cookie: None,
            light_shafts: false,
        },
    }];
    scene.objects.push(lamp);
    scene
}

/// The layers the drawn light affects, and the sword's layer when the frame
/// carries layers.
fn lit(runtime: &Runtime) -> (u32, Option<u8>) {
    let frame = runtime.draw_frame();
    let light = frame.hierarchy().unwrap().lighting().light("bulb").unwrap();
    (
        light.affects_layers,
        frame.object_layers().map(|layers| layers.layer_of("sword")),
    )
}

#[test]
fn affects_layers_reaches_every_frame_with_the_objects_layers() {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let every = rot_scene::AFFECTS_ALL_LAYERS;
    let runtime = play(&mut engine, &lit_scene(every));
    assert_eq!(lit(&runtime), (every, None), "nothing to resolve");
    let mut runtime = play(&mut engine, &lit_scene(!(1 << WEAPON)));
    assert_eq!(lit(&runtime), (!(1 << WEAPON), Some(WEAPON)));
    engine.step(&mut runtime).unwrap();
    assert_eq!(lit(&runtime), (!(1 << WEAPON), Some(WEAPON)));
}

#[test]
fn a_script_turns_a_lamps_light_shafts_on_and_off() {
    let scene = with_script(
        lit_scene(rot_scene::AFFECTS_ALL_LAYERS),
        r#"return {
    on_update = function(o, props, dt, host)
        local light = host.find("lamp"):component("Light")
        local tick = host.frame()
        if tick == 1 then
            assert(light.light_shafts == false)
            light:set_light_shafts(true)
        elseif tick == 2 then
            assert(light.light_shafts == true)
        elseif tick == 3 then
            light:set_light_shafts(false)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = play(&mut engine, &scene);
    let shows = |runtime: &Runtime| {
        let frame = runtime.draw_frame();
        let lighting = frame.hierarchy().unwrap().lighting();
        lighting.light("bulb").unwrap().light_shafts
    };
    assert!(!shows(&runtime));
    for expected in [true, true, false] {
        engine.step(&mut runtime).unwrap();
        assert_eq!(shows(&runtime), expected);
    }
}

#[test]
fn a_script_sets_affects_layers_by_name_or_mask_and_reads_them_back() {
    let scene = with_script(
        lit_scene(rot_scene::AFFECTS_ALL_LAYERS),
        r#"return {
    on_update = function(o, props, dt, host)
        local light = host.find("lamp"):component("Light")
        local tick = host.frame()
        if tick == 1 then
            assert(light.affects_layers == 4294967295)
            light:set_affects_layers({"Default"})
        elseif tick == 2 then
            assert(light.affects_layers == host.layer_mask({"Default"}))
            light:set_affects_layers(host.layer_mask({"Weapon"}))
        elseif tick == 3 then
            light:set_affects_layers({})
        elseif tick == 4 then
            for _, bad in ipairs({"Default", -1, 4294967296, 1.5, true}) do
                assert(not pcall(light.set_affects_layers, light, bad))
            end
            assert(not pcall(light.set_affects_layers, light, {"Nowhere"}))
            assert(not pcall(light.set_affects_layers, light))
            assert(light.affects_layers == 0)
            light:set_affects_layers(4294967295)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = play(&mut engine, &scene);
    let every = rot_scene::AFFECTS_ALL_LAYERS;
    assert_eq!(lit(&runtime), (every, None));
    for expected in [
        (1, Some(WEAPON)),
        (1 << WEAPON, Some(WEAPON)),
        (0, Some(WEAPON)),
        (every, None),
    ] {
        engine.step(&mut runtime).unwrap();
        assert_eq!(lit(&runtime), expected);
    }
    // The scene the editor reads back from Play carries the script's value.
    let mut runtime = play(&mut engine, &scene);
    engine.step(&mut runtime).unwrap();
    let live = runtime.updated_component_scene().unwrap();
    assert!(live
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .any(|component| matches!(
            component.kind,
            Component::Light {
                affects_layers: 1,
                cookie: None,
                light_shafts: false,
                ..
            }
        )));
}

#[test]
fn an_object_a_script_moves_to_another_layer_is_lit_by_its_new_layer() {
    // No camera hides a layer; only the lamp leaves Weapon out.
    let scene = with_script(
        lit_scene(!(1 << WEAPON)),
        r#"return {
    on_update = function(o, props, dt, host)
        if host.frame() == 2 then
            host.find("shield"):set_layer("Weapon")
            host.self:set_layer("Default")
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = play(&mut engine, &scene);
    let layers = |runtime: &Runtime| {
        let layers = runtime.draw_frame().object_layers().unwrap();
        ["sword", "shield"].map(|object| layers.layer_of(object))
    };
    engine.step(&mut runtime).unwrap();
    assert_eq!(layers(&runtime), [WEAPON, 0]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(layers(&runtime), [0, WEAPON]);
}

#[test]
fn a_light_added_in_play_keeps_the_layers_it_affects() {
    let scene = with_script(
        lit_scene(rot_scene::AFFECTS_ALL_LAYERS),
        r#"local light
return {
    on_update = function(o, props, dt, host)
        local tick = host.frame()
        if tick == 1 then
            light = host.find("sword"):add_component("Light", {
                affects_layers = host.layer_mask({"Weapon"}),
            })
        elseif tick == 2 then
            assert(light.affects_layers == host.layer_mask({"Weapon"}))
            light:set_affects_layers({"Default"})
        elseif tick == 3 then
            assert(light.affects_layers == host.layer_mask({"Default"}))
            light:remove()
        elseif tick == 4 then
            assert(not pcall(function() return light.affects_layers end))
            assert(not pcall(light.set_affects_layers, light, {"Default"}))
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = play(&mut engine, &scene);
    let mut seen = Vec::new();
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
        let frame = runtime.draw_frame();
        let lighting = frame.hierarchy().unwrap().lighting();
        seen.push(lighting.light("rot-added-1").map(|l| l.affects_layers));
    }
    assert_eq!(seen, [Some(1 << WEAPON), Some(1), None, None]);
}
