//! Motorized hinge and slider joints in a running scene.
//!
//! A joint measures its angle or travel on the object that owns it, as Unity
//! does: a positive target velocity turns or moves the owning object the
//! positive way about or along the axis, and limits are measured the same way.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, JointKind, JointMotor, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget, RigidBodyType};

use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits, Runtime};

fn joint(
    kind: JointKind,
    axis: [f32; 3],
    limits: Option<[f32; 2]>,
    motor: Option<JointMotor>,
) -> Component {
    Component::Joint {
        kind,
        connected_body: None,
        anchor: [0.0; 3],
        connected_anchor: [0.0, 5.0, 0.0],
        axis,
        limits,
        rest_length: 1.0,
        stiffness: 10.0,
        damping: 1.0,
        collide_connected: false,
        motor,
        break_force: None,
        break_torque: None,
    }
}

/// One weightless dynamic box at (0, 5, 0), held to the world by `joint`.
fn level(joint: Component) -> ComponentScene {
    let mut scene = base_scene();
    let mut body = box_object(
        "part",
        [0.0, 5.0, 0.0],
        [0.5; 3],
        Some(rb_component("part-rb", RigidBodyType::Dynamic)),
    );
    for component in &mut body.components {
        if let Component::RigidBody { gravity_scale, .. } = &mut component.kind {
            *gravity_scale = 0.0;
        }
    }
    body.components.push(ComponentInstance {
        id: "part-joint".into(),
        enabled: true,
        kind: joint,
    });
    scene.objects.push(body);
    scene
}

fn script(scene: &mut ComponentScene, text: &str) {
    scene.script_files.insert(
        "part-src".into(),
        ScriptFile {
            asset_id: "part-src".into(),
            path: "Scripts/part.lua".into(),
            text: text.into(),
        },
    );
    scene.objects[0].components.push(ComponentInstance {
        id: "part-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("part".into()),
                source_id: "part-src".into(),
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

/// Angle about Z, from the box's local X axis as the world sees it.
fn angle(runtime: &Runtime) -> f64 {
    let transform = &runtime.component_transforms().unwrap()[0];
    let [x, y, z] = transform.rotation.map(f64::from);
    let turned = glam::DQuat::from_euler(glam::EulerRot::ZYX, z, y, x) * glam::DVec3::X;
    turned.y.atan2(turned.x)
}

/// Radians turned over `ticks` steps, following the angle across its wrap.
fn turned(engine: &mut Engine, runtime: &mut Runtime, ticks: usize) -> f64 {
    let mut total = 0.0;
    let mut previous = angle(runtime);
    for _ in 0..ticks {
        engine.step(runtime).unwrap();
        let now = angle(runtime);
        let step = (now - previous + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        total += step;
        previous = now;
    }
    total
}

const HINGE_Z: [f32; 3] = [0.0, 0.0, 1.0];

#[test]
fn a_motorized_hinge_reaches_and_holds_its_target_velocity() {
    let motor = JointMotor {
        target_velocity: 2.0,
        max_force: 100.0,
    };
    let scene = level(joint(JointKind::Hinge, HINGE_Z, None, Some(motor)));
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    turned(&mut engine, &mut runtime, 120);
    // Over the next second it turns two radians, and the same the second after.
    for _ in 0..2 {
        let second = turned(&mut engine, &mut runtime, 60);
        assert!((second - 2.0).abs() < 0.1, "{second} rad in a second");
    }
    // The hinge still holds the box in place.
    let at = runtime.object_translation("part").unwrap();
    assert!((at[0]).hypot(at[1] - 5.0) < 0.01, "{at:?}");
}

#[test]
fn a_motor_without_force_or_without_a_motor_does_not_turn() {
    for motor in [
        Some(JointMotor {
            target_velocity: 2.0,
            max_force: 0.0,
        }),
        None,
    ] {
        let scene = level(joint(JointKind::Hinge, HINGE_Z, None, motor));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let total = turned(&mut engine, &mut runtime, 120);
        assert!(total.abs() < 1e-3, "{motor:?} turned {total}");
    }
}

#[test]
fn a_motorized_slider_moves_at_its_velocity_and_stops_at_its_limit() {
    let motor = JointMotor {
        target_velocity: 1.0,
        max_force: 1_000.0,
    };
    let scene = level(joint(
        JointKind::Slider,
        [1.0, 0.0, 0.0],
        Some([0.0, 2.0]),
        Some(motor),
    ));
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..60 {
        engine.step(&mut runtime).unwrap();
    }
    let after_one = runtime.object_translation("part").unwrap();
    let travelled = after_one[0];
    assert!(
        (0.8..1.1).contains(&travelled),
        "{after_one:?} after a second"
    );
    for _ in 0..240 {
        engine.step(&mut runtime).unwrap();
    }
    let rest = runtime.object_translation("part").unwrap();
    // Towards the upper limit of 2 along the axis.
    assert!((rest[0] - 2.0).abs() < 0.05, "{rest:?} at the limit");
    assert!((rest[1] - 5.0).abs() < 0.01 && rest[2].abs() < 0.01);
}

#[test]
fn a_script_reads_and_reverses_the_motor() {
    let motor = JointMotor {
        target_velocity: 2.0,
        max_force: 100.0,
    };
    let mut scene = level(joint(JointKind::Hinge, HINGE_Z, None, Some(motor)));
    script(
        &mut scene,
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local joint = host.self:component("Joint")
        if ticks == 1 then
            assert(joint.kind == "hinge" and joint.motor_velocity == 2)
        elseif ticks == 120 then
            joint:set_motor_velocity(-3)
            assert(joint.motor_velocity == -3, "the request shows at once")
        end
        host.log(tostring(joint.motor_velocity))
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let forward = turned(&mut engine, &mut runtime, 119);
    assert!(forward > 3.0, "{forward}");
    assert_eq!(runtime.script_logs().last().unwrap().message, "2.0");
    turned(&mut engine, &mut runtime, 61);
    assert_eq!(runtime.script_logs().last().unwrap().message, "-3.0");
    let back = turned(&mut engine, &mut runtime, 60);
    assert!((back + 3.0).abs() < 0.15, "{back} rad in a second");
}

#[test]
fn bad_motors_and_bad_requests_are_refused() {
    let motor = Some(JointMotor::default());
    for kind in [JointKind::Ball, JointKind::Fixed, JointKind::Spring] {
        let error = level(joint(kind, HINGE_Z, None, motor))
            .validate()
            .unwrap_err()
            .to_string();
        assert!(error.contains("hinge or slider"), "{kind:?}: {error}");
    }
    for bad in [
        JointMotor {
            target_velocity: f32::NAN,
            max_force: 1.0,
        },
        JointMotor {
            target_velocity: 10_001.0,
            max_force: 1.0,
        },
        JointMotor {
            target_velocity: 1.0,
            max_force: -1.0,
        },
    ] {
        assert!(level(joint(JointKind::Hinge, HINGE_Z, None, Some(bad)))
            .validate()
            .is_err());
    }
    for (motor, call, reason) in [
        (
            None,
            "joint:set_motor_velocity(1)",
            "requires a Joint with a Motor",
        ),
        (
            motor,
            "joint:set_motor_velocity(20000)",
            "requires a number in",
        ),
        (
            motor,
            "joint:set_motor_velocity(0 / 0)",
            "requires a number in",
        ),
    ] {
        let mut scene = level(joint(JointKind::Hinge, HINGE_Z, None, motor));
        script(
            &mut scene,
            &format!(
                "return {{ on_update = function(o, props, dt, host)\n\
                 local joint = host.self:component(\"Joint\")\n{call}\nend }}"
            ),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(reason), "{call}: {}", error.message);
    }
}

/// Write `scene` the way a file saved before joints followed their owner
/// looked: the same values, without the marker.
fn as_old_file(scene: &ComponentScene) -> ComponentScene {
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let marker = file.as_object_mut().unwrap().remove("joints_follow_owner");
    assert_eq!(marker, Some(true.into()));
    ComponentScene::read_json(file.to_string().as_bytes()).unwrap()
}

#[test]
fn a_file_saved_before_the_change_moves_as_it_did() {
    // Old hinge: a positive velocity turned a world-anchored part negative.
    let motor = JointMotor {
        target_velocity: 2.0,
        max_force: 100.0,
    };
    let scene = as_old_file(&level(joint(JointKind::Hinge, HINGE_Z, None, Some(motor))));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    turned(&mut engine, &mut runtime, 120);
    let second = turned(&mut engine, &mut runtime, 60);
    assert!((second + 2.0).abs() < 0.1, "{second} rad in a second");

    // Old slider: limits [0, 2] and velocity 1 took the part to x = -2.
    let motor = JointMotor {
        target_velocity: 1.0,
        max_force: 1_000.0,
    };
    let scene = as_old_file(&level(joint(
        JointKind::Slider,
        [1.0, 0.0, 0.0],
        Some([0.0, 2.0]),
        Some(motor),
    )));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..300 {
        engine.step(&mut runtime).unwrap();
    }
    let rest = runtime.object_translation("part").unwrap();
    assert!((rest[0] + 2.0).abs() < 0.05, "{rest:?} at the old limit");
}
