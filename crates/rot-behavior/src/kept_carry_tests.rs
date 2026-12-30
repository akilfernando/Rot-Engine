//! Kept objects carried from scene A into scene B and back, as the editor,
//! the player and Play Checks do it: `Runtime::carry_kept_into`, then Reset
//! with `SceneSession::with_kept`.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, RigidBodyType,
};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession};

const A: &str = "a.scene.json";
const B: &str = "b.scene.json";

fn session() -> SceneSession {
    SceneSession::new(
        vec![(A.into(), "a".into()), (B.into(), "b".into())],
        A.into(),
    )
}

fn object(id: &str, parent: Option<&str>, translation: [f32; 3]) -> ObjectNode {
    let mut node = simple_object(id, parent);
    node.transform.translation = translation;
    node
}

fn light(id: &str) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Light {
            color: [1.0, 1.0, 1.0],
            intensity: 1.0,
            kind: rot_scene::LightKind::Point {
                range: 5.0,
                shadow: Default::default(),
            },
            affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
            cookie: None,
            light_shafts: false,
        },
    }
}

fn body(id: &str) -> [ComponentInstance; 2] {
    [
        ComponentInstance {
            id: format!("{id}-collider"),
            enabled: true,
            kind: Component::Collider {
                role: rot_scene::ColliderRole::Blocker,
                offset: [0.0; 3],
                shape: rot_scene::ColliderShape::Sphere { radius: 0.5 },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        },
        ComponentInstance {
            id: format!("{id}-body"),
            enabled: true,
            kind: Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 0.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        },
    ]
}

/// What the director does in its second tick, just before `load_scene("b")`.
#[derive(Clone, Copy)]
enum Before {
    Nothing,
    Release,
}

/// Scene A: a director keeps the player (with its lamp) and the cup on a
/// scaled table, pushes the player and brightens the lamp, then loads B.
fn scene_a(before: Before) -> ComponentScene {
    let mut scene = empty_component_scene("a");
    let mut player = object("player", None, [1.0, 0.0, 0.0]);
    player.components.extend(body("player"));
    scene.objects.push(player);
    let mut lamp = object("lamp", Some("player"), [0.0, 2.0, 0.0]);
    lamp.components.push(light("lamp-light"));
    scene.objects.push(lamp);
    let mut table = object("table", None, [5.0, 0.0, 0.0]);
    table.transform.scale = [2.0; 3];
    scene.objects.push(table);
    scene
        .objects
        .push(object("cup", Some("table"), [0.0, 1.0, 0.0]));
    scene.objects.push(object("rock", None, [0.0, 0.0, 3.0]));
    scene.objects.push(object("director", None, [0.0; 3]));
    attach_file_script(
        &mut scene,
        "player",
        "player-script",
        "player-file",
        "Assets/Player.lua",
        r#"return {
            properties = { speed = 3 },
            on_start = function(_, props, host)
                local g = host.globals
                g.starts = (g.starts or 0) + 1
                host.log(string.format("start %d arrived %s speed %d",
                    g.starts, tostring(host.arrived_kept), props.speed))
            end,
        }"#,
        BTreeMap::from([("speed".to_owned(), rot_scene::PropertyValue::Number(7.0))]),
    );
    let before = match before {
        Before::Nothing => "",
        Before::Release => r#"host.release(host.find("player"))"#,
    };
    attach_file_script(
        &mut scene,
        "director",
        "director-script",
        "director-file",
        "Assets/Director.lua",
        &format!(
            r#"local tick = 0
            return {{
                on_start = function(_, _, host)
                    host.keep(host.find("player"))
                    host.keep(host.find("cup"))
                end,
                on_update = function(_, _, _, host)
                    tick = tick + 1
                    if tick == 1 then
                        host.find("player"):component("RigidBody"):set_velocity({{2, 0, 0}})
                        host.find("lamp"):component("Light"):set_intensity(5)
                    elseif tick == 2 then
                        {before}
                        host.load_scene("b")
                    end
                end,
            }}"#
        ),
        BTreeMap::new(),
    );
    scene
}

/// Scene B: its own player and hat, which the kept player replaces, and a
/// ground whose script goes back to A.
fn scene_b() -> ComponentScene {
    let mut scene = empty_component_scene("b");
    scene.objects.push(object("ground", None, [0.0, -1.0, 0.0]));
    scene.objects.push(object("player", None, [9.0, 9.0, 9.0]));
    scene
        .objects
        .push(object("player-hat", Some("player"), [0.0, 1.0, 0.0]));
    attach_file_script(
        &mut scene,
        "ground",
        "ground-script",
        "ground-file",
        "Assets/Ground.lua",
        r#"return {
            on_update = function(_, _, _, host)
                host.load_scene("a")
            end,
        }"#,
        BTreeMap::new(),
    );
    scene
}

/// Take the committed load and start its destination with what was kept.
fn change(
    source: &mut Runtime,
    destination: &ComponentScene,
    file: &str,
) -> Result<(Engine, Runtime), String> {
    assert_eq!(
        source.take_scene_request(),
        Some(SceneRequest::Load(file.into()))
    );
    let mut scene = destination.clone();
    let arrival = source.carry_kept_into(&mut scene)?;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let next = engine
        .reset_component_with_session(
            &scene,
            0,
            false,
            source.scene_session_for(file.into()).with_kept(arrival),
        )
        .map_err(|error| error.message)?;
    Ok((engine, next))
}

fn ids(runtime: &Runtime) -> Vec<&str> {
    runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .map(|object| object.id.as_str())
        .collect()
}

fn node<'a>(runtime: &'a Runtime, id: &str) -> &'a ObjectNode {
    runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .find(|object| object.id == id)
        .unwrap_or_else(|| panic!("{id} is in the scene"))
}

fn velocity(runtime: &Runtime, component: &str) -> Option<([f32; 3], [f32; 3])> {
    runtime
        .component_world
        .as_ref()?
        .physics
        .as_ref()?
        .borrow()
        .component_velocities(component)
}

fn logs(runtime: &Runtime) -> Vec<&str> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.as_str())
        .collect()
}

/// A runs two ticks and asks for B.
fn run_a(before: Before) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene_a(before), 0, false, session())
        .unwrap();
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    (engine, runtime)
}

/// Everything B holds after the change, for comparing two runs.
fn fingerprint(runtime: &Runtime) -> String {
    let scene = runtime.updated_component_scene().unwrap();
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    format!(
        "{}\n{:?}\n{:?}",
        String::from_utf8(bytes).unwrap(),
        velocity(runtime, "player-body"),
        logs(runtime)
    )
}

#[test]
fn kept_parent_and_child_reach_b_with_pose_velocity_and_changed_values() {
    let (_engine, mut a) = run_a(Before::Nothing);
    let player_world = a.object_world_position("player").unwrap();
    let carried_velocity = velocity(&a, "player-body").unwrap();
    assert!(carried_velocity.0[0] > 1.9, "{carried_velocity:?}");
    let (_b_engine, b) = change(&mut a, &scene_b(), B).unwrap();

    // The kept objects replace B's player and hat; rock, table and director
    // stay in A.
    assert_eq!(ids(&b), ["ground", "player", "lamp", "cup"]);
    let player = node(&b, "player");
    assert_eq!(player.parent, None);
    for (carried, world) in player.transform.translation.iter().zip(player_world) {
        assert!((f64::from(*carried) - world).abs() < 1e-5);
    }
    assert!(player.transform.translation[0] > 1.0, "the push moved it");
    assert_eq!(node(&b, "lamp").parent.as_deref(), Some("player"));
    assert_eq!(node(&b, "lamp").transform.translation, [0.0, 2.0, 0.0]);
    // A kept child leaves its parent behind with its world pose.
    let cup = node(&b, "cup");
    assert_eq!(cup.parent, None);
    assert_eq!(cup.transform.translation, [5.0, 2.0, 0.0]);
    assert_eq!(cup.transform.scale, [2.0; 3]);
    // The Light's value as it was at the change.
    let intensity = b
        .updated_component_scene()
        .unwrap()
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::Light { intensity, .. } if component.id == "lamp-light" => Some(*intensity),
            _ => None,
        });
    assert_eq!(intensity, Some(5.0));
    assert_eq!(velocity(&b, "player-body"), Some(carried_velocity));
    // The script started again, knows it arrived, and kept its property.
    assert_eq!(logs(&b), ["start 2 arrived true speed 7"]);
    assert!(b.scene_flow.kept.marked.contains("player"));
    assert!(b.scene_flow.kept.marked.contains("cup"));
}

#[test]
fn returning_to_a_leaves_one_copy_and_a_replay_matches() {
    let run = || {
        let (_engine, mut a) = run_a(Before::Nothing);
        let (mut b_engine, mut b) = change(&mut a, &scene_b(), B).unwrap();
        let first = fingerprint(&b);
        b_engine.step(&mut b).unwrap();
        let moved = b.object_world_position("player").unwrap();
        let (_a_engine, again) = change(&mut b, &scene_a(Before::Nothing), A).unwrap();
        (first, moved, fingerprint(&again), again)
    };
    let (first, moved, back, again) = run();
    let players: Vec<_> = again
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .filter(|object| object.id == "player" || object.id == "lamp" || object.id == "cup")
        .collect();
    assert_eq!(players.len(), 3, "one player, lamp and cup");
    // The kept player, not A's authored one at x = 1.
    let player = node(&again, "player");
    assert!((f64::from(player.transform.translation[0]) - moved[0]).abs() < 1e-5);
    assert!(ids(&again).contains(&"rock") && ids(&again).contains(&"director"));
    assert_eq!(logs(&again)[0], "start 3 arrived true speed 7");

    let (first_again, _, back_again, _) = run();
    assert_eq!(first, first_again, "B matches on a replay");
    assert_eq!(back, back_again, "A matches on a replay");
}

#[test]
fn a_kept_script_keeps_its_own_source_when_b_uses_the_same_source_id() {
    // Builds name baked script files file-lua-1, file-lua-2, ... per scene.
    let (_engine, mut a) = run_a(Before::Nothing);
    let mut b = empty_component_scene("b");
    b.objects.push(object("ground", None, [0.0; 3]));
    attach_file_script(
        &mut b,
        "ground",
        "ground-script",
        "player-file",
        "Assets/Ground.lua",
        r#"return {on_start = function(_, _, host) host.log("ground") end}"#,
        BTreeMap::new(),
    );
    let mut merged = b.clone();
    a.take_scene_request();
    let arrival = a.carry_kept_into(&mut merged).unwrap();
    assert_eq!(merged.script_files["player-file"].path, "Assets/Ground.lua");
    let mut engine = Engine::new(Limits::default()).unwrap();
    let b = engine
        .reset_component_with_session(
            &merged,
            0,
            false,
            a.scene_session_for(B.into()).with_kept(arrival),
        )
        .unwrap();
    assert_eq!(logs(&b), ["ground", "start 2 arrived true speed 7"]);
}

#[test]
fn an_object_released_before_the_load_stays_behind() {
    let (_engine, mut a) = run_a(Before::Release);
    let (_b_engine, b) = change(&mut a, &scene_b(), B).unwrap();
    // B keeps its own player and hat; the cup is still kept.
    assert_eq!(ids(&b), ["ground", "player", "player-hat", "cup"]);
    assert_eq!(node(&b, "player").transform.translation, [9.0, 9.0, 9.0]);
    assert!(velocity(&b, "player-body").is_none());
}

#[test]
fn an_id_clash_refuses_the_load_naming_both_and_a_keeps_ticking() {
    let (mut engine, mut a) = run_a(Before::Nothing);
    let mut b = scene_b();
    let mut street = object("lamp", None, [3.0, 0.0, 0.0]);
    street.name = "Street Lamp".into();
    b.objects.push(street);
    let before = b.clone();
    let mut target = b.clone();
    assert_eq!(a.take_scene_request(), Some(SceneRequest::Load(B.into())));
    let error = a.carry_kept_into(&mut target).unwrap_err();
    assert!(
        error.contains("\"lamp\"") && error.contains("\"Street Lamp\""),
        "{error}"
    );
    assert_eq!(target, before, "a refusal leaves the destination alone");
    let tick = a.tick();
    engine.step(&mut a).unwrap();
    assert_eq!(a.tick(), tick + 1, "A goes on");

    // A component ID used by both is refused the same way.
    let mut b = scene_b();
    b.objects[0].components.push(light("lamp-light"));
    let error = a.carry_kept_into(&mut b).unwrap_err();
    assert!(
        error.contains("\"lamp\"") && error.contains("\"ground\""),
        "{error}"
    );
}

#[test]
fn an_outside_reference_refuses_the_load_naming_both_and_a_keeps_ticking() {
    let mut scene = scene_a(Before::Nothing);
    let player = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "player")
        .unwrap();
    let Component::Script { binding, .. } = &mut player.components[2].kind else {
        panic!("player script");
    };
    binding.properties.insert(
        "target".into(),
        rot_scene::PropertyValue::ObjectRef(Some("rock".into())),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut a = engine
        .reset_component_with_session(&scene, 0, false, session())
        .unwrap();
    engine.step(&mut a).unwrap();
    engine.step(&mut a).unwrap();
    let error = a.kept_objects().unwrap_err();
    assert!(error.contains("\"player\" refers to \"rock\""), "{error}");
    let mut target = scene_b();
    assert!(a.carry_kept_into(&mut target).is_err());
    assert_eq!(target, scene_b());
    a.refuse_scene_load(error);
    assert!(a
        .script_logs()
        .last()
        .unwrap()
        .message
        .starts_with("Scene load refused."));
    engine.step(&mut a).unwrap();
    assert_eq!(a.tick(), 3, "A goes on");
}
