use super::*;
use rot_scene::{BindingTarget, Group, Object};

const CLIP: &[u8] = br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
    {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[1.0,0.0,0.0],[7.0,0.0,0.0]]}]}"#;

fn fixture(looping: bool) -> (Scene, Engine) {
    let mut scene = Scene::empty("animated");
    let mut arm = Object::cube("arm", None);
    arm.transform.translation = [9., 9., 9.];
    arm.transform.scale = [2.; 3];
    scene.objects.push(arm);
    scene.hierarchy.groups.insert(
        "root".into(),
        Group {
            name: None,
            transform: Transform {
                translation: [0., 5., 0.],
                ..Transform::default()
            },
        },
    );
    scene.hierarchy.parents.insert("arm".into(), "root".into());
    scene.animations.insert(
        "root".into(),
        AnimationBinding {
            clip: "glb-clip-arm".into(),
            looping,
            targets: BTreeMap::from([("Rig/Arm".to_owned(), "arm".to_owned())]),
        },
    );
    let mut engine = Engine::new(Limits {
        fixed_dt: 0.25,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips(BTreeMap::from([(
        "glb-clip-arm".to_owned(),
        Arc::new(Clip::decode(CLIP).unwrap()),
    )]));
    (scene, engine)
}

fn arm_x(runtime: &Runtime) -> f32 {
    runtime.scene().objects[0].transform.translation[0]
}

// Unique boundary: clip time is the committed fixed tick, Reset shows time
// zero without touching authored values, and the runtime copy alone moves.
#[test]
fn clip_follows_fixed_ticks_loops_holds_and_resets() {
    let (scene, mut engine) = fixture(true);
    let authoring = Authoring::default();
    let mut runtime = engine.reset(&scene, &authoring).unwrap();
    assert_eq!(arm_x(&runtime), 1.0, "Reset shows clip time zero");
    assert_eq!(runtime.scene().objects[0].transform.scale, [2.; 3]);
    let mut seen = Vec::new();
    for _ in 0..6 {
        engine.step(&mut runtime).unwrap();
        seen.push(arm_x(&runtime));
    }
    assert_eq!(
        seen,
        [2.5, 4.0, 5.5, 1.0, 2.5, 4.0],
        "looping wraps at the duration"
    );
    assert_eq!(
        scene.objects[0].transform.translation, [9.; 3],
        "authored rest pose is untouched"
    );
    let again = engine.reset(&scene, &authoring).unwrap();
    assert_eq!((again.tick(), arm_x(&again)), (0, 1.0));

    let (held, mut engine) = fixture(false);
    let mut runtime = engine.reset(&held, &authoring).unwrap();
    for _ in 0..6 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(arm_x(&runtime), 7.0, "a held clip stays on its final pose");
}

#[test]
fn reset_refuses_missing_clips_unmapped_nodes_and_second_writers() {
    let authoring = Authoring::default();
    let (scene, mut engine) = fixture(true);
    engine.set_clips(BTreeMap::new());
    let missing = engine.reset(&scene, &authoring).unwrap_err();
    assert!(
        missing.message.contains("no accepted content"),
        "{}",
        missing.message
    );

    let (mut scene, mut engine) = fixture(true);
    let binding = scene.animations.get_mut("root").unwrap();
    binding.targets = BTreeMap::from([("Rig/Other".to_owned(), "arm".to_owned())]);
    let unmapped = engine.reset(&scene, &authoring).unwrap_err();
    assert!(
        unmapped.message.contains("does not map clip node"),
        "{}",
        unmapped.message
    );

    // A Group rotation binding may share the placement with a clip, but not
    // write a Group the clip animates.
    let (mut scene, mut engine) = fixture(true);
    scene.hierarchy.groups.insert(
        "hinge".into(),
        Group {
            name: None,
            transform: Transform::default(),
        },
    );
    scene
        .hierarchy
        .parents
        .insert("hinge".into(), "root".into());
    scene
        .animations
        .get_mut("root")
        .unwrap()
        .targets
        .insert("Rig/Hinge".into(), "hinge".into());
    let mut authoring = Authoring::default();
    authoring.sources.insert(
        "turn".into(),
        BehaviorSource {
            label: None,
            language_id: LANGUAGE_ID.into(),
            host_api_version: GROUP_ROTATION_HOST_API_VERSION,
            text: "return {update=function(rotation) return rotation end}".into(),
        },
    );
    authoring.bindings.insert(
        "writer".into(),
        BehaviorBinding {
            target: BindingTarget::Group("hinge".into()),
            source_id: "turn".into(),
            enabled: true,
            properties: BTreeMap::new(),
            state_defaults: StateFields::new(),
            commands: BTreeMap::new(),
        },
    );
    engine.reset(&scene, &authoring).unwrap();
    engine.set_clips(BTreeMap::from([(
        "glb-clip-arm".to_owned(),
        Arc::new(
            Clip::decode(
                br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
    {"node":"Rig/Hinge","property":"rotation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,0.0,1.0]]}]}"#,
            )
            .unwrap(),
        ),
    )]));
    let conflict = engine.reset(&scene, &authoring).unwrap_err();
    assert!(
        conflict
            .message
            .contains("both write the transform of hinge"),
        "{}",
        conflict.message
    );
}

#[test]
fn transform_camera_pose_commits_with_animated_parent_owner_and_rejected_step() {
    use rot_scene::component_scene::{
        CameraClip, CameraView, Component, ComponentInstance, ComponentScene,
    };
    use rot_scene::Session;

    let mut scene = Scene::empty("animated-camera");

    for (id, transform) in [
        ("rig", Transform::default()),
        ("fault", Transform::default()),
        (
            "dolly",
            Transform {
                scale: [2.; 3],
                ..Default::default()
            },
        ),
        (
            "camera",
            Transform {
                translation: [1., 0., 0.],
                ..Default::default()
            },
        ),
    ] {
        scene.hierarchy.groups.insert(
            id.into(),
            Group {
                name: None,
                transform,
            },
        );
    }
    scene.hierarchy.parents.insert("dolly".into(), "rig".into());
    scene
        .hierarchy
        .parents
        .insert("camera".into(), "dolly".into());
    scene.animations.insert(
        "rig".into(),
        AnimationBinding {
            clip: "motion".into(),
            looping: false,
            targets: BTreeMap::from([
                ("Dolly".into(), "dolly".into()),
                ("Camera".into(), "camera".into()),
            ]),
        },
    );
    let mut authored = ComponentScene::from_legacy(&Session::new(scene).unwrap()).unwrap();
    authored
        .objects
        .iter_mut()
        .find(|object| object.id == "camera")
        .unwrap()
        .components
        .push(ComponentInstance {
            id: "lens".into(),
            enabled: true,
            kind: Component::Camera {
                output: None,
                priority: 0,
                view: CameraView::transform_perspective_with_lens(
                    49.,
                    Some(1.5),
                    Some(CameraClip {
                        near: 0.35,
                        far: Some(21.),
                    }),
                ),
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        });
    authored.gameplay_camera = Some("lens".into());
    authored.sources.insert("fault".into(), BehaviorSource {
        label: None, language_id: LANGUAGE_ID.into(), host_api_version: GROUP_ROTATION_HOST_API_VERSION,
        text: "return {update=function(rotation,p,dt) if rotation[3]>0 then error('reject') end rotation[3]=dt; return rotation end}".into(),
    });
    authored
        .objects
        .iter_mut()
        .find(|object| object.id == "fault")
        .unwrap()
        .components
        .push(ComponentInstance {
            id: "fault-script".into(),
            enabled: true,
            kind: Component::Script {
                source_kind: None,
                movement: Default::default(),
                binding: BehaviorBinding {
                    target: BindingTarget::Group("fault".into()),
                    source_id: "fault".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: StateFields::new(),
                    commands: BTreeMap::new(),
                },
            },
        });
    let mut engine = Engine::new(Limits {
        fixed_dt: 0.25,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips(BTreeMap::from([(
        "motion".into(),
        Arc::new(Clip::decode(br#"{"format":"rot-clip","version":1,"duration":0.5,"tracks":[
          {"node":"Dolly","property":"translation","interpolation":"linear","times":[0.0,0.5],"values":[[3.0,0.0,0.0],[7.0,0.0,0.0]]},
          {"node":"Camera","property":"rotation","interpolation":"linear","times":[0.0,0.5],"values":[[0.0,0.0,0.0,1.0],[0.0,0.0,1.0,0.0]]}]}"#).unwrap()),
    )]));
    let mut runtime = engine.reset_component(&authored, 0).unwrap();
    let first = runtime.transform_camera().unwrap();
    assert_eq!(
        first.eye,
        [5., 0., 0.],
        "camera uses the clip's time-zero parent"
    );
    assert_eq!(first.up, [0., 1., 0.]);
    assert_eq!(first.aspect_ratio, Some(1.5));
    assert_eq!(
        first.clip,
        Some(CameraClip {
            near: 0.35,
            far: Some(21.)
        })
    );
    engine.step(&mut runtime).unwrap();
    let committed = runtime.transform_camera().unwrap();
    assert_eq!(committed.eye, [7., 0., 0.]);
    assert!(committed.up[0] < -0.999_99);
    assert_eq!(committed.forward, [0., 0., -1.]);
    let last_transforms = runtime.component_transforms().unwrap().to_vec();
    let commit = runtime.commit_revision();
    assert!(engine.step(&mut runtime).is_err());
    assert_eq!((runtime.tick(), runtime.commit_revision()), (1, commit));
    assert_eq!(
        runtime.component_transforms().unwrap(),
        last_transforms.as_slice()
    );
    assert_eq!(runtime.transform_camera(), Some(committed));
    let dolly_index = authored
        .objects
        .iter()
        .position(|object| object.id == "dolly")
        .unwrap();
    assert_eq!(authored.objects[dolly_index].transform.translation, [0.; 3]);

    // Run the same camera rig while time is frozen, then at half-speed.
    authored.sources.remove("fault");
    authored.script_files.insert(
        "clock".into(),
        rot_scene::component_scene::ScriptFile {
            asset_id: "clock".into(),
            path: "Assets/clock.lua".into(),
            text: r#"return {on_start = function(_, _, h)
                h.set_time_scale(0)
                h.start_coroutine(function()
                    h.wait_unscaled(.5)
                    h.set_time_scale(.5)
                end)
            end}"#
                .into(),
        },
    );
    let fault = authored
        .objects
        .iter_mut()
        .find(|o| o.id == "fault")
        .unwrap();
    let Component::Script { binding, .. } = &mut fault.components[0].kind else {
        unreachable!()
    };
    binding.target = BindingTarget::Object("fault".into());
    binding.source_id = "clock".into();

    let prepared = crate::PreparedComponentScene::new(Arc::new(authored), 0).unwrap();
    let mut runtime = engine
        .reset_prepared_component(&prepared, false, None)
        .unwrap();
    for _ in 0..2 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.transform_camera(), Some(first));
    }
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.transform_camera().unwrap().eye, [6., 0., 0.]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.transform_camera(), Some(committed));
}

#[test]
fn button_animators_use_independent_playback_speeds_and_source_clip_endpoints() {
    use rot_scene::{
        component_scene::{AnimatorStart, Component, ComponentScene},
        input::{ActionDefinition, ActionKind, ButtonState, InputKey},
        Session,
    };
    let (mut scene, mut engine) = fixture(false);
    let mut fast = scene.objects[0].clone();
    fast.id = "fast-arm".into();
    scene.objects.push(fast);
    scene.hierarchy.groups.insert(
        "fast-root".into(),
        Group {
            name: None,
            transform: Transform::default(),
        },
    );
    scene
        .hierarchy
        .parents
        .insert("fast-arm".into(), "fast-root".into());
    let mut binding = scene.animations["root"].clone();
    binding.looping = true;
    binding.targets.insert("Rig/Arm".into(), "fast-arm".into());
    scene.animations.insert("fast-root".into(), binding);
    let mut authored = ComponentScene::from_legacy(&Session::new(scene).unwrap()).unwrap();
    authored.actions.insert(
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
    for object in &mut authored.objects {
        for component in &mut object.components {
            if let Component::Animator {
                start_playback,
                playback_speed,
                ..
            } = &mut component.kind
            {
                *start_playback = AnimatorStart::OnButtonPress {
                    action_id: "start".into(),
                };
                *playback_speed = if object.id == "root" { 0.5 } else { 2.0 };
            }
        }
    }
    let mut runtime = engine.reset_component(&authored, 0).unwrap();
    let values = |runtime: &Runtime| {
        let x = |id| {
            let index = authored
                .objects
                .iter()
                .position(|object| object.id == id)
                .unwrap();
            runtime.component_transforms().unwrap()[index].translation[0]
        };
        [x("arm"), x("fast-arm")]
    };
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        values(&runtime),
        [1.0, 1.0],
        "neutral input keeps the reset sample"
    );
    let pressed = ActionFrame(BTreeMap::from([(
        "start".into(),
        ActionValue::Button(ButtonState {
            pressed: true,
            held: true,
            released: false,
        }),
    )]));
    engine.step_with_input(&mut runtime, &pressed).unwrap();
    assert_eq!(values(&runtime), [1.0, 1.0]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(values(&runtime), [1.75, 4.0]);
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        values(&runtime),
        [2.5, 1.0],
        "2× wraps at the source endpoint"
    );
    for _ in 0..6 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(
        values(&runtime),
        [7.0, 1.0],
        "0.5× reaches the endpoint after eight ticks"
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        values(&runtime),
        [7.0, 4.0],
        "nonlooping holds its last sample"
    );
}

#[test]
fn button_animators_wait_restart_per_placement_and_keep_the_clock_on_rejection() {
    use rot_scene::{
        component_scene::{AnimatorStart, Component, ComponentScene},
        input::{ActionDefinition, ActionKind, ButtonState, InputKey},
        Session,
    };
    let (mut scene, mut engine) = fixture(false);
    let mut other = scene.objects[0].clone();
    other.id = "other-arm".into();
    scene.objects.push(other);
    scene.hierarchy.groups.insert(
        "other-root".into(),
        Group {
            name: None,
            transform: Transform::default(),
        },
    );
    scene
        .hierarchy
        .parents
        .insert("other-arm".into(), "other-root".into());
    let mut second = scene.animations["root"].clone();
    second.targets.insert("Rig/Arm".into(), "other-arm".into());
    scene.animations.insert("other-root".into(), second);
    let mut authored = ComponentScene::from_legacy(&Session::new(scene).unwrap()).unwrap();
    for (label, action, key) in [
        ("root", "open", InputKey::F),
        ("other-root", "close", InputKey::G),
    ] {
        authored.actions.insert(
            action.into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Button {
                    keys: vec![key],
                    mouse_buttons: vec![],
                    gamepad_buttons: vec![],
                },
            },
        );
        let owner = authored
            .objects
            .iter_mut()
            .find(|object| object.id == label)
            .unwrap();
        let Component::Animator { start_playback, .. } = &mut owner.components[0].kind else {
            panic!("projected Animator");
        };
        *start_playback = AnimatorStart::OnButtonPress {
            action_id: action.into(),
        };
    }
    let mut unavailable = authored.clone();
    unavailable.actions.remove("close");
    let Err(error) = engine.reset_component(&unavailable, 0) else {
        panic!("missing action must be diagnosed");
    };
    assert!(
        error.to_string().contains("other-root") && error.to_string().contains("close"),
        "{error}"
    );

    let mut runtime = engine.reset_component(&authored, 0).unwrap();
    let position = |runtime: &Runtime, object: &str| {
        let index = authored
            .objects
            .iter()
            .position(|entry| entry.id == object)
            .unwrap();
        runtime.component_transforms().unwrap()[index].translation[0]
    };
    let input = |values: &[(&str, bool)]| {
        ActionFrame(
            values
                .iter()
                .map(|&(id, pressed)| {
                    (
                        id.to_owned(),
                        ActionValue::Button(ButtonState {
                            pressed,
                            held: true,
                            released: false,
                        }),
                    )
                })
                .collect(),
        )
    };
    let initial = runtime.draw_frame.snapshot();
    assert_eq!(position(&runtime, "arm"), 1.);
    engine.step(&mut runtime).unwrap();
    assert!(
        Arc::ptr_eq(&initial, &runtime.draw_frame.snapshot()),
        "a waiting tick publishes no newly resolved scene"
    );
    engine
        .step_with_input(&mut runtime, &input(&[("open", true)]))
        .unwrap();
    assert_eq!(position(&runtime, "arm"), 1.);
    engine
        .step_with_input(&mut runtime, &input(&[("open", false)]))
        .unwrap();
    assert_eq!(position(&runtime, "arm"), 2.5);
    assert_eq!(position(&runtime, "other-arm"), 1.);
    engine
        .step_with_input(&mut runtime, &input(&[("close", true)]))
        .unwrap();
    assert_eq!(position(&runtime, "arm"), 4.);
    assert_eq!(position(&runtime, "other-arm"), 1.);
    engine.step(&mut runtime).unwrap();
    assert_eq!(position(&runtime, "other-arm"), 2.5);
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(position(&runtime, "arm"), 7.);
    assert_eq!(position(&runtime, "other-arm"), 7.);
    engine
        .step_with_input(&mut runtime, &input(&[("open", true)]))
        .unwrap();
    assert_eq!(position(&runtime, "arm"), 1.);
    assert_eq!(position(&runtime, "other-arm"), 7.);

    // An unrelated world-invalid animation runs after the staged press.
    let mut rejected = authored.clone();
    for object in &mut rejected.objects {
        if object.id == "root" {
            object.transform.scale = [2.; 3];
            for component in &mut object.components {
                if let Component::Animator { binding, .. } = &mut component.kind {
                    binding.clip = "fault".into();
                }
            }
        } else if object.id == "arm" {
            object
                .components
                .push(rot_scene::component_scene::ComponentInstance {
                    id: "arm-light".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: [1.; 3],
                        intensity: 1.,
                        kind: rot_scene::Light::point(None).kind,
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                });
        }
    }
    Arc::make_mut(&mut engine.clips).insert("fault".into(), Arc::new(Clip::decode(br#"{"format":"rot-clip","version":1,"duration":0.25,"tracks":[
        {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,0.25],"values":[[1.0,0.0,0.0],[8000.0,0.0,0.0]]}]}"#).unwrap()));
    let mut rollback = engine.reset_component(&rejected, 0).unwrap();
    engine
        .step_with_input(&mut rollback, &input(&[("open", true)]))
        .unwrap();
    let committed = rollback.draw_frame.snapshot();
    let clock = rollback.animation_starts.clone();
    assert!(engine
        .step_with_input(&mut rollback, &input(&[("close", true)]))
        .is_err());
    assert_eq!(rollback.tick(), 1);
    assert_eq!(rollback.animation_starts, clock);
    assert!(Arc::ptr_eq(&committed, &rollback.draw_frame.snapshot()));
    engine
        .step_with_input(&mut rollback, &input(&[("open", true), ("close", true)]))
        .unwrap();
    assert_eq!(rollback.tick(), 2);
    assert_eq!(position(&rollback, "other-arm"), 1.);
}

pub(crate) fn build_sm_scene(
    lua_script: Option<&str>,
    with_skin: bool,
) -> (rot_scene::component_scene::ComponentScene, Engine) {
    use rot_scene::component_scene::{
        AnimatorStart, Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        ScriptMovement,
    };
    use rot_scene::{
        AnimatorCondition, AnimatorParam, AnimatorState, AnimatorStateMachine, AnimatorTransition,
    };

    let clip_idle = Clip::decode(
        br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,0.0,0.0],[0.0,0.0,0.0]]},
            {"node":"Rig/Arm","property":"rotation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,0.0,1.0]]}
        ]}"#,
    )
    .unwrap();
    let clip_run = Clip::decode(
        br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[4.0,0.0,0.0],[4.0,0.0,0.0]]},
            {"node":"Rig/Arm","property":"rotation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,0.70710677,0.70710677]]}
        ]}"#,
    )
    .unwrap();
    let clip_attack = Clip::decode(
        br#"{"format":"rot-clip","version":1,"duration":0.5,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,0.5],"values":[[10.0,0.0,0.0],[10.0,0.0,0.0]]}
        ]}"#,
    )
    .unwrap();
    let clip_dash = Clip::decode(
        br#"{"format":"rot-clip","version":1,"duration":0.5,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear","times":[0.0,0.5],"values":[[20.0,0.0,0.0],[20.0,0.0,0.0]]}
        ]}"#,
    )
    .unwrap();

    let mut rig_components = vec![ComponentInstance {
        id: "rig-anim".into(),
        enabled: true,
        kind: Component::Animator {
            binding: AnimationBinding {
                clip: "clip_idle".into(),
                looping: true,
                targets: BTreeMap::from([("Rig/Arm".into(), "arm".into())]),
            },
            start_playback: AnimatorStart::OnPlay {},
            playback_speed: 1.0,
            state_machine: Some(AnimatorStateMachine {
                groups: Vec::new(),
                layers: Vec::new(),
                entry_state: "Idle".into(),
                parameters: BTreeMap::from([
                    ("speed".into(), AnimatorParam::Float { default: 0.0 }),
                    ("crouching".into(), AnimatorParam::Bool { default: false }),
                    ("combo".into(), AnimatorParam::Int { default: 0 }),
                    ("attack".into(), AnimatorParam::Trigger {}),
                    ("dash".into(), AnimatorParam::Trigger {}),
                ]),
                states: vec![
                    AnimatorState {
                        name: "Idle".into(),
                        clip: "clip_idle".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    },
                    AnimatorState {
                        name: "Run".into(),
                        clip: "clip_run".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                        position: None,
                    },
                    AnimatorState {
                        name: "Attack".into(),
                        clip: "clip_attack".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: false,
                        speed: 1.0,
                        position: None,
                    },
                    AnimatorState {
                        name: "Dash".into(),
                        clip: "clip_dash".into(),
                        blend: None,
                        events: Vec::new(),
                        looping: false,
                        speed: 1.0,
                        position: None,
                    },
                ],
                transitions: vec![
                    AnimatorTransition {
                        from: Some("Idle".into()),
                        to: "Run".into(),
                        duration: 0.25,
                        has_exit_time: false,
                        exit_time: 1.0,
                        conditions: vec![
                            AnimatorCondition::FloatGreater {
                                parameter: "speed".into(),
                                value: 0.5,
                            },
                            AnimatorCondition::IsFalse {
                                parameter: "crouching".into(),
                            },
                        ],
                    },
                    AnimatorTransition {
                        from: Some("Run".into()),
                        to: "Idle".into(),
                        duration: 0.0,
                        has_exit_time: false,
                        exit_time: 1.0,
                        conditions: vec![AnimatorCondition::FloatLess {
                            parameter: "speed".into(),
                            value: 0.5,
                        }],
                    },
                    AnimatorTransition {
                        from: Some("Idle".into()),
                        to: "Attack".into(),
                        duration: 0.0,
                        has_exit_time: false,
                        exit_time: 1.0,
                        conditions: vec![
                            AnimatorCondition::Triggered {
                                parameter: "attack".into(),
                            },
                            AnimatorCondition::IntGreater {
                                parameter: "combo".into(),
                                value: 0,
                            },
                        ],
                    },
                    AnimatorTransition {
                        from: Some("Attack".into()),
                        to: "Idle".into(),
                        duration: 0.0,
                        has_exit_time: true,
                        exit_time: 1.0,
                        conditions: Vec::new(),
                    },
                    AnimatorTransition {
                        from: None,
                        to: "Dash".into(),
                        duration: 0.0,
                        has_exit_time: false,
                        exit_time: 1.0,
                        conditions: vec![AnimatorCondition::Triggered {
                            parameter: "dash".into(),
                        }],
                    },
                ],
            }),
            root_motion: None,
        },
    }];

    let mut script_files = BTreeMap::new();
    let sources = BTreeMap::new();
    if let Some(script_text) = lua_script {
        script_files.insert(
            "ctrl_script".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "asset-lua-ctrl".into(),
                path: "Assets/ctrl.lua".into(),
                text: script_text.into(),
            },
        );
        rig_components.push(ComponentInstance {
            id: "rig-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: rot_scene::BehaviorBinding {
                    source_id: "ctrl_script".into(),
                    target: BindingTarget::Object("rig".into()),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
    }

    let mut arm_components = Vec::new();
    if with_skin {
        arm_components.push(ComponentInstance {
            id: "arm-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
        arm_components.push(ComponentInstance {
            id: "arm-skin".into(),
            enabled: true,
            kind: Component::Skin {
                joints: vec!["arm".into()],
                inverse_bind_matrices: vec![glam::Mat4::IDENTITY.to_cols_array()],
            },
        });
    }

    let scene = ComponentScene {
        folders: Default::default(),
        open_parts: Vec::new(),
        id: "sm-test".into(),
        prefabs: BTreeMap::new(),
        runtime_prefabs: BTreeMap::new(),
        objects: vec![
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "rig".into(),
                name: "Rig".into(),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: rig_components,
            },
            ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "arm".into(),
                name: "Arm".into(),
                enabled: true,
                parent: Some("rig".into()),
                transform: Transform {
                    translation: [0.0, 0.0, 0.0],
                    rotation: [0.0, 0.0, 0.0],
                    scale: [1.0, 1.0, 1.0],
                },
                components: arm_components,
            },
        ],
        sources,
        script_files,
        script_modules: BTreeMap::new(),
        animation_clips: BTreeMap::new(),
        timeline_sequences: BTreeMap::new(),
        materials: BTreeMap::new(),
        hud: Default::default(),
        display: Default::default(),
        background: None,
        sky: None,
        sky_image: None,
        fog: None,
        post_process: None,
        screen_color: None,
        ambient: None,
        actions: Default::default(),
        gameplay_camera: None,
        gravity: None,
        shadow_distance: None,
        wind: None,
        baked_lighting: None,
        lightmap_texels_per_metre: None,
        physics_materials: Default::default(),
    };

    let mut engine = Engine::new(Limits {
        fixed_dt: 0.125,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips(BTreeMap::from([
        ("clip_idle".into(), Arc::new(clip_idle)),
        ("clip_run".into(), Arc::new(clip_run)),
        ("clip_attack".into(), Arc::new(clip_attack)),
        ("clip_dash".into(), Arc::new(clip_dash)),
    ]));
    (scene, engine)
}

fn test_machine_mut(
    scene: &mut rot_scene::component_scene::ComponentScene,
) -> (&mut f32, &mut rot_scene::AnimatorStateMachine) {
    let rot_scene::component_scene::Component::Animator {
        playback_speed,
        state_machine: Some(machine),
        ..
    } = &mut scene.objects[0].components[0].kind
    else {
        unreachable!();
    };
    (playback_speed, machine)
}

fn set_test_blend_motion(scene: &mut rot_scene::component_scene::ComponentScene, speed: f32) {
    use rot_scene::{AnimatorBlendChild, AnimatorBlendTree, AnimatorParam};

    let (_, machine) = test_machine_mut(scene);
    machine
        .parameters
        .insert("speed".into(), AnimatorParam::Float { default: speed });
    machine.transitions.clear();
    for (state, upper) in machine.states.iter_mut().take(2).zip([1.0, 2.0]) {
        state.clip.clear();
        state.blend = Some(AnimatorBlendTree {
            parameter: "speed".into(),
            parameter_y: None,
            children: vec![
                AnimatorBlendChild {
                    clip: "clip_idle".into(),
                    threshold: 0.0,
                    threshold_y: 0.0,
                },
                AnimatorBlendChild {
                    clip: "clip_run".into(),
                    threshold: upper,
                    threshold_y: 0.0,
                },
            ],
        });
    }
}

#[test]
fn blend_motion_clamps_to_a_child_and_updates_skinned_joint_matrices() {
    let (mut scene, mut engine) = build_sm_scene(None, true);
    set_test_blend_motion(&mut scene, -1.0);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let arm = |rt: &Runtime| {
        let transform = &rt.component_transforms().unwrap()[1];
        (transform.translation[0], transform.rotation[2])
    };
    assert_eq!(arm(&runtime), (0.0, 0.0));

    let mut patch = LiveComponentPatch::default();
    patch
        .animator_params
        .push(LiveAnimatorParamPatch::SetFloat {
            component_id: "rig-anim".into(),
            parameter: "speed".into(),
            value: 0.5,
        });
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    assert!((arm(&runtime).0 - 2.0).abs() < 1e-5);
    assert!((arm(&runtime).1 - std::f32::consts::FRAC_PI_4).abs() < 1e-5);
    let joint = runtime.draw_frame.hierarchy().unwrap().skin_matrices()[0];
    let expected = glam::Mat4::from_rotation_translation(
        glam::Quat::from_rotation_z(std::f32::consts::FRAC_PI_4),
        glam::Vec3::new(2.0, 0.0, 0.0),
    );
    assert!(joint.abs_diff_eq(expected, 1e-5), "{joint:?}");
}

#[test]
fn unequal_blend_clips_share_phase_for_300_ticks_and_during_crossfade() {
    let (mut scene, mut engine) = build_sm_scene(None, false);
    set_test_blend_motion(&mut scene, 0.5);
    let clip = |duration: f32, start: f32| {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "format": "rot-clip", "version": 1, "duration": duration,
            "tracks": [{
                "node": "Rig/Arm", "property": "translation", "interpolation": "linear",
                "times": [0.0, duration], "values": [[start, 0.0, 0.0], [start + 4.0, 0.0, 0.0]]
            }]
        }))
        .unwrap();
        Arc::new(Clip::decode(&bytes).unwrap())
    };
    let short = clip(1.0, 2.0);
    let long = clip(3.0, 10.0);
    engine.set_clips(BTreeMap::from([
        ("clip_idle".into(), Arc::clone(&short)),
        ("clip_run".into(), long),
        ("clip_attack".into(), Arc::clone(&short)),
        ("clip_dash".into(), short),
    ]));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let arm_x = |rt: &Runtime| rt.component_transforms().unwrap()[1].translation[0];
    for tick in 1..=300 {
        engine.step(&mut runtime).unwrap();
        let phase = tick as f32 / 16.0; // 0.125 seconds per tick, 2 seconds per cycle.
        assert_eq!(runtime.animator_snapshots()[0].normalized_time, phase);
        assert!(
            (arm_x(&runtime) - (6.0 + 4.0 * phase.fract())).abs() < 1e-5,
            "tick {tick}"
        );
    }

    let mut patch = LiveComponentPatch::default();
    patch
        .animator_params
        .push(LiveAnimatorParamPatch::PlayState {
            component_id: "rig-anim".into(),
            state: "Run".into(),
            crossfade: 0.25,
        });
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    assert_eq!(arm_x(&runtime), 9.0);
    engine.step(&mut runtime).unwrap();
    let target_phase = 0.125 / 1.5_f32;
    let source_x = 6.0 + 4.0 * 0.8125;
    let target_x = 4.0 + 4.0 * target_phase;
    assert!((runtime.animator_snapshots()[0].normalized_time - target_phase).abs() < 1e-6);
    assert!((arm_x(&runtime) - (source_x + target_x) * 0.5).abs() < 1e-5);
    engine.step(&mut runtime).unwrap();
    assert!(!runtime.animator_snapshots()[0].is_transitioning);
    assert!((arm_x(&runtime) - (4.0 + 8.0 * target_phase)).abs() < 1e-5);
}

fn event_marker(name: &str, time: f32, clip: Option<&str>) -> rot_scene::AnimatorEvent {
    rot_scene::AnimatorEvent {
        name: name.into(),
        time,
        clip: clip.map(str::to_owned),
    }
}

fn rig_x(runtime: &Runtime) -> f32 {
    runtime.component_transforms().unwrap()[0].translation[0]
}

#[test]
fn animation_event_callback_only_fires_once_per_loop_on_owning_active_scripts() {
    use rot_scene::component_scene::Component;
    let script = r#"
        return {on_animation_event = function(pose, _, name)
            assert(name == "Footstep")
            pose.translation[1] = pose.translation[1] + 1
        end}
    "#;
    let (mut scene, mut engine) = build_sm_scene(Some(script), false);
    let (_, machine) = test_machine_mut(&mut scene);
    machine.states[0].events = vec![event_marker("Footstep", 0.5, None)];
    let mut disabled = scene.objects[0].components[1].clone();
    disabled.id = "disabled-other".into();
    disabled.enabled = false;
    if let Component::Script { binding, .. } = &mut disabled.kind {
        binding.enabled = false;
    }
    scene.objects[0].components.push(disabled);
    let mut child = scene.objects[0].components[1].clone();
    child.id = "child-script".into();
    let mut watcher = scene.objects[1].clone();
    watcher.id = "watcher".into();
    watcher.components.clear();
    let Component::Script { binding, .. } = &mut child.kind else {
        unreachable!()
    };
    binding.target = BindingTarget::Object("watcher".into());
    watcher.components.push(child);
    scene.objects.push(watcher);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(rig_x(&runtime), 0.0);
    for tick in 1..=20 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(rig_x(&runtime), ((tick + 4) / 8) as f32, "tick {tick}");
        assert_eq!(
            runtime.component_transforms().unwrap()[2].translation[0],
            0.0
        );
    }
}

#[test]
fn animation_events_follow_dominant_clip_and_ignore_fading_source() {
    let script = r#"
        return {on_animation_event = function(pose, _, name)
            local values = {Lower = 1, Upper = 10, Any = 100, Outgoing = 1000, Incoming = 2000}
            pose.translation[1] = pose.translation[1] + values[name]
        end}
    "#;
    let (mut scene, mut engine) = build_sm_scene(Some(script), false);
    set_test_blend_motion(&mut scene, 0.5);
    let (_, machine) = test_machine_mut(&mut scene);
    machine.states[0].events = vec![
        event_marker("Lower", 0.125, Some("clip_idle")),
        event_marker("Upper", 0.125, Some("clip_run")),
        event_marker("Any", 0.125, None),
        event_marker("Outgoing", 0.25, None),
    ];
    machine.states[1].events = vec![event_marker("Incoming", 0.125, None)];
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(rig_x(&runtime), 101.0, "exact tie selects the lower child");

    let mut patch = LiveComponentPatch::default();
    patch
        .animator_params
        .push(LiveAnimatorParamPatch::PlayState {
            component_id: "rig-anim".into(),
            state: "Run".into(),
            crossfade: 0.25,
        });
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    assert_eq!(
        rig_x(&runtime),
        101.0,
        "pose preview does not advance markers"
    );
    engine.step(&mut runtime).unwrap();
    assert!(runtime.animator_snapshots()[0].is_transitioning);
    assert_eq!(rig_x(&runtime), 2101.0, "only the target state fires");

    let (_, machine) = test_machine_mut(&mut scene);
    machine.parameters.insert(
        "speed".into(),
        rot_scene::AnimatorParam::Float { default: 0.75 },
    );
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(rig_x(&runtime), 110.0, "upper child is now dominant");
}

#[test]
fn animation_events_preserve_boundary_order_across_cycles_and_hold_when_paused() {
    let script = r#"
        local names = {"Start", "Middle", "End", "Start", "Middle", "End", "Start", "Middle"}
        local count = 0
        return {
            on_animation_event = function(pose, _, name, host)
                count = count + 1
                assert(name == names[count])
                if count % 2 == 0 then
                    pose.translation[1] = pose.translation[1] + 1
                else
                    host.self:set_transform {
                        translation = {pose.translation[1], count, pose.translation[3]},
                        rotation = pose.rotation,
                        scale = pose.scale
                    }
                end
            end,
            on_update = function(pose, _, _, host)
                assert(count == #names)
                assert(pose.translation[1] == 4 and pose.translation[2] == 7)
                host.set_time_scale(0)
            end
        }
    "#;
    let (mut scene, mut engine) = build_sm_scene(Some(script), false);
    let (speed, machine) = test_machine_mut(&mut scene);
    *speed = 20.0;
    machine.states[0].events = vec![
        event_marker("Middle", 0.5, None),
        event_marker("Start", 0.0, None),
        event_marker("End", 1.0, None),
    ];
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(rig_x(&runtime), 0.0);
    engine.step(&mut runtime).unwrap();
    assert_eq!(rig_x(&runtime), 4.0);
    assert_eq!(runtime.time_scale(), 0.0);
    engine.step(&mut runtime).unwrap();
    assert_eq!(rig_x(&runtime), 4.0);
    assert_eq!(runtime.animator_snapshots()[0].normalized_time, 2.5);
}

#[test]
fn held_animation_events_fire_once_and_overflow_rejects_before_lua() {
    let script = r#"
        return {on_animation_event = function(pose)
            pose.translation[1] = pose.translation[1] + 1
        end}
    "#;
    let (mut scene, mut engine) = build_sm_scene(Some(script), false);
    let (speed, machine) = test_machine_mut(&mut scene);
    *speed = 100_000.0;
    machine.states[0].events = vec![
        event_marker("Start", 0.0, None),
        event_marker("End", 1.0, None),
    ];
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let err = engine.step(&mut runtime).unwrap_err();
    assert!(
        err.message.contains("exceeds 4096 animation events"),
        "{err:?}"
    );
    assert_eq!(runtime.tick(), 0);
    assert_eq!(rig_x(&runtime), 0.0);
    assert_eq!(runtime.animator_snapshots()[0].normalized_time, 0.0);

    let (_, machine) = test_machine_mut(&mut scene);
    machine.states[0].looping = false;
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(rig_x(&runtime), 2.0);
    engine.step(&mut runtime).unwrap();
    assert_eq!(rig_x(&runtime), 2.0);
}

#[test]
fn animation_event_errors_preserve_committed_tick_pose_and_audio() {
    use rot_scene::component_scene::Component;
    for (failure, message) in [
        (
            "error('reject this animation tick')",
            "reject this animation tick",
        ),
        ("pose.scale[1] = 0", "scale"),
    ] {
        let script = format!(
            r#"
            return {{on_animation_event = function(pose, _, name, host)
                host.play_sound("footstep")
                pose.translation[1] = pose.translation[1] + 1
                if name == "Fail" then {failure} end
            end}}
        "#
        );
        let (mut scene, mut engine) = build_sm_scene(Some(&script), false);
        let (_, machine) = test_machine_mut(&mut scene);
        machine.states[0].events = vec![
            event_marker("Good", 0.125, None),
            event_marker("Fail", 0.25, None),
        ];
        let Component::Script { binding, .. } = &mut scene.objects[0].components[1].kind else {
            unreachable!()
        };
        binding.properties.insert(
            "footstep".into(),
            rot_scene::PropertyValue::SoundRef(rot_scene::SoundRef {
                asset_id: Some("footstep-sound".into()),
                gain: 1.0,
                playback: Default::default(),
            }),
        );
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert!(runtime.audio_batch().is_none());
        engine.step(&mut runtime).unwrap();
        let committed_pose = runtime.animator_snapshots()[0].clone();
        let committed_audio = runtime.audio_batch().unwrap().clone();
        assert_eq!(committed_audio.cues.len(), 1);
        assert_eq!(rig_x(&runtime), 1.0);
        let err = engine.step(&mut runtime).unwrap_err();
        assert!(err.message.contains(message), "{err:?}");
        assert_eq!(runtime.tick(), 1);
        assert_eq!(rig_x(&runtime), 1.0);
        assert_eq!(runtime.animator_snapshots()[0], committed_pose);
        assert_eq!(runtime.audio_batch(), Some(&committed_audio));
    }
}

#[test]
fn state_machine_transitions_crossfade_exit_time_anystate_and_skinning() {
    let (scene, mut engine) = build_sm_scene(None, true);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let arm_pos = |rt: &Runtime| rt.component_transforms().unwrap()[1].translation[0];
    let arm_rot_z = |rt: &Runtime| rt.component_transforms().unwrap()[1].rotation[2];

    assert_eq!(runtime.animator_snapshots()[0].current_state, "Idle");
    assert_eq!(arm_pos(&runtime), 0.0);

    // Live patch Float parameter to trigger Idle -> Run (crossfade 0.25s, dt = 0.125s).
    let mut patch = LiveComponentPatch::default();
    patch
        .animator_params
        .push(LiveAnimatorParamPatch::SetFloat {
            component_id: "rig-anim".into(),
            parameter: "speed".into(),
            value: 1.0,
        });
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    let snap = &runtime.animator_snapshots()[0];
    assert_eq!(snap.current_state, "Run");
    assert!(snap.is_transitioning);
    assert_eq!(arm_pos(&runtime), 0.0, "alpha=0.0 at start of crossfade");

    // Step 1: elapsed = 0.125 / 0.25 -> alpha = 0.5 midpoint translation + shortest-path rotation + skin matrix.
    engine.step(&mut runtime).unwrap();
    assert!(runtime.animator_snapshots()[0].is_transitioning);
    assert!((arm_pos(&runtime) - 2.0).abs() < 1e-5);
    assert!((arm_rot_z(&runtime) - std::f32::consts::FRAC_PI_4).abs() < 1e-4);
    let mid_skin = runtime.draw_frame.hierarchy().unwrap().skin_matrices()[0];
    assert!(
        (mid_skin.w_axis.x - 2.0).abs() < 1e-4,
        "GPU skin matrix should track crossfaded translation: {:?}",
        mid_skin
    );

    // Step 2: elapsed = 0.25 -> blend finishes, full Run pose (x = 4.0, rot_z = 90 deg).
    engine.step(&mut runtime).unwrap();
    assert!(!runtime.animator_snapshots()[0].is_transitioning);
    assert!((arm_pos(&runtime) - 4.0).abs() < 1e-5);
    assert!((arm_rot_z(&runtime) - std::f32::consts::FRAC_PI_2).abs() < 1e-4);

    // Trigger AnyState -> Dash via live trigger patch, verify AnyState fires and doesn't re-trigger while in Dash.
    let mut dash_patch = LiveComponentPatch::default();
    dash_patch
        .animator_params
        .push(LiveAnimatorParamPatch::FireTrigger {
            component_id: "rig-anim".into(),
            parameter: "dash".into(),
        });
    engine.apply_live_patch(&mut runtime, &dash_patch).unwrap();
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Dash");
    assert!((arm_pos(&runtime) - 20.0).abs() < 1e-5);
    // Verify AnyState -> Dash stays idle without re-triggering self while already in Dash.
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Dash");

    // Play Attack via PlayState live patch and let has_exit_time (duration 0.5s = 4 ticks @ 0.125s) return to Idle.
    let mut play_patch = LiveComponentPatch::default();
    play_patch
        .animator_params
        .push(LiveAnimatorParamPatch::PlayState {
            component_id: "rig-anim".into(),
            state: "Attack".into(),
            crossfade: 0.0,
        });
    engine.apply_live_patch(&mut runtime, &play_patch).unwrap();
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Attack");
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(
        runtime.animator_snapshots()[0].current_state,
        "Idle",
        "exit_time = 1.0 automatically transitions Attack -> Idle"
    );
}

#[test]
fn lua_animator_handle_parameters_triggers_play_and_atomic_rollback() {
    let script = r#"
        local step = 0
        return {
            on_update = function(_transform, _props, _dt, host)
                step = step + 1
                local anim = host.self:component("Animator")
                assert(anim ~= nil)
                if step == 1 then
                    assert(anim.state == "Idle")
                    assert(anim:state_weight("Idle") == 1.0)
                    assert(anim:state_weight("Attack") == 0.0)
                    assert(anim:get_float("speed") == 0.0)
                    anim:set_int("combo", 2)
                    assert(anim:get_int("combo") == 2)
                    anim:set_trigger("attack")
                    -- Read-your-own-writes observes transition inside the same tick.
                    assert(anim.current_state == "Attack")
                    assert(anim:state_weight("Idle") == 0.0)
                    assert(anim:state_weight("Attack") == 1.0)
                elseif step == 2 then
                    -- Trigger must have been consumed automatically on transition.
                    assert(anim.state == "Attack")
                    anim:set_bool("crouching", false)
                    assert(anim:get_bool("crouching") == false)
                    anim:play("Run", 0.25)
                    assert(anim.is_transitioning == true)
                    assert(anim.state == "Run")
                    assert(anim:state_weight("Run") == 0.0)
                    assert(anim:state_weight("Attack") == 1.0)
                    anim.speed = 2.0
                    assert(anim.speed == 2.0)
                elseif step == 3 then
                    -- Verify error after mutation rolls back all animator state atomically.
                    assert(anim:state_weight("Run") == 0.5)
                    assert(anim:state_weight("Attack") == 0.5)
                    anim:play("Dash", 0.0)
                    error("abort tick")
                end
            end
        }
    "#;

    let (scene, mut engine) = build_sm_scene(Some(script), false);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();

    // Tick 1: trigger Attack immediately.
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Attack");
    assert_eq!(
        runtime.animator_snapshots()[0].params["attack"],
        RuntimeParamValue::Trigger(false),
        "consumed trigger must auto-reset"
    );
    assert!((runtime.component_transforms().unwrap()[1].translation[0] - 10.0).abs() < 1e-5);

    // Tick 2: script calls play("Run", 0.25) and sets speed = 2.0.
    engine.step(&mut runtime).unwrap();
    let snap2 = runtime.animator_snapshots()[0].clone();
    assert_eq!(snap2.current_state, "Run");
    assert!(snap2.is_transitioning);
    assert_eq!(snap2.playback_speed, 2.0);
    let x_before_fail = runtime.component_transforms().unwrap()[1].translation[0];

    // Tick 3: script errors after anim:play("Dash", 0.0); state and transforms must roll back atomically!
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("abort tick"), "{error:?}");
    assert_eq!(runtime.animator_snapshots()[0], snap2);
    assert_eq!(
        runtime.component_transforms().unwrap()[1].translation[0],
        x_before_fail
    );
}

#[path = "animator_groups_tests.rs"]
mod animator_groups_tests;

#[path = "animator_layer_tests.rs"]
mod animator_layer_tests;

#[path = "blend_2d_tests.rs"]
mod blend_2d_tests;

/// P5B-234: the snapshot names the state a cross-fade comes from and how
/// far it is, for the editor's Animator graph.
#[test]
fn state_machine_snapshot_reports_the_blend_source_and_progress() {
    let (scene, mut engine) = build_sm_scene(None, true);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let snap = &runtime.animator_snapshots()[0];
    assert_eq!(
        (snap.blend_from.as_deref(), snap.blend_progress),
        (None, 0.0)
    );
    let mut patch = LiveComponentPatch::default();
    patch
        .animator_params
        .push(LiveAnimatorParamPatch::SetFloat {
            component_id: "rig-anim".into(),
            parameter: "speed".into(),
            value: 1.0,
        });
    assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
    let snap = &runtime.animator_snapshots()[0];
    assert_eq!(snap.current_state, "Run");
    assert_eq!(
        (snap.blend_from.as_deref(), snap.blend_progress),
        (Some("Idle"), 0.0)
    );
    engine.step(&mut runtime).unwrap();
    let snap = &runtime.animator_snapshots()[0];
    assert_eq!(snap.blend_from.as_deref(), Some("Idle"));
    assert!((snap.blend_progress - 0.5).abs() < 1e-5);
    engine.step(&mut runtime).unwrap();
    let snap = &runtime.animator_snapshots()[0];
    assert_eq!(
        (snap.blend_from.as_deref(), snap.blend_progress),
        (None, 0.0)
    );
}
