//! Breakables: how hard a hit breaks one, what takes its place and how that
//! moves, and what the rest of the scene notices.
use std::time::Instant;

use rot_scene::breakable::Breakable;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, RuntimePrefab,
};
use rot_scene::{ColliderShape, RigidBodyType};

use crate::lua_component_tests::simple_object;
use crate::physics::joint_break::tests::{attach, body, moving, printed};
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime, ScriptLogLevel};

const PIECES: &str = "asset-pieces";

fn breakable(id: &str, strength: f32) -> ComponentInstance {
    ComponentInstance {
        id: format!("{id}-breakable"),
        enabled: true,
        kind: Component::Breakable(Breakable {
            strength,
            pieces: Some(PIECES.into()),
            ..Default::default()
        }),
    }
}

fn edit(object: &mut ObjectNode, change: impl Fn(&mut Breakable)) {
    for component in &mut object.components {
        if let Component::Breakable(breakable) = &mut component.kind {
            change(breakable);
        }
    }
}

/// A crate one unit on a side and 4 kg.
fn wooden(id: &str, at: [f32; 3], strength: f32) -> ObjectNode {
    let mut object = body(id, at, [0.5; 3], 4.0);
    object.components.push(breakable(id, strength));
    object
}

/// Its eight halves, half a kilogram each, under an empty root.
fn pieces() -> Vec<ObjectNode> {
    let mut objects = vec![simple_object("pieces", None)];
    for piece in 0..8_u8 {
        let at = [0, 1, 2].map(|axis| if piece >> axis & 1 == 0 { -0.25 } else { 0.25 });
        let mut object = body(&format!("piece{piece}"), at, [0.25; 3], 0.5);
        object.parent = Some("pieces".into());
        objects.push(object);
    }
    objects
}

fn with_prefab(scene: &mut ComponentScene, id: &str, objects: Vec<ObjectNode>) {
    let prefab = ComponentScene {
        folders: Default::default(),
        id: "prefab".into(),
        objects,
        ..base_scene()
    };
    scene
        .runtime_prefabs
        .insert(id.into(), RuntimePrefab::new(id, prefab).unwrap());
}

fn space(objects: impl IntoIterator<Item = ObjectNode>) -> ComponentScene {
    let mut scene = base_scene();
    scene.gravity = Some([0.0; 3]);
    scene.objects.extend(objects);
    with_prefab(&mut scene, PIECES, pieces());
    scene
}

fn grounded(objects: impl IntoIterator<Item = ObjectNode>) -> ComponentScene {
    let mut scene = space(objects);
    scene.gravity = None;
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [200.0, 0.5, 200.0],
        None,
    ));
    scene
}

fn objects(runtime: &Runtime) -> &[ObjectNode] {
    &runtime.component_scene().unwrap().objects
}

fn has(runtime: &Runtime, id: &str) -> bool {
    objects(runtime).iter().any(|object| object.id == id)
}

/// The pieces there are, by object ID.
fn made(runtime: &Runtime) -> Vec<String> {
    objects(runtime)
        .iter()
        .filter(|object| object.name.starts_with("piece") && object.name != "pieces")
        .map(|object| object.id.clone())
        .collect()
}

fn velocity(runtime: &Runtime, object: &str) -> ([f32; 3], [f32; 3]) {
    let id = objects(runtime)
        .iter()
        .find(|node| node.id == object)
        .unwrap()
        .components
        .iter()
        .find(|part| matches!(part.kind, Component::RigidBody { .. }))
        .unwrap()
        .id
        .clone();
    let world = runtime.component_world.as_ref().unwrap();
    let physics = world.physics.as_ref().unwrap().borrow();
    physics.component_velocities(&id).unwrap()
}

fn mass(object: &ObjectNode) -> f64 {
    object
        .components
        .iter()
        .find_map(|part| match part.kind {
            Component::RigidBody { mass, .. } => Some(f64::from(mass)),
            _ => None,
        })
        .unwrap_or(0.0)
}

fn momentum(runtime: &Runtime) -> [f64; 3] {
    let mut total = [0.0; 3];
    for object in objects(runtime) {
        let mass = mass(object);
        if mass > 0.0 {
            let (linear, _) = velocity(runtime, &object.id);
            for axis in 0..3 {
                total[axis] += mass * f64::from(linear[axis]);
            }
        }
    }
    total
}

fn start(scene: &ComponentScene) -> (Engine, Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    (engine, runtime)
}

/// The Console warnings of the next `ticks` ticks.
fn warnings(engine: &mut Engine, runtime: &mut Runtime, ticks: u64) -> Vec<String> {
    let mut warned = Vec::new();
    for _ in 0..ticks {
        engine.step(runtime).unwrap();
        warned.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .filter(|log| log.level == ScriptLogLevel::Warning)
                .map(|log| log.message),
        );
    }
    warned
}

const HEAR: &str = r#"
return {
  on_break = function(transform, properties, contact, host)
    if contact then
      host.log(string.format("%s %s %.0f %.0f", host.self.id, contact.object_id,
        contact.impulse, contact.normal[1]))
    else
      host.log(host.self.id .. " by itself")
    end
  end,
}
"#;

/// A 2 kg ball at 5 units a second hits a 4 kg crate with 6.7 and at 20 with
/// 27 newton seconds, and between them only the second beats a Strength of
/// 10. Nothing is lost or gained on the way.
#[test]
fn a_weak_hit_leaves_a_crate_whole_and_a_strong_one_breaks_it() {
    for (speed, breaks) in [(5.0, false), (20.0, true)] {
        let mut scene = space([
            wooden("crate", [0.0; 3], 10.0),
            body("ball", [-1.0, 0.0, 0.0], [0.2; 3], 2.0),
        ]);
        attach(&mut scene, "crate", HEAR);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [speed, 0.0, 0.0])], 4);
        let heard = printed(&mut engine, &mut runtime, 30);
        assert_eq!(has(&runtime, "crate"), !breaks, "at {speed}");
        assert_eq!(made(&runtime).len(), if breaks { 8 } else { 0 });
        let kept = momentum(&runtime);
        assert!(
            (kept[0] - 2.0 * f64::from(speed)).abs() < 0.02 && kept[1].abs() < 0.02,
            "at {speed}: {kept:?}"
        );
        if breaks {
            assert_eq!(heard.len(), 1, "{heard:?}");
            assert_eq!(heard[0].1, "crate ball 27 1");
        } else {
            assert_eq!(heard, []);
        }
    }
}

/// What a weak crate cannot take, the ball keeps: it goes on through the
/// pieces, slowed by their weight and not by the crate's.
#[test]
fn a_fast_ball_goes_through_a_weak_crate() {
    let scene = space([
        wooden("crate", [0.0; 3], 1.0),
        body("ball", [-1.0, 0.0, 0.0], [0.2; 3], 2.0),
    ]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [20.0, 0.0, 0.0])], 4);
    let mut after = None;
    for _ in 0..60 {
        let whole = has(&runtime, "crate");
        engine.step(&mut runtime).unwrap();
        let speed = velocity(&runtime, "ball").0[0];
        // The step that hit: only the crate's Strength is gone.
        if whole && after.is_none() && speed < 19.9 {
            after = Some(speed);
        }
    }
    assert!((after.unwrap() - 19.5).abs() < 0.01, "{after:?}");
    let (speed, _) = velocity(&runtime, "ball");
    assert!(speed[0] > 5.0, "{speed:?}");
    assert!(runtime.object_translation("ball").unwrap()[0] > 4.0);
}

/// Broken by a script, the pieces fly on as the parts of the turning crate
/// did; without Carry Speed they start still.
#[test]
fn pieces_carry_the_speed_and_spin_of_what_broke() {
    for carry in [true, false] {
        let mut thrown = wooden("crate", [0.0; 3], 10.0);
        edit(&mut thrown, |breakable| breakable.carry_speed = carry);
        let mut scene = space([thrown]);
        attach(
            &mut scene,
            "crate",
            r#"
            local tick = 0
            return { on_update = function(transform, properties, dt, host)
              tick = tick + 1
              if tick == 3 then
                local crate = host.self:component("Breakable")
                host.log(tostring(crate.enabled) .. " " .. crate.strength .. " "
                  .. tostring(crate:break_now()) .. " " .. tostring(crate:break_now()))
              end
            end,
            on_break = function(transform, properties, contact, host)
              host.log("broke " .. tostring(contact))
            end }"#,
        );
        let (mut engine, mut runtime) = start(&scene);
        {
            let world = runtime.component_world.as_ref().unwrap();
            let mut physics = world.physics.as_ref().unwrap().borrow_mut();
            physics.set_component_velocities(
                &[("crate-rb".to_owned(), ([3.0, 1.0, 0.0], [0.0, 2.0, 0.0]))].into(),
            );
        }
        let mut heard = printed(&mut engine, &mut runtime, 3);
        assert!(has(&runtime, "crate"));
        heard.extend(printed(&mut engine, &mut runtime, 1));
        assert_eq!(
            heard,
            [
                (3, "true 10.0 true false".to_owned()),
                (4, "broke nil".to_owned())
            ]
        );
        assert!(!has(&runtime, "crate"));
        let pieces = made(&runtime);
        assert_eq!(pieces.len(), 8);
        let centre = [3.0, 1.0, 0.0].map(|speed: f32| speed * 4.0 / 60.0);
        for id in &pieces {
            let (linear, angular) = velocity(&runtime, id);
            if !carry {
                assert_eq!((linear, angular), ([0.0; 3], [0.0; 3]));
                continue;
            }
            assert!((angular[1] - 2.0).abs() < 0.01, "{angular:?}");
            let world = runtime.component_world.as_ref().unwrap();
            let at = world.world_matrices[world.object_indices[id]].w_axis;
            let arm = [at.x as f32 - centre[0], at.z as f32 - centre[2]];
            // v + ω × r for a turn of 2 about Y.
            let expected = [3.0 + 2.0 * arm[1], 1.0, -2.0 * arm[0]];
            for axis in 0..3 {
                assert!(
                    (linear[axis] - expected[axis]).abs() < 0.1,
                    "{linear:?} {expected:?}"
                );
            }
        }
    }
}

/// Twenty crates land in the same step: all twenty break in the next one, in
/// scene order.
#[test]
fn twenty_crates_break_in_one_tick() {
    let ids: Vec<String> = (0..20).map(|index| format!("crate{index}")).collect();
    let mut scene = grounded(
        ids.iter()
            .enumerate()
            .map(|(index, id)| wooden(id, [index as f32 * 3.0 - 30.0, 0.8, 0.0], 10.0)),
    );
    for id in &ids {
        attach(&mut scene, id, HEAR);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let falling: Vec<String> = ids.iter().map(|id| format!("{id}-rb")).collect();
    let falling: Vec<_> = falling
        .iter()
        .map(|id| (id.as_str(), [0.0, -10.0, 0.0]))
        .collect();
    let mut runtime = moving(&mut engine, &scene, &falling, 4);
    let mut heard = Vec::new();
    while heard.is_empty() && runtime.tick() < 60 {
        heard = printed(&mut engine, &mut runtime, 1);
    }
    let order: Vec<&str> = heard
        .iter()
        .map(|(_, line)| line.split(' ').next().unwrap())
        .collect();
    assert_eq!(order, ids);
    assert_eq!(made(&runtime).len(), 160);
    assert_eq!(printed(&mut engine, &mut runtime, 30), []);
}

/// One tick makes at most 1000 piece objects; the rest wait in order.
#[test]
fn more_pieces_than_a_tick_makes_wait_for_the_next() {
    let ids: Vec<String> = (0..130).map(|index| format!("crate{index}")).collect();
    let mut scene = space(
        ids.iter()
            .enumerate()
            .map(|(index, id)| wooden(id, [index as f32 * 3.0, 0.0, 0.0], 10.0)),
    );
    scene.objects.push(simple_object("driver", None));
    attach(
        &mut scene,
        "driver",
        r#"
        return { on_start = function(transform, properties, host)
          for i = 0, 129 do host.find("crate" .. i):component("Breakable"):break_now() end
        end }"#,
    );
    let (mut engine, mut runtime) = start(&scene);
    let (mut left, mut warned) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        warned.extend(warnings(&mut engine, &mut runtime, 1));
        left.push(ids.iter().filter(|id| has(&runtime, id)).count());
    }
    // 111 crates of 9 objects fit.
    let first = left.iter().position(|&left| left < 130).unwrap();
    assert_eq!(left[first..first + 2], [19, 0], "{left:?}");
    assert_eq!(made(&runtime).len(), 130 * 8);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("1000 pieces"), "{warned:?}");
}

/// Without a script in the scene a crate still breaks, and its pieces still
/// go when Pieces Last is over.
#[test]
fn pieces_last_their_time_without_any_script() {
    let mut brittle = wooden("crate", [0.0; 3], 1.0);
    edit(&mut brittle, |breakable| breakable.pieces_last = 0.5);
    let scene = space([brittle, body("ball", [-0.75, 0.0, 0.0], [0.2; 3], 2.0)]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [10.0, 0.0, 0.0])], 4);
    let mut ticks = Vec::new();
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
        if !made(&runtime).is_empty() {
            ticks.push(runtime.tick());
        }
    }
    let lasted = ticks.len();
    assert!((30..=31).contains(&lasted), "{lasted} ticks");
    assert!(!has(&runtime, "crate"));
    let left: Vec<_> = objects(&runtime).iter().map(|object| &object.id).collect();
    assert_eq!(left, ["ball"], "the root goes too");
}

/// Twenty crates stand on each other; one in the middle is broken. The
/// others do not break from being reported again, and those that still touch
/// what they touched before hear no new contact.
#[test]
fn a_stack_of_twenty_loses_only_the_crate_that_broke() {
    let ids: Vec<String> = (0..20).map(|index| format!("crate{index}")).collect();
    let mut scene = grounded(
        ids.iter()
            .enumerate()
            .map(|(index, id)| wooden(id, [0.0, 0.5 + index as f32, 0.0], 30.0)),
    );
    for id in &ids {
        attach(
            &mut scene,
            id,
            r#"
            local tick = 0
            return { on_update = function(transform, properties, dt, host)
              tick = tick + 1
              if tick == 60 and host.self.id == "crate10" then
                host.self:component("Breakable"):break_now()
              end
            end,
            on_collision_enter = function(transform, properties, other, host)
              host.log("touch " .. host.self.id)
            end,
            on_break = function(transform, properties, contact, host)
              host.log("broke " .. host.self.id)
            end }"#,
        );
    }
    let (mut engine, mut runtime) = start(&scene);
    printed(&mut engine, &mut runtime, 60);
    let heard: Vec<_> = printed(&mut engine, &mut runtime, 5)
        .into_iter()
        .map(|(_, line)| line)
        .collect();
    assert_eq!(heard[0], "broke crate10", "{heard:?}");
    let touched: std::collections::BTreeSet<_> = heard[1..].iter().map(String::as_str).collect();
    assert!(
        touched
            .iter()
            .all(|line| ["touch crate9", "touch crate11"].contains(line)),
        "{heard:?}"
    );
    printed(&mut engine, &mut runtime, 120);
    let left = ids.iter().filter(|id| has(&runtime, id)).count();
    assert_eq!(left, 19);
}

/// A crate under a turned and scaled parent, with a label of its own below
/// it: the pieces take its place in the world and the label goes.
#[test]
fn pieces_take_the_world_pose_of_a_scaled_child_and_its_children_go() {
    let mut shelf = simple_object("shelf", None);
    shelf.transform.translation = [4.0, 1.0, 0.0];
    shelf.transform.rotation = [0.0, std::f32::consts::FRAC_PI_2, 0.0];
    shelf.transform.scale = [2.0; 3];
    let mut held = box_object("crate", [1.0, 0.0, 0.0], [0.5; 3], None);
    held.parent = Some("shelf".into());
    held.components.push(breakable("crate", 1.0));
    let label = simple_object("label", Some("crate"));
    let scene = space([
        shelf,
        held,
        label,
        body("ball", [4.0, 1.0, -4.0], [0.2; 3], 2.0),
    ]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [0.0, 0.0, 15.0])], 4);
    while has(&runtime, "crate") && runtime.tick() < 60 {
        engine.step(&mut runtime).unwrap();
    }
    assert!(has(&runtime, "shelf") && !has(&runtime, "crate") && !has(&runtime, "label"));
    let root = objects(&runtime)
        .iter()
        .find(|object| object.name == "pieces")
        .unwrap();
    assert_eq!(root.parent, None);
    let at = root.transform.translation;
    for (axis, expected) in [4.0, 1.0, -2.0].into_iter().enumerate() {
        assert!((at[axis] - expected).abs() < 1.0e-4, "{at:?}");
        assert!((root.transform.scale[axis] - 2.0).abs() < 1.0e-4);
    }
}

/// A child that breaks alone leaves the body it was a part of, which keeps
/// what the child could not take.
#[test]
fn a_part_of_a_body_breaks_off_and_the_body_stays() {
    let cart = body("cart", [0.0; 3], [0.5; 3], 4.0);
    let mut lamp = box_object("lamp", [-0.8, 0.0, 0.0], [0.2; 3], None);
    lamp.parent = Some("cart".into());
    lamp.components.push(breakable("lamp", 1.0));
    let scene = space([cart, lamp, body("ball", [-2.0, 0.0, 0.0], [0.2; 3], 2.0)]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [10.0, 0.0, 0.0])], 4);
    while has(&runtime, "lamp") && runtime.tick() < 60 {
        engine.step(&mut runtime).unwrap();
        if velocity(&runtime, "ball").0[0] < 9.9 {
            break;
        }
    }
    // The step that hit it: 1 of the ball's 20 went into the cart.
    let (cart, _) = velocity(&runtime, "cart");
    assert!((cart[0] - 0.25).abs() < 0.02, "{cart:?}");
    engine.step(&mut runtime).unwrap();
    assert!(has(&runtime, "cart") && !has(&runtime, "lamp"));
    assert_eq!(made(&runtime).len(), 8);
}

/// Pieces that break into the same prefab would never end: they come without
/// their Breakable, and the Console says so.
#[test]
fn pieces_that_lead_back_to_themselves_do_not_break_again() {
    let mut scene = space([
        wooden("crate", [0.0; 3], 0.5),
        body("ball", [-1.0, 0.0, 0.0], [0.2; 3], 2.0),
    ]);
    let mut looping = pieces();
    for (index, piece) in looping.iter_mut().skip(1).enumerate() {
        piece
            .components
            .push(breakable(&format!("again{index}"), 0.0));
    }
    with_prefab(&mut scene, PIECES, looping);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [20.0, 0.0, 0.0])], 4);
    let warned = warnings(&mut engine, &mut runtime, 60);
    assert_eq!(made(&runtime).len(), 8);
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("lead back to themselves"), "{warned:?}");
}

/// Pieces that cannot be there (a ball under an uneven scale) or are missing
/// end nothing: the crate goes, and the Console says why.
#[test]
fn a_crate_whose_pieces_cannot_be_made_warns_and_goes() {
    for missing in [false, true] {
        let mut stretched = wooden("crate", [0.0; 3], 0.5);
        stretched.transform.scale = [1.0, 2.0, 1.0];
        let mut scene = space([stretched, body("ball", [-1.0, 0.0, 0.0], [0.2; 3], 2.0)]);
        let mut round = pieces();
        for component in &mut round[1].components {
            if let Component::Collider { shape, .. } = &mut component.kind {
                *shape = ColliderShape::Sphere { radius: 0.25 };
            }
        }
        with_prefab(&mut scene, PIECES, round);
        if missing {
            scene.runtime_prefabs.clear();
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [20.0, 0.0, 0.0])], 4);
        let warned = warnings(&mut engine, &mut runtime, 20);
        assert!(!has(&runtime, "crate") && made(&runtime).is_empty());
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(warned[0].contains("broke without pieces"), "{warned:?}");
    }
}

/// Walls of twelve crates, one behind the other, and two heavy balls.
fn walls(walls: usize) -> ComponentScene {
    let mut crates = Vec::new();
    for index in 0..walls * 12 {
        let (column, row, wall) = (index % 4, index / 4 % 3, index / 12);
        let mut object = wooden(
            &format!("crate{index}"),
            [
                column as f32 * 1.01 - 1.5,
                0.5 + row as f32,
                -2.0 * wall as f32,
            ],
            12.0,
        );
        edit(&mut object, |breakable| breakable.pieces_last = 1.5);
        crates.push(object);
    }
    crates.push(body("ball0", [0.0, 1.5, 6.0], [0.3; 3], 5.0));
    crates.push(body("ball1", [1.0, 0.8, 9.0], [0.3; 3], 5.0));
    let mut scene = grounded(crates);
    for index in 0..walls * 12 {
        attach(&mut scene, &format!("crate{index}"), HEAR);
    }
    for ball in ["ball0", "ball1"] {
        attach(
            &mut scene,
            ball,
            r#"
            return { on_start = function(transform, properties, host)
              host.self:component("RigidBody"):set_velocity({ 0, 1, -22 })
            end }"#,
        );
    }
    scene
}

#[test]
fn two_equal_runs_of_600_ticks_break_alike() {
    let run = || {
        let (mut engine, mut runtime) = start(&walls(2));
        let heard = printed(&mut engine, &mut runtime, 600);
        let world = runtime.component_scene().unwrap().objects.clone();
        (
            heard,
            world,
            runtime.component_transforms().unwrap().to_vec(),
        )
    };
    let first = run();
    assert!(first.0.len() > 4, "{:?}", first.0);
    let second = run();
    assert_eq!(first.0, second.0);
    assert!(first.1 == second.1, "the same objects are left");
    assert_eq!(first.2, second.2);
}

/// A Play Check runs the same breaks again: the ball that went through ends
/// where it did.
#[test]
fn a_recorded_play_check_replays_breaks() {
    use crate::play_check::{
        self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection, Status,
    };
    let mut scene = walls(1);
    // A check has five seconds, and this build is slow.
    scene.objects.retain(|object| {
        object.id != "ball1" && !matches!(object.id.as_str(), "crate3" | "crate7" | "crate11")
    });
    let mut engine = Engine::new(Limits {
        fixed_dt: 16_666_667.0 / 1e9,
        ..Limits::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    let ball = runtime.object_translation("ball0").unwrap();
    assert!(!made(&runtime).is_empty());
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "b".repeat(64), 16_666_667)
            .unwrap();
    for (expected, passes) in [(ball, true), ([ball[0] + 0.01, ball[1], ball[2]], false)] {
        let case = PlayCheck {
            format: play_check::FORMAT.into(),
            version: play_check::VERSION,
            name: "Breaks".into(),
            identity: identity.clone(),
            frames: vec![Default::default(); 60],
            expectations: vec![Expectation {
                select: Selection::Translation {
                    object_id: "ball0".into(),
                },
                comparison: Comparison::Equals {
                    expected: rot_scene::StateValue::Vec3(expected.map(f64::from)),
                    tolerance: Some(1e-6),
                },
            }],
            scene_load: None,
        };
        let result = play_check::run_component(
            &scene,
            &case,
            identity.clone(),
            &Default::default(),
            Default::default(),
        );
        assert_eq!(result.status == Status::Passed, passes, "{result:?}");
    }
}

/// A save made after a break remembers the crate as gone and its pieces
/// where they lay; loaded into the level afresh it puts both back.
#[test]
fn a_save_keeps_a_broken_crate_gone_and_brings_its_pieces_back() {
    let temp = tempfile::tempdir().unwrap();
    let store =
        rot_support::save_data::SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Crates")
            .unwrap();
    let mut whole = wooden("crate", [0.0; 3], 10.0);
    whole.tags = vec!["saved".into()];
    let mut scene = space([whole, simple_object("driver", None)]);
    let mut tagged = pieces();
    tagged[0].tags = vec!["saved".into()];
    with_prefab(&mut scene, PIECES, tagged);
    attach(&mut scene, "crate", HEAR);
    let mut runs = Vec::new();
    for text in [
        r#"
        local tick = 0
        local crate
        return { on_update = function(transform, properties, dt, host)
          tick = tick + 1
          crate = crate or host.find("crate")
          if tick == 3 then crate:component("Breakable"):break_now() end
          if tick == 9 then
            local kept = { crate }
            for _, object in ipairs(host.find_all_with_tag("saved")) do kept[#kept + 1] = object end
            host.log("saved " .. host.save.objects("level", kept))
          end
        end }"#,
        r#"
        local tick = 0
        return { on_update = function(transform, properties, dt, host)
          tick = tick + 1
          if tick == 3 then host.log("restored " .. tostring(host.save.restore("level"))) end
        end }"#,
    ] {
        let mut scene = scene.clone();
        attach(&mut scene, "driver", text);
        let session =
            crate::SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        let heard: Vec<_> = printed(&mut engine, &mut runtime, 20)
            .into_iter()
            .map(|(_, line)| line)
            .collect();
        assert!(runtime.flush_saves().is_empty());
        runs.push((heard, has(&runtime, "crate"), made(&runtime).len()));
    }
    assert_eq!(
        runs,
        [
            (
                vec!["crate by itself".to_owned(), "saved 2".to_owned()],
                false,
                8
            ),
            (vec!["restored true".to_owned()], false, 8),
        ]
    );
}

/// A crate another game controls is that game's to break by a hit.
#[test]
fn a_hit_on_a_network_driven_crate_does_not_break_it_here() {
    for driven in [false, true] {
        let scene = space([
            wooden("crate", [0.0; 3], 1.0),
            body("ball", [-1.0, 0.0, 0.0], [0.2; 3], 2.0),
        ]);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime = moving(&mut engine, &scene, &[("ball-rb", [20.0, 0.0, 0.0])], 4);
        let world = runtime.component_world.as_ref().unwrap();
        let mut physics = world.physics.as_ref().unwrap().borrow_mut();
        if driven {
            assert!(physics.set_driven(world.object_indices["crate"], true, None));
        }
        for _ in 0..10 {
            physics.step(1.0 / 60.0);
        }
        assert_eq!(physics.holds_breaks(), !driven);
    }
}

/// Switched off, a Breakable is an ordinary object, and one destroyed by its
/// own `on_break` leaves no pieces.
#[test]
fn a_switched_off_breakable_holds_and_a_destroyed_one_leaves_nothing() {
    for off in [true, false] {
        let mut object = wooden("crate", [0.0; 3], 1.0);
        for component in &mut object.components {
            if matches!(component.kind, Component::Breakable(_)) {
                component.enabled = !off;
            }
        }
        let mut scene = space([object, body("ball", [-1.0, 0.0, 0.0], [0.2; 3], 2.0)]);
        attach(
            &mut scene,
            "crate",
            r#"
            return { on_break = function(transform, properties, contact, host)
              host.destroy(host.self)
            end }"#,
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = moving(&mut engine, &scene, &[("ball-rb", [20.0, 0.0, 0.0])], 4);
        for _ in 0..20 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(has(&runtime, "crate"), off);
        assert_eq!(made(&runtime), Vec::<String>::new());
    }
}

/// A scene without a Breakable looks for no hits.
#[test]
fn a_scene_without_breakables_looks_for_none() {
    let (_, runtime) = start(&space([body("ball", [0.0; 3], [0.2; 3], 2.0)]));
    let world = runtime.component_world.as_ref().unwrap();
    assert!(!world.physics.as_ref().unwrap().borrow().has_breakables());
}

/// Run by hand for the cost: `cargo test -p rot-behavior --lib
/// cost_of_breaking -- --ignored --nocapture`.
#[test]
#[ignore = "prints timings"]
fn cost_of_breaking_crates_among_a_thousand_objects() {
    for count in [0_usize, 1, 10, 50] {
        let mut scene = grounded((0..1000).map(|index| {
            let at = [(index % 40) as f32 * 3.0, 0.5, (index / 40) as f32 * 3.0];
            if index < 50 {
                wooden(&format!("crate{index}"), at, 10.0)
            } else {
                box_object(
                    &format!("block{index}"),
                    at,
                    [0.5; 3],
                    Some(rb_component(
                        &format!("block{index}-rb"),
                        RigidBodyType::Static,
                    )),
                )
            }
        }));
        scene.objects.push(simple_object("driver", None));
        attach(
            &mut scene,
            "driver",
            &format!(
                r#"
                local tick = 0
                return {{ on_update = function(transform, properties, dt, host)
                  tick = tick + 1
                  if tick == 30 then
                    for i = 0, {count} - 1 do
                      host.find("crate" .. i):component("Breakable"):break_now()
                    end
                  end
                end }}"#
            ),
        );
        let (mut engine, mut runtime) = start(&scene);
        let mut times = Vec::new();
        for _ in 0..60 {
            let start = Instant::now();
            engine.step(&mut runtime).unwrap();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let mean = |times: &[f64]| times.iter().sum::<f64>() / times.len() as f64;
        println!(
            "{count} crates: before {:.2} ms, the tick {:.2} ms, after {:.2} ms, {} pieces",
            mean(&times[10..29]),
            times[30],
            mean(&times[31..]),
            made(&runtime).len(),
        );
    }
}
