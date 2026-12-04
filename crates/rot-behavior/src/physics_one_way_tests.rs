//! One-way platforms: bodies and characters pass up through them and land
//! on them, drop through from a script, and every run repeats exactly.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, OneWay, RigidBodyType};

use super::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

/// A 4-wide platform whose top is at y = 2.1.
const PLATFORM_TOP: f32 = 2.1;

fn platform(one_way: Option<OneWay>) -> rot_scene::component_scene::ObjectNode {
    let mut platform = box_object("platform", [0.0, 2.0, 0.0], [2.0, 0.1, 1.0], None);
    if let Component::Collider { one_way: side, .. } = &mut platform.components[1].kind {
        *side = one_way;
    }
    platform
}

fn script(scene: &mut ComponentScene, object: usize, text: &str) {
    let id = format!("{}-src", scene.objects[object].id);
    scene.script_files.insert(
        id.clone(),
        ScriptFile {
            asset_id: id.clone(),
            path: format!("Scripts/{id}.lua"),
            text: text.into(),
        },
    );
    let target = scene.objects[object].id.clone();
    scene.objects[object].components.push(ComponentInstance {
        id: format!("{target}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(target),
                source_id: id,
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

fn hook_calls(runtime: &Runtime) -> u64 {
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .physics
        .as_ref()
        .unwrap()
        .borrow()
        .one_way_hook_calls()
}

/// A box launched up from below the platform, which drops through at
/// tick 200; returns its height after every tick.
fn launched_box(one_way: Option<OneWay>, ticks: usize) -> (Vec<f32>, u64) {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -1.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    scene.objects.push(platform(one_way));
    let mut body = rb_component("box-rb", RigidBodyType::Dynamic);
    if let Component::RigidBody { lock_rotation, .. } = &mut body.kind {
        *lock_rotation = [true; 3];
    }
    scene.objects.push(box_object(
        "box",
        [0.0, 0.0, 0.0],
        [0.25, 0.25, 0.25],
        Some(body),
    ));
    script(
        &mut scene,
        2,
        r#"local ticks = 0
return {
    on_start = function(o, props, host)
        host.self:component("RigidBody"):set_velocity({0, 9, 0})
    end,
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 200 then
            host.self:component("RigidBody"):drop_through(0.5)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut heights = Vec::with_capacity(ticks);
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        heights.push(runtime.object_translation("box").unwrap()[1]);
    }
    (heights, hook_calls(&runtime))
}

#[test]
fn a_body_passes_up_through_lands_and_drops_through_the_same_way_twice() {
    let (heights, calls) = launched_box(Some(OneWay::Up), 300);
    let peak = heights.iter().copied().fold(f32::MIN, f32::max);
    assert!(peak > PLATFORM_TOP + 0.5, "passed up through: peak {peak}");
    let resting = PLATFORM_TOP + 0.25;
    assert!(
        (heights[190] - resting).abs() < 0.05,
        "landed on top: {}",
        heights[190]
    );
    assert!(heights[299] < 0.0, "dropped through: {}", heights[299]);
    assert!(calls > 0);
    // The same scene, run again, takes the same path to the bit.
    let (again, calls_again) = launched_box(Some(OneWay::Up), 300);
    assert_eq!(heights, again);
    assert_eq!(calls, calls_again);
    // An ordinary platform stops the launch from below.
    let (blocked, none) = launched_box(None, 60);
    let peak = blocked.iter().copied().fold(f32::MIN, f32::max);
    assert!(peak < 2.0, "an ordinary platform blocks: peak {peak}");
    assert_eq!(none, 0);
}

#[test]
fn a_body_passes_through_from_the_side() {
    let mut scene = base_scene();
    scene.gravity = Some([0.0, 0.0, 0.0]);
    scene.objects.push(platform(Some(OneWay::Up)));
    scene.objects.push(box_object(
        "box",
        [-4.0, 2.0, 0.0],
        [0.25, 0.05, 0.25],
        Some(rb_component("box-rb", RigidBodyType::Dynamic)),
    ));
    script(
        &mut scene,
        1,
        r#"return {
    on_start = function(o, props, host)
        host.self:component("RigidBody"):set_velocity({6, 0, 0})
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..90 {
        engine.step(&mut runtime).unwrap();
    }
    let x = runtime.object_translation("box").unwrap()[0];
    assert!(x > 3.0, "passed through from the side: x {x}");
}

/// The counter is the cost: scenes without one-way colliders never call
/// the hook, and in a scene with one, bodies away from it add no calls.
#[test]
fn only_one_way_contacts_call_the_hook() {
    let run = |one_way: bool, extra_bodies: usize| {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "floor",
            [0.0, -0.5, 0.0],
            [40.0, 0.5, 40.0],
            None,
        ));
        scene.objects.push(platform(one_way.then_some(OneWay::Up)));
        scene.objects.push(box_object(
            "rider",
            [0.0, 2.5, 0.0],
            [0.25, 0.25, 0.25],
            Some(rb_component("rider-rb", RigidBodyType::Dynamic)),
        ));
        for n in 0..extra_bodies {
            scene.objects.push(box_object(
                &format!("crate{n}"),
                [10.0 + n as f32 * 1.5, 0.5, 5.0],
                [0.5, 0.5, 0.5],
                Some(rb_component(
                    &format!("crate{n}-rb"),
                    RigidBodyType::Dynamic,
                )),
            ));
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..120 {
            engine.step(&mut runtime).unwrap();
        }
        hook_calls(&runtime)
    };
    assert_eq!(run(false, 0), 0);
    assert_eq!(run(false, 20), 0);
    let alone = run(true, 0);
    assert!(alone > 0);
    assert_eq!(
        run(true, 20),
        alone,
        "contacts on the floor never reach the hook"
    );
}

fn climbing_character() -> Vec<f32> {
    let mut scene = base_scene();
    scene.objects.push(box_object(
        "floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        None,
    ));
    scene.objects.push(platform(Some(OneWay::Up)));
    let mut player = box_object("player", [0.0, 0.05, 0.0], [0.2, 0.2, 0.2], None);
    player
        .components
        .retain(|c| !matches!(c.kind, Component::Collider { .. }));
    player.components.push(ComponentInstance {
        id: "player-cc".into(),
        enabled: true,
        kind: Component::CharacterController {
            radius: 0.3,
            height: 1.0,
            offset: [0.0, 0.5, 0.0],
            slope_limit_degrees: 45.0,
            step_height: 0.2,
            skin_width: 0.02,
            snap_to_ground: 0.0,
        },
    });
    scene.objects.push(player);
    script(
        &mut scene,
        2,
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local cc = host.self:component("CharacterController")
        if ticks <= 30 then
            cc:move({0, 0.1, 0})
        else
            if ticks == 80 then
                cc:drop_through(0.5)
            end
            cc:move({0, -0.1, 0})
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    (0..120)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            runtime.object_translation("player").unwrap()[1]
        })
        .collect()
}

#[test]
fn a_character_jumps_up_through_stands_and_drops_through() {
    let heights = climbing_character();
    assert!(
        heights[29] > PLATFORM_TOP + 0.5,
        "rose through: {}",
        heights[29]
    );
    assert!(
        (heights[75] - PLATFORM_TOP).abs() < 0.1,
        "stood on the platform: {}",
        heights[75]
    );
    assert!(heights[119] < 0.2, "dropped through: {}", heights[119]);
    assert_eq!(heights, climbing_character());
}

#[test]
fn drop_through_refuses_bad_times_by_name() {
    let run = |call: &str| {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "box",
            [0.0, 0.0, 0.0],
            [0.25, 0.25, 0.25],
            Some(rb_component("box-rb", RigidBodyType::Dynamic)),
        ));
        script(
            &mut scene,
            0,
            &format!(
                r#"return {{
    on_start = function(o, props, host)
        host.self:component("RigidBody"):{call}
    end,
}}"#
            ),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.reset_component(&scene, 0).map(|_| ())
    };
    for bad in ["0", "-1", "6", "0/0"] {
        let error = run(&format!("drop_through({bad})")).unwrap_err();
        assert!(
            error
                .message
                .contains("drop_through seconds must be above 0 and at most 5"),
            "{bad}: {}",
            error.message
        );
    }
    run("drop_through()").unwrap();
    run("drop_through(5)").unwrap();
}
