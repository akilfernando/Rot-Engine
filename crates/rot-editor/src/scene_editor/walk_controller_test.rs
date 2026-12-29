use rot_behavior::{Engine, Limits, Runtime};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptSourceKind,
};
use rot_scene::input::{ActionDefinition, ActionFrame, ActionKind, ActionValue, InputKey};
use rot_scene::{
    BehaviorBinding, BindingTarget, Collider, Object, PropertyValue, Scene, Session, Transform,
};
use std::collections::BTreeMap;

const STARTER: &str = include_str!("../../assets/walk_controller.lua");

fn solid_box(id: &str, translation: [f32; 3], scale: [f32; 3]) -> Object {
    let mut object = Object::cube(id, None);
    object.transform = Transform {
        translation,
        scale,
        ..Transform::default()
    };
    object.collider = Some(Collider {
        enabled: true,
        ..Collider::default()
    });
    object
}

/// The same walk as a step a host can decide about, from its guide.
fn predicted() -> String {
    let guide = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/guide/walk-controller.md");
    let guide = std::fs::read_to_string(guide)
        .unwrap()
        .replace("\r\n", "\n");
    let (_, rest) = guide.split_once("```lua\n").unwrap();
    rest.split_once("```").unwrap().0.to_owned()
}

fn course() -> ComponentScene {
    course_with(STARTER)
}

fn course_with(script: &str) -> ComponentScene {
    let mut player = Object::cube("player", None);
    player.transform.translation = [0.0, 0.55, 0.0];
    player.transform.scale = [0.4, 1.0, 0.4];

    let mut scene = Scene::empty("walk-course");
    scene.objects = vec![
        player,
        solid_box("ground", [0.0, -0.05, 0.0], [20.0, 0.1, 20.0]),
        solid_box("left-post", [-0.9, 0.9, -1.5], [0.5, 1.8, 0.5]),
        solid_box("right-post", [0.9, 0.9, -1.5], [0.5, 1.8, 0.5]),
        solid_box("step", [0.0, 0.08, -3.0], [2.0, 0.16, 1.0]),
        solid_box("wall", [0.0, 1.0, -5.0], [4.0, 2.0, 0.5]),
    ];
    let mut scene = ComponentScene::from_legacy(&Session::new(scene).unwrap()).unwrap();
    for (id, negative, positive) in [
        ("move_x", InputKey::A, InputKey::D),
        ("move_z", InputKey::W, InputKey::S),
    ] {
        scene.actions.insert(
            id.into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Axis1d {
                    negative: vec![negative],
                    positive: vec![positive],
                    mouse: None,
                    gamepad: None,
                    sensitivity: 1.0,
                },
            },
        );
    }
    scene.objects[0].components.extend([
        ComponentInstance {
            id: "player-controller".into(),
            enabled: true,
            kind: Component::CharacterController {
                radius: 0.30,
                height: 1.0,
                offset: [0.0; 3],
                slope_limit_degrees: 45.0,
                step_height: 0.25,
                skin_width: 0.02,
                snap_to_ground: 0.2,
            },
        },
        ComponentInstance {
            id: "player-walk".into(),
            enabled: true,
            kind: Component::Script {
                source_kind: Some(ScriptSourceKind::Asset),
                movement: Default::default(),
                binding: BehaviorBinding {
                    target: BindingTarget::Object("player".into()),
                    source_id: "walk-controller".into(),
                    enabled: true,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
            },
        },
    ]);
    scene
        .bake_script_assets(BTreeMap::from([(
            "walk-controller".into(),
            ScriptFile {
                asset_id: "walk-controller".into(),
                path: "Assets/Walk Controller.lua".into(),
                text: script.into(),
            },
        )]))
        .unwrap();
    scene
}

fn input(x: f64, z: f64) -> ActionFrame {
    ActionFrame(BTreeMap::from([
        ("move_x".into(), ActionValue::Axis1d { value: x }),
        ("move_z".into(), ActionValue::Axis1d { value: z }),
    ]))
}

fn player(runtime: &Runtime) -> [f32; 3] {
    runtime.object_translation("player").unwrap()
}

fn advance(engine: &mut Engine, runtime: &mut Runtime, frame: &ActionFrame, ticks: usize) {
    for _ in 0..ticks {
        engine.step_with_input(runtime, frame).unwrap();
    }
}

#[test]
fn walk_starter_obeys_speed_and_solid_route_geometry() {
    obeys_speed_and_solid_route_geometry(course());
}

#[test]
fn the_guides_on_predict_walk_obeys_the_same_route() {
    let script = predicted();
    assert!(script.contains("on_predict"), "{script}");
    obeys_speed_and_solid_route_geometry(course_with(&script));
}

fn obeys_speed_and_solid_route_geometry(mut scene: ComponentScene) {
    let limits = Limits::default();
    let expected_distance = (20.0 * 3.0 * limits.fixed_dt) as f32;
    let mut engine = Engine::new(limits).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    advance(&mut engine, &mut runtime, &ActionFrame::default(), 30);
    let stand = player(&runtime);
    assert!(stand[0].hypot(stand[2]) < 1e-5, "{stand:?}");
    assert!((0.49..0.53).contains(&stand[1]), "{stand:?}");

    let forward = input(0.0, -1.0);
    advance(&mut engine, &mut runtime, &forward, 20);
    let straight = player(&runtime);
    assert!(
        (straight[2] + expected_distance).abs() < 0.002,
        "{straight:?}"
    );

    advance(&mut engine, &mut runtime, &forward, 17);
    let through_doorway = player(&runtime);
    assert!(through_doorway[2] < -1.8, "{through_doorway:?}");
    assert!(through_doorway[0].abs() < 0.002, "{through_doorway:?}");

    advance(&mut engine, &mut runtime, &forward, 23);
    let on_step = player(&runtime);
    assert!((-3.2..-2.8).contains(&on_step[2]), "{on_step:?}");
    assert!(
        (stand[1] + 0.13..stand[1] + 0.21).contains(&on_step[1]),
        "{on_step:?}"
    );

    advance(&mut engine, &mut runtime, &forward, 100);
    let at_wall = player(&runtime);
    assert!((-4.49..-4.38).contains(&at_wall[2]), "{at_wall:?}");
    assert!((at_wall[1] - stand[1]).abs() < 0.02, "{at_wall:?}");

    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    advance(&mut engine, &mut runtime, &ActionFrame::default(), 30);
    advance(&mut engine, &mut runtime, &input(1.0, 1.0), 20);
    let diagonal = player(&runtime);
    let expected_axis = expected_distance / 2.0_f32.sqrt();
    assert!((diagonal[0] - expected_axis).abs() < 0.002, "{diagonal:?}");
    assert!((diagonal[2] - expected_axis).abs() < 0.002, "{diagonal:?}");

    let Component::Script { binding, .. } = &mut scene.objects[0].components[2].kind else {
        panic!("expected the attached starter");
    };
    binding
        .properties
        .insert("speed".into(), PropertyValue::Number(1.5));
    let mut runtime = engine.reset_component(&scene, 1).unwrap();
    advance(&mut engine, &mut runtime, &ActionFrame::default(), 30);
    advance(&mut engine, &mut runtime, &forward, 20);
    let slower = player(&runtime);
    assert!(
        (slower[2] + expected_distance * 0.5).abs() < 0.002,
        "{slower:?}"
    );
}

#[test]
fn walk_starter_waits_for_an_enabled_controller() {
    let mut scene = course();
    scene.objects[0].components[1].enabled = false;
    let mut engine = Engine::new(Limits::default()).unwrap();
    for revision in 0..2 {
        let mut runtime = engine.reset_component(&scene, revision).unwrap();
        let start = player(&runtime);
        advance(&mut engine, &mut runtime, &input(1.0, 1.0), 2);
        assert_eq!(player(&runtime), start);
        if revision == 0 {
            scene.objects[0].components.remove(1);
        }
    }
}
