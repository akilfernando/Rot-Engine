use super::*;
use glam::{Mat4, Quat, Vec3};
use rot_scene::component_scene::{
    AnimatorStart, Component, ComponentScene, ComponentSession, ObjectNode,
};
use rot_scene::{AnimatorLayer, AnimatorParam, AnimatorTransition};
use serde_json::{json, Value};

fn rotation(node: &str, start: f32, end: f32) -> Value {
    let quat = |degrees: f32| Quat::from_rotation_x(degrees.to_radians()).to_array();
    json!({"node": node, "property": "rotation", "interpolation": "linear",
        "times": [0.0, 1.0], "values": [quat(start), quat(end)]})
}

fn translations(node: &str, start: [f32; 3], end: [f32; 3]) -> Value {
    json!({"node": node, "property": "translation", "interpolation": "linear",
        "times": [0.0, 1.0], "values": [start, end]})
}

fn clip(tracks: Vec<Value>) -> Arc<Clip> {
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": tracks
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

fn layer_scene(
    script: Option<&str>,
    wave: (f32, f32),
    with_skin: bool,
) -> (ComponentScene, Engine) {
    let (mut scene, mut engine) = build_sm_scene(script, with_skin);
    let branch = |id: &str, parent: &str| ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: Some(parent.into()),
        transform: Transform {
            translation: if id == "wrist" { [2., 0., 0.] } else { [0.; 3] },
            ..Default::default()
        },
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: Vec::new(),
    };
    scene.objects.extend([
        branch("wrist", "arm"),
        branch("armature", "rig"),
        branch("foot-l", "rig"),
        branch("foot-r", "rig"),
    ]);
    let Component::Animator {
        binding,
        state_machine: Some(machine),
        ..
    } = &mut scene.objects[0].components[0].kind
    else {
        unreachable!();
    };
    // The actual wrist is a descendant even though its source key has no
    // common textual prefix with the branch. Armature is a separate branch.
    binding.targets.extend(
        [
            ("Rig/WristAlias", "wrist"),
            ("Rig/Armature", "armature"),
            ("Rig/FootL", "foot-l"),
            ("Rig/FootR", "foot-r"),
        ]
        .map(|(node, id)| (node.into(), id.into())),
    );
    machine.states.truncate(2);
    machine.transitions.clear();
    machine
        .parameters
        .insert("wave".into(), AnimatorParam::Float { default: 0.0 });
    machine.layers.push(AnimatorLayer {
        name: "Wave".into(),
        clip: "clip_wave".into(),
        mask_root: "Rig/Arm".into(),
        weight: 1.0,
        weight_parameter: Some("wave".into()),
        blending: Default::default(),
        reference_time: None,
    });
    let locomotion = clip(vec![
        rotation("Rig/Arm", 10.0, 10.0),
        translations("Rig/Arm", [2., 3., 4.], [2., 3., 4.]),
        translations("Rig/FootL", [-1., 0., 0.], [1., 0., 0.]),
        translations("Rig/FootR", [1., 0., 0.], [-1., 0., 0.]),
    ]);
    engine.set_clips(BTreeMap::from([
        ("clip_idle".into(), Arc::clone(&locomotion)),
        ("clip_run".into(), locomotion),
        (
            "clip_wave".into(),
            clip(vec![
                rotation("Rig/Arm", wave.0, wave.1),
                rotation("Rig/Armature", 120.0, 120.0),
                translations("Rig/WristAlias", [8., 0., 0.], [8., 0., 0.]),
                translations("Rig/FootL", [9., 0., 0.], [9., 0., 0.]),
            ]),
        ),
        (
            "clip_lower".into(),
            clip(vec![rotation("Rig/Arm", 20.0, 20.0)]),
        ),
    ]));
    (scene, engine)
}

fn pose<'a>(runtime: &'a Runtime, id: &str) -> &'a Transform {
    let index = runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap();
    &runtime.component_transforms().unwrap()[index]
}

fn angle(runtime: &Runtime, id: &str, degrees: f32) {
    let actual = pose(runtime, id).rotation[0].to_degrees();
    assert!(
        (actual - degrees).abs() < 0.02,
        "{id} is {actual}°, expected {degrees}°"
    );
}

fn set_weight(engine: &mut Engine, runtime: &mut Runtime, id: &str, value: f32) {
    engine
        .apply_live_patch(
            runtime,
            &LiveComponentPatch {
                animator_params: vec![LiveAnimatorParamPatch::SetFloat {
                    component_id: id.into(),
                    parameter: "wave".into(),
                    value,
                }],
                ..Default::default()
            },
        )
        .unwrap();
}

#[test]
fn animator_layer_overrides_only_keyed_channels_in_the_placed_mask_in_order() {
    let (mut scene, mut engine) = layer_scene(None, (70.0, 70.0), true);
    let mut base = scene.clone();
    test_machine_mut(&mut base).1.layers.clear();
    let mut base_only = engine.reset_component(&base, 0).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();

    // The base locomotion proceeds through each of the same ticks.
    for (index, (weight, degrees, wrist)) in [
        (0.0, 10.0, 2.0),
        (0.5, 40.0, 5.0),
        (1.0, 70.0, 8.0),
        (0.5, 40.0, 5.0),
        (0.5, 40.0, 5.0),
    ]
    .into_iter()
    .enumerate()
    {
        set_weight(&mut engine, &mut runtime, "rig-anim", weight);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut base_only).unwrap();
        angle(&runtime, "arm", degrees);
        angle(&runtime, "armature", 0.0);
        assert_eq!(pose(&runtime, "arm").translation, [2., 3., 4.]);
        assert_eq!(pose(&runtime, "wrist").translation[0], wrist);
        for foot in ["foot-l", "foot-r"] {
            assert_eq!(pose(&runtime, foot), pose(&base_only, foot));
        }
        let left = pose(&runtime, "foot-l").translation[0];
        let right = pose(&runtime, "foot-r").translation[0];
        if index == 0 {
            assert!(left < right);
        } else if index == 4 {
            assert!(left > right);
        }
        let joint = runtime.draw_frame().hierarchy().unwrap().skin_matrices()[0];
        let expected = Mat4::from_rotation_translation(
            Quat::from_rotation_x(degrees.to_radians()),
            Vec3::new(2., 3., 4.),
        );
        assert!(joint.abs_diff_eq(expected, 1e-5), "{joint:?}");
    }
    test_machine_mut(&mut scene).1.layers.push(AnimatorLayer {
        name: "Lower".into(),
        clip: "clip_lower".into(),
        mask_root: "Rig/Arm".into(),
        weight: 0.25,
        weight_parameter: None,
        blending: Default::default(),
        reference_time: None,
    });
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    set_weight(&mut engine, &mut runtime, "rig-anim", 0.5);
    angle(&runtime, "arm", 35.0); // (10 → 70 at 1/2) → 20 at 1/4.
    assert_eq!(pose(&runtime, "wrist").translation[0], 5.0);
}

#[test]
fn animator_layer_clock_survives_a_base_transition_and_rejected_tick() {
    let script = r#"
        return {on_update = function(_, _, _, host)
            if host.frame() == 2 then
                host.self:component("Animator"):set_float("wave", 2)
            elseif host.frame() == 3 then
                error("reject overlay step")
            end
        end}
    "#;
    let (mut scene, mut engine) = layer_scene(Some(script), (10.0, 90.0), false);
    let (speed, machine) = test_machine_mut(&mut scene);
    *speed = 2.0;
    machine.layers[0].weight = 0.75;
    machine.transitions.push(AnimatorTransition {
        from: Some("Idle".into()),
        to: "Run".into(),
        duration: 0.35,
        has_exit_time: true,
        exit_time: 0.125,
        conditions: Vec::new(),
    });
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    angle(&runtime, "arm", 10.0);
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Run");
    engine.step(&mut runtime).unwrap();
    // Both ticks advance at twice the 0.125 s quantum, even before Lua sets weight.
    angle(&runtime, "arm", 50.0);
    let before = pose(&runtime, "arm").clone();
    let joints = runtime.world_matrices().unwrap().to_vec();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("reject overlay step"), "{error:?}");
    assert_eq!(runtime.tick(), 2);
    assert_eq!(
        runtime.component_world.as_ref().unwrap().animator_states[0].layer_time,
        0.5
    );
    assert_eq!(pose(&runtime, "arm"), &before);
    assert_eq!(runtime.world_matrices().unwrap(), joints);
    let restarted = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(
        restarted.component_world.as_ref().unwrap().animator_states[0].layer_time,
        0.0
    );
    angle(&restarted, "arm", 10.0);
}

#[test]
fn animator_layer_button_restarts_its_own_clock() {
    use rot_scene::input::{ActionDefinition, ActionKind, ActionValue, ButtonState, InputKey};
    let (mut scene, mut engine) = layer_scene(None, (30.0, 70.0), false);
    scene.actions.insert(
        "start".into(),
        ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: None,
            kind: ActionKind::Button {
                keys: vec![InputKey::F],
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
        },
    );
    let Component::Animator {
        start_playback,
        state_machine,
        ..
    } = &mut scene.objects[0].components[0].kind
    else {
        unreachable!();
    };
    *start_playback = AnimatorStart::OnButtonPress {
        action_id: "start".into(),
    };
    state_machine.as_mut().unwrap().layers[0].weight_parameter = None;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    angle(&runtime, "arm", 10.0);
    let press = ActionFrame(BTreeMap::from([(
        "start".into(),
        ActionValue::Button(ButtonState {
            pressed: true,
            held: true,
            released: false,
        }),
    )]));
    engine.step_with_input(&mut runtime, &press).unwrap();
    angle(&runtime, "arm", 30.0);
    engine.step(&mut runtime).unwrap();
    angle(&runtime, "arm", 35.0);
    engine.step_with_input(&mut runtime, &press).unwrap();
    angle(&runtime, "arm", 30.0);
}

#[test]
fn animator_layer_keeps_instances_independent_after_destroying_an_earlier_rig() {
    const SCRIPT: &str = r#"return {on_update = function(_, _, _, host)
        if host.frame() == 2 then host.destroy(host.find("rig")) end
    end}"#;
    let (mut scene, mut engine) = layer_scene(Some(SCRIPT), (70.0, 70.0), false);
    let mut director = scene.objects[0].clone();
    director.id = "director".into();
    let script = director.components.remove(1);
    let Component::Script {
        mut binding,
        source_kind,
        movement,
    } = script.kind
    else {
        unreachable!();
    };
    binding.target = BindingTarget::Object("director".into());
    director.components = vec![rot_scene::component_scene::ComponentInstance {
        kind: Component::Script {
            binding,
            source_kind,
            movement,
        },
        ..script
    }];
    scene.objects[0].components.pop();
    let prefab = rot_scene::component_scene::PrefabSource::from_selection(&scene, "rig").unwrap();
    scene.objects.push(director);
    let mut session = ComponentSession::new(scene).unwrap();
    let duplicate = session.duplicate_selection(0, &["rig"]).unwrap();
    session
        .place_prefab(
            1,
            "wave-rig".into(),
            "ab".repeat(32),
            &prefab,
            "placed",
            Transform::default(),
            None,
        )
        .unwrap();
    let scene = session.scene();
    let placed = &scene.prefabs["placed"];
    let placed_animator = &placed.parts["rig"].components["rig-anim"];
    let placed_arm = &placed.parts["arm"].object;
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    set_weight(
        &mut engine,
        &mut runtime,
        &duplicate.component_ids["rig-anim"],
        0.5,
    );
    set_weight(&mut engine, &mut runtime, placed_animator, 1.0);
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        angle(&runtime, &duplicate.object_ids["arm"], 40.0);
        angle(&runtime, placed_arm, 70.0);
    }
    assert!(runtime.object_translation("rig").is_none());
    assert_eq!(runtime.animator_snapshots().len(), 2);
}

/// The Wave layer made additive, on a clip that turns the arm 10 -> 90
/// degrees about X and slides the wrist 0 -> 4 along X inside the mask, and
/// turns the armature and slides a foot outside it.
fn additive_scene(reference_time: Option<f32>) -> (ComponentScene, Engine, ComponentScene) {
    let (mut scene, mut engine) = layer_scene(None, (10.0, 90.0), false);
    let mut base = scene.clone();
    test_machine_mut(&mut base).1.layers.clear();
    let layer = &mut test_machine_mut(&mut scene).1.layers[0];
    layer.blending = rot_scene::AnimatorLayerBlending::Additive;
    layer.reference_time = reference_time;
    let locomotion = clip(vec![
        rotation("Rig/Arm", 10.0, 10.0),
        translations("Rig/Arm", [2., 3., 4.], [2., 3., 4.]),
        translations("Rig/FootL", [-1., 0., 0.], [1., 0., 0.]),
        translations("Rig/FootR", [1., 0., 0.], [-1., 0., 0.]),
    ]);
    engine.set_clips(BTreeMap::from([
        ("clip_idle".into(), Arc::clone(&locomotion)),
        ("clip_run".into(), locomotion),
        (
            "clip_wave".into(),
            clip(vec![
                rotation("Rig/Arm", 10.0, 90.0),
                rotation("Rig/Armature", 0.0, 90.0),
                translations("Rig/WristAlias", [0., 0., 0.], [4., 0., 0.]),
                translations("Rig/FootL", [0., 0., 0.], [5., 0., 0.]),
            ]),
        ),
    ]));
    (scene, engine, base)
}

fn layer_time(runtime: &Runtime) -> f32 {
    runtime.component_world.as_ref().unwrap().animator_states[0].layer_time as f32 % 1.0
}

#[test]
fn an_additive_layer_adds_its_weighted_change_inside_its_mask_only() {
    let (scene, mut engine, base) = additive_scene(None);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut base_only = engine.reset_component(&base, 0).unwrap();
    let mut checked = 0;
    for weight in [1.0, 0.5, 0.5, 0.25, 0.0, 1.0] {
        set_weight(&mut engine, &mut runtime, "rig-anim", weight);
        engine.step(&mut runtime).unwrap();
        engine.step(&mut base_only).unwrap();
        let t = layer_time(&runtime);
        // Base 10 degrees, plus the weighted turn since the first frame.
        angle(&runtime, "arm", 10.0 + weight * 80.0 * t);
        let wrist = pose(&runtime, "wrist").translation[0];
        assert!((wrist - (2.0 + weight * 4.0 * t)).abs() < 1e-5, "{wrist}");
        assert_eq!(pose(&runtime, "arm").translation, [2., 3., 4.]);
        for outside in ["armature", "foot-l", "foot-r"] {
            assert_eq!(pose(&runtime, outside), pose(&base_only, outside));
        }
        checked += usize::from(t > 0.0 && weight > 0.0);
    }
    assert!(checked >= 4);
}

#[test]
fn half_an_additive_layer_is_half_its_rotation_and_a_reference_time_moves_the_zero() {
    for (reference, offset) in [(None, 0.0), (Some(0.5), 0.5), (Some(4.0), 1.0)] {
        let (scene, mut engine, _) = additive_scene(reference);
        let mut full = engine.reset_component(&scene, 0).unwrap();
        let mut half = engine.reset_component(&scene, 0).unwrap();
        set_weight(&mut engine, &mut full, "rig-anim", 1.0);
        set_weight(&mut engine, &mut half, "rig-anim", 0.5);
        for _ in 0..3 {
            engine.step(&mut full).unwrap();
            engine.step(&mut half).unwrap();
            // A reference past the clip's end is its last frame.
            let change = 80.0 * (layer_time(&full) - offset);
            angle(&full, "arm", 10.0 + change);
            angle(&half, "arm", 10.0 + change / 2.0);
        }
    }
}

#[test]
fn an_additive_layer_of_an_unchanging_clip_changes_nothing() {
    let (mut scene, mut engine) = layer_scene(None, (70.0, 70.0), false);
    let mut base = scene.clone();
    test_machine_mut(&mut base).1.layers.clear();
    test_machine_mut(&mut scene).1.layers[0].blending = rot_scene::AnimatorLayerBlending::Additive;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut base_only = engine.reset_component(&base, 0).unwrap();
    set_weight(&mut engine, &mut runtime, "rig-anim", 1.0);
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
        engine.step(&mut base_only).unwrap();
        for id in ["arm", "wrist", "armature", "foot-l", "foot-r"] {
            let (a, b) = (pose(&runtime, id), pose(&base_only, id));
            for axis in 0..3 {
                assert!((a.rotation[axis] - b.rotation[axis]).abs() < 1e-6, "{id}");
                assert!(
                    (a.translation[axis] - b.translation[axis]).abs() < 1e-6,
                    "{id}"
                );
                assert!((a.scale[axis] - b.scale[axis]).abs() < 1e-6, "{id}");
            }
        }
    }
}
