//! Two Bone IK's Stick to Ground in Play: each foot lands on the collider
//! under it, higher or lower than the animated ground, tilted on a ramp;
//! a lifted foot, ground out of reach and a scene without physics leave the
//! animation; the hips go down by the larger drop; and the ray passes
//! through the character's own colliders.
use super::*;
use glam::{DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

fn object(id: &str, parent: Option<&str>, translation: [f64; 3], components: Value) -> Value {
    json!({"id": id, "name": id, "enabled": true, "parent": parent,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components})
}

/// The animated foot's height above the walker's origin.
const FOOT: f64 = 0.14;

/// A box collider whose top is at `top` under the foot on `side` (1 left,
/// -1 right), turned `tilt` radians about X through the point under it.
fn ground(id: &str, side: f64, top: f64, tilt: f64) -> Value {
    let normal = DVec3::new(0.0, tilt.cos(), tilt.sin());
    let centre = DVec3::new(0.26 * side, top, 0.0) - normal * 0.5;
    json!({"id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": centre.to_array(), "rotation": [tilt, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": [{"id": format!("{id}-collider"), "enabled": true, "type": "collider",
            "role": "blocker", "offset": [0.0, 0.0, 0.0],
            "shape": {"type": "box", "half_extents": [0.24, 0.5, 1.0]}}]})
}

/// walker > hips (0.9 up) > two bent legs, feet 0.14 above the walker's
/// origin at x = +-0.1; each foot has a Two Bone IK with `ik` merged in.
fn scene(ik: Value, walker: Value, extra: Vec<Value>) -> ComponentScene {
    let foot = |side: &str| {
        let mut component = json!({"id": format!("foot-{side}-ik"), "enabled": true,
            "type": "two_bone_ik"});
        for (key, value) in ik.as_object().unwrap() {
            component[key] = value.clone();
        }
        json!([component])
    };
    let mut objects = vec![
        object("walker", None, [0.0; 3], walker),
        object("hips", Some("walker"), [0.0, 0.9, 0.0], json!([])),
    ];
    for (side, x) in [("l", 0.1), ("r", -0.1)] {
        objects.push(object(
            &format!("thigh-{side}"),
            Some("hips"),
            [x, 0.0, 0.0],
            json!([]),
        ));
        objects.push(object(
            &format!("shin-{side}"),
            Some(&format!("thigh-{side}")),
            [0.0, -0.38, 0.12],
            json!([]),
        ));
        objects.push(object(
            &format!("foot-{side}"),
            Some(&format!("shin-{side}")),
            [0.0, -0.38, -0.12],
            foot(side),
        ));
    }
    objects.extend(extra);
    let file = json!({"format": "rot-scene", "format_version": 23,
        "scene": {"id": "stick-to-ground", "objects": objects}});
    ComponentScene::read_json(serde_json::to_vec(&file).unwrap().as_slice()).unwrap()
}

fn planted(extra: Value) -> Value {
    let mut ik = json!({"stick_to_ground": {}});
    for (key, value) in extra.as_object().unwrap() {
        if key == "match_rotation" {
            ik[key] = value.clone();
        } else {
            ik["stick_to_ground"][key] = value.clone();
        }
    }
    ik
}

fn index(runtime: &Runtime, id: &str) -> usize {
    runtime
        .component_scene()
        .unwrap()
        .objects
        .iter()
        .position(|object| object.id == id)
        .unwrap()
}

fn world(runtime: &Runtime, id: &str) -> (DVec3, DQuat) {
    let world = runtime.component_world.as_ref().unwrap();
    let row = index(runtime, id);
    let (matrix, rotation) =
        super::two_bone_ik::staged_world(&world.local_transforms, &world.hierarchy.parents, row);
    let committed = world.world_matrices[row].w_axis.truncate();
    assert!((committed - matrix.w_axis.truncate()).length() < 1e-9);
    (matrix.w_axis.truncate(), rotation)
}

fn run(scene: &ComponentScene, ticks: usize) -> Runtime {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
    }
    runtime
}

fn bones(runtime: &Runtime) -> Vec<Transform> {
    [
        "hips", "thigh-l", "shin-l", "foot-l", "thigh-r", "shin-r", "foot-r",
    ]
    .iter()
    .map(|id| runtime.component_transforms().unwrap()[index(runtime, id)].clone())
    .collect()
}

/// The same scene without Two Bone IK: the animated pose.
fn animated(scene: &ComponentScene) -> Vec<Transform> {
    let mut plain = scene.clone();
    for object in &mut plain.objects {
        object
            .components
            .retain(|component| !matches!(component.kind, Component::TwoBoneIk(_)));
    }
    bones(&run(&plain, 3))
}

fn foot_height(runtime: &Runtime, side: &str) -> f64 {
    world(runtime, &format!("foot-{side}")).0.y
}

#[test]
fn a_foot_lands_on_ground_higher_and_lower_than_the_animated_ground() {
    for (left, right) in [(0.15, 0.0), (-0.03, 0.12), (0.0, -0.02)] {
        let scene = scene(
            planted(json!({})),
            json!([]),
            vec![
                ground("left", 1.0, left, 0.0),
                ground("right", -1.0, right, 0.0),
            ],
        );
        let runtime = run(&scene, 3);
        for (side, top) in [("l", left), ("r", right)] {
            let height = foot_height(&runtime, side);
            assert!(
                (height - (FOOT + top)).abs() < 1e-4,
                "{side} on {top}: {height}"
            );
            // Straight up or down from the animated foot.
            let at = world(&runtime, &format!("foot-{side}")).0;
            let x = if side == "l" { 0.1 } else { -0.1 };
            assert!((at.x - x).abs() < 1e-4 && at.z.abs() < 1e-4, "{at}");
        }
    }
}

#[test]
fn with_match_rotation_a_foot_tilts_to_a_ramp() {
    for tilt in [0.25_f64, -0.2] {
        let scene = scene(
            planted(json!({"match_rotation": true})),
            json!([]),
            vec![
                ground("ramp", 1.0, 0.0, tilt),
                ground("flat", -1.0, 0.0, 0.0),
            ],
        );
        let runtime = run(&scene, 3);
        let normal = DVec3::new(0.0, tilt.cos(), tilt.sin());
        let up = world(&runtime, "foot-l").1 * DVec3::Y;
        assert!(up.angle_between(normal) < 1e-4, "{tilt}: {up}");
        assert!((foot_height(&runtime, "l") - FOOT).abs() < 1e-4);
        let flat = world(&runtime, "foot-r").1 * DVec3::Y;
        assert!(flat.angle_between(DVec3::Y) < 1e-4, "{flat}");
    }
    // Without Match Rotation the foot keeps its animated turn.
    let scene = scene(
        planted(json!({})),
        json!([]),
        vec![
            ground("ramp", 1.0, 0.0, 0.25),
            ground("flat", -1.0, 0.0, 0.0),
        ],
    );
    let runtime = run(&scene, 3);
    let up = world(&runtime, "foot-l").1 * DVec3::Y;
    let shin = world(&runtime, "shin-l").1 * DVec3::Y;
    assert!(up.angle_between(shin) < 1e-6);
}

#[test]
fn a_lifted_foot_ground_out_of_reach_and_no_physics_leave_the_animation() {
    let steps = vec![
        ground("left", 1.0, 0.2, 0.0),
        ground("right", -1.0, 0.2, 0.0),
    ];
    let cases = [
        // The animation holds the foot 0.14 up, above Lifted Above.
        (
            "lifted",
            planted(json!({"lifted_above": 0.1})),
            steps.clone(),
        ),
        // Ground 0.2 up with a reach of 0.1.
        (
            "out of reach",
            planted(json!({"reach_up": 0.1})),
            steps.clone(),
        ),
        (
            "too far down",
            planted(json!({"reach_down": 0.2})),
            vec![
                ground("left", 1.0, -0.3, 0.0),
                ground("right", -1.0, -0.3, 0.0),
            ],
        ),
        ("no physics", planted(json!({})), Vec::new()),
    ];
    for (what, ik, extra) in cases {
        let scene = scene(ik, json!([]), extra);
        let runtime = run(&scene, 3);
        assert_eq!(bones(&runtime), animated(&scene), "{what}");
    }
}

#[test]
fn the_hips_go_down_by_the_larger_drop_so_both_feet_reach() {
    let hips = json!({"hips": "hips"});
    let level = scene(
        planted(hips.clone()),
        json!([]),
        vec![
            ground("left", 1.0, -0.1, 0.0),
            ground("right", -1.0, -0.25, 0.0),
        ],
    );
    let runtime = run(&level, 3);
    assert!((world(&runtime, "hips").0.y - (0.9 - 0.25)).abs() < 1e-5);
    assert!((foot_height(&runtime, "l") - (FOOT - 0.1)).abs() < 1e-4);
    assert!((foot_height(&runtime, "r") - (FOOT - 0.25)).abs() < 1e-4);
    // Without the hips the lower foot stops where the leg runs out.
    let mut short = planted(json!({}));
    short["stick_to_ground"]["reach_down"] = json!(0.5);
    let reaching = scene_without_hips(short);
    let runtime = run(&reaching, 3);
    assert!(foot_height(&runtime, "r") > FOOT - 0.25 + 0.1);

    // Only the left foot finds ground: the hips go down by its drop and the
    // right foot goes down with them, keeping its animated leg.
    let one = scene(
        planted(hips),
        json!([]),
        vec![ground("left", 1.0, -0.1, 0.0)],
    );
    let runtime = run(&one, 3);
    assert!((world(&runtime, "hips").0.y - 0.8).abs() < 1e-5);
    assert!((foot_height(&runtime, "l") - (FOOT - 0.1)).abs() < 1e-4);
    assert!((foot_height(&runtime, "r") - (FOOT - 0.1)).abs() < 1e-5);
    let animated = animated(&one);
    assert_eq!(bones(&runtime)[4..], animated[4..]);

    // Still hips keep the same bits tick after tick; they never sink further.
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&one, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let first = bones(&runtime);
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
        assert_eq!(bones(&runtime), first);
    }
}

fn scene_without_hips(ik: Value) -> ComponentScene {
    scene(
        ik,
        json!([]),
        vec![
            ground("left", 1.0, -0.1, 0.0),
            ground("right", -1.0, -0.25, 0.0),
        ],
    )
}

#[test]
fn the_ray_passes_through_the_characters_own_colliders() {
    let steps = || {
        vec![
            ground("left", 1.0, 0.15, 0.0),
            ground("right", -1.0, 0.0, 0.0),
        ]
    };
    // A box round the feet on the walker and a hit box on a shin.
    let body = json!([{"id": "walker-box", "enabled": true, "type": "collider",
        "role": "blocker", "offset": [0.0, 0.5, 0.0],
        "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}}]);
    let mut own = scene(planted(json!({})), body, steps());
    let shin = own
        .objects
        .iter_mut()
        .find(|object| object.id == "shin-l")
        .unwrap();
    shin.components.push(
        serde_json::from_value(
            json!({"id": "shin-box", "enabled": true, "type": "collider",
            "role": "blocker", "offset": [0.0, -0.3, 0.0],
            "shape": {"type": "box", "half_extents": [0.1, 0.2, 0.1]}}),
        )
        .unwrap(),
    );
    // A Character Controller's capsule, on a walker above the model.
    let controller = json!([{"id": "walker-cc", "enabled": true, "type": "character_controller",
        "radius": 0.3, "height": 1.8, "offset": [0.0, 0.9, 0.0], "slope_limit_degrees": 45.0,
        "step_height": 0.3, "skin_width": 0.02, "snap_to_ground": 0.0}]);
    let capsule = scene(planted(json!({})), controller, steps());
    for (what, scene) in [("box and hit box", own), ("capsule", capsule)] {
        let runtime = run(&scene, 1);
        assert!(
            (foot_height(&runtime, "l") - (FOOT + 0.15)).abs() < 1e-4,
            "{what}: {}",
            foot_height(&runtime, "l")
        );
        assert!((foot_height(&runtime, "r") - FOOT).abs() < 1e-4, "{what}");
    }
}

#[test]
fn scripts_cannot_move_the_hips_a_foot_lowers() {
    let mut scene = scene(
        planted(json!({"hips": "hips"})),
        json!([]),
        vec![ground("left", 1.0, -0.1, 0.0)],
    );
    scene = super::look_at_tests::with_script(
        scene,
        "walker",
        r#"return { on_update = function(_, _, _, host)
            host.find("hips"):set_transform({translation={0,1,0},rotation={0,0,0},scale={1,1,1}})
        end }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(error.message.contains("lowers these hips"), "{error:?}");
}

/// The ball's script: a loop in front of the walker, moved only by the
/// game that owns it once a session runs.
const BALL: &str = r#"local t = 0
return { on_update = function(transform, _, dt, host)
    if host.net.status() ~= "offline" and not host.net.is_owner(host.self) then return end
    t = t + dt
    transform.translation = {1.5 * math.sin(t * 2.0), 1.6 + 0.3 * math.sin(t * 3.0), 1.0}
    host.self:set_transform(transform)
end }"#;

/// A walker with both feet on Stick to Ground over a step and a ramp,
/// lowered hips, and a neck and head turning toward a moving ball.
fn both() -> ComponentScene {
    let mut scene = scene(
        planted(json!({"hips": "hips", "match_rotation": true})),
        json!([]),
        vec![
            ground("left", 1.0, 0.1, 0.0),
            ground("right", -1.0, -0.08, 0.2),
            object(
                "ball",
                None,
                [0.0, 1.6, 1.0],
                json!([{"id": "ball-sync", "enabled": true, "type": "net_sync",
                    "send_rate": 60, "interpolate": false}]),
            ),
        ],
    );
    let extra = [
        object("neck", Some("hips"), [0.0, 0.6, 0.0], json!([])),
        object(
            "head",
            Some("neck"),
            [0.0, 0.2, 0.0],
            json!([{"id": "head-look", "enabled": true, "type": "look_at", "target": "ball",
                "parent_share": 0.3, "speed": 120.0}]),
        ),
    ];
    for value in extra {
        scene.objects.push(serde_json::from_value(value).unwrap());
    }
    super::look_at_tests::with_script(scene, "ball", BALL)
}

const MOVED: [&str; 9] = [
    "hips", "thigh-l", "shin-l", "foot-l", "thigh-r", "shin-r", "foot-r", "neck", "head",
];

fn bits(runtime: &Runtime) -> Vec<u64> {
    MOVED
        .iter()
        .flat_map(|id| {
            let pose = &runtime.component_transforms().unwrap()[index(runtime, id)];
            pose.translation
                .iter()
                .chain(&pose.rotation)
                .chain(&pose.scale)
                .map(|value| f64::from(*value).to_bits())
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn the_pose_is_the_same_after_the_scene_is_saved_and_loaded() {
    let scene = both();
    let write = |scene: &ComponentScene| {
        let mut bytes = Vec::new();
        scene.write_json(&mut bytes).unwrap();
        bytes
    };
    let bytes = write(&scene);
    let loaded = ComponentScene::read_json(bytes.as_slice()).unwrap();
    assert_eq!(write(&loaded), bytes);
    let (mut first, mut second) = (
        Engine::new(Limits::default()).unwrap(),
        Engine::new(Limits::default()).unwrap(),
    );
    let mut a = first.reset_component(&scene, 0).unwrap();
    let mut b = second.reset_component(&loaded, 0).unwrap();
    let start = bits(&a);
    for _ in 0..90 {
        first.step(&mut a).unwrap();
        second.step(&mut b).unwrap();
        assert_eq!(bits(&a), bits(&b));
    }
    // The head followed the ball and the feet stood on their surfaces.
    assert_ne!(bits(&a), start);
    assert!((foot_height(&a, "l") - (FOOT + 0.1)).abs() < 1e-4);
    assert!((world(&a, "hips").0.y - (0.9 - 0.08)).abs() < 1e-5);
}

/// What `from`'s committed sends become at the other game.
fn deliver(from: u32, commands: Vec<crate::net::NetCommand>) -> Vec<crate::net::NetEvent> {
    use crate::net::{NetCommand, NetEvent};
    commands
        .into_iter()
        .filter_map(|command| match command {
            NetCommand::Sync { tick, objects } => Some(NetEvent::Sync {
                from,
                tick,
                objects,
            }),
            _ => None,
        })
        .collect()
}

#[test]
fn each_player_in_a_session_shows_the_same_pose() {
    use crate::net::{NetEvent, NetStatus};
    let scene = both();
    let mut games: Vec<(Engine, Runtime, Vec<NetEvent>)> = [1u32, 2]
        .into_iter()
        .map(|id| {
            let mut engine = Engine::new(Limits::default()).unwrap();
            let runtime = engine.reset_component(&scene, 0).unwrap();
            let status = if id == 1 {
                NetStatus::Hosting
            } else {
                NetStatus::Connected
            };
            let inbox = vec![
                NetEvent::Status {
                    status,
                    id: Some(id),
                    error: None,
                },
                NetEvent::PeerJoined(3 - id),
            ];
            (engine, runtime, inbox)
        })
        .collect();
    let (mut host, mut client) = (Vec::new(), Vec::new());
    for _ in 0..120 {
        let mut sent = Vec::new();
        for (engine, runtime, inbox) in &mut games {
            runtime.set_net_inbox(std::mem::take(inbox));
            engine.step(runtime).unwrap();
            sent.push(runtime.take_net_outbox());
        }
        let back = sent.pop().unwrap();
        games[1].2.extend(deliver(1, sent.pop().unwrap()));
        games[0].2.extend(deliver(2, back));
        let seen = |runtime: &Runtime| (world(runtime, "ball").0, bits(runtime));
        host.push(seen(&games[0].1));
        client.push(seen(&games[1].1));
    }
    // The client's ball is the host's, some ticks late; once it has come,
    // its head, neck, hips and legs have the host's bits from that tick.
    let lag = (1..10)
        .find(|lag| (60..120).all(|tick| client[tick].0 == host[tick - lag].0))
        .expect("the client's ball follows the host's");
    let moving = (lag..120)
        .filter(|&tick| host[tick].1 != host[tick - 1].1)
        .count();
    assert!(moving > 100, "the head kept turning: {moving}");
    let differ: Vec<usize> = (lag + 60..120)
        .filter(|&tick| client[tick].1 != host[tick - lag].1)
        .collect();
    assert!(differ.is_empty(), "lag {lag}: {differ:?}");
}

/// `count` copies of [`both`] side by side, each with its own ball and
/// ground; with `features` off, no Look At and no Stick to Ground.
fn crowd(count: usize, features: bool) -> ComponentScene {
    let base = both();
    let ids: Vec<String> = base
        .objects
        .iter()
        .map(|object| object.id.clone())
        .collect();
    let mut objects = Vec::new();
    for copy in 0..count {
        let mut value = serde_json::to_value(&base.objects).unwrap();
        fn rename(value: &mut Value, ids: &[String], copy: usize) {
            match value {
                Value::String(text) if ids.contains(text) => *text = format!("{text}-{copy}"),
                Value::Array(items) => items.iter_mut().for_each(|item| rename(item, ids, copy)),
                Value::Object(map) => {
                    for (key, item) in map.iter_mut() {
                        if key != "name" && key != "type" {
                            rename(item, ids, copy);
                        }
                    }
                }
                _ => {}
            }
        }
        rename(&mut value, &ids, copy);
        let mut copies: Vec<rot_scene::component_scene::ObjectNode> =
            serde_json::from_value(value).unwrap();
        for object in &mut copies {
            if object.parent.is_none() {
                object.transform.translation[0] += 3.0 * copy as f32;
            }
            for component in &mut object.components {
                component.id = format!("{}-{copy}", component.id);
                if let Component::Script { binding, .. } = &mut component.kind {
                    binding.target = rot_scene::BindingTarget::Object(object.id.clone());
                }
            }
            if !features {
                object.components.retain(|component| {
                    !matches!(
                        component.kind,
                        Component::LookAt(_) | Component::TwoBoneIk(_)
                    )
                });
            }
        }
        objects.extend(copies);
    }
    let mut scene = base;
    scene.objects = objects;
    scene
}

/// The Two Bone IK row's time in each of `ticks` profiled ticks, sorted.
fn ik_row(scene: &ComponentScene, ticks: usize) -> Vec<f64> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let mut times = Vec::with_capacity(ticks);
    for _ in 0..ticks {
        engine.begin_script_profile();
        engine.step(&mut runtime).unwrap();
        let report = engine.finish_script_profile();
        let span = report.ticks[0]
            .spans
            .iter()
            .find(|span| span.system == crate::system_profile::System::TwoBoneIk)
            .map_or(0.0, |span| span.duration.as_secs_f64() * 1e3);
        times.push(span);
    }
    times.sort_by(f64::total_cmp);
    times
}

#[test]
#[ignore = "performance figure: the Two Bone IK row with 50 characters using both"]
fn bench_50_characters_with_look_at_and_stick_to_ground() {
    let scene = crowd(50, true);
    let looks = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|component| matches!(component.kind, Component::LookAt(_)))
        .count();
    assert_eq!(looks, 50);
    let with = ik_row(&scene, 600);
    let without = ik_row(&crowd(50, false), 600);
    let at = |times: &[f64], part: usize| times[times.len() * part / 100];
    println!(
        "two bone ik row, 50 characters (2 planted feet and a Look At each): median {:.3} ms, \
         p99 {:.3} ms; without either median {:.3} ms",
        at(&with, 50),
        at(&with, 99),
        at(&without, 50)
    );
}
