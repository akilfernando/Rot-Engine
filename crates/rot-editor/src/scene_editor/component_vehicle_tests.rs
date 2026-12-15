//! The Vehicle's Engine in the Inspector: the switch, the revs, the torque
//! curve, the gear list and the ratios each commit one Undo step, and MCP
//! sets and reads the same fields.
use super::*;
use rot_scene::vehicle::{Engine, Vehicle};

fn vehicle(rig: &Rig) -> Vehicle {
    match &rig.editor.session.scene().objects[0].components[1].kind {
        Component::Vehicle(vehicle) => vehicle.clone(),
        _ => unreachable!(),
    }
}

fn press(rig: &mut Rig, field: Text) {
    let id = component_field::test_field(&rig.ctx, field)
        .unwrap_or_else(|| panic!("Missing {}", field.plain()));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

fn enter(rig: &mut Rig, field: Text, value: &str) {
    rig.type_in(field, value);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

fn steps(rig: &Rig, count: usize, label: Text) {
    assert_eq!(rig.editor.session.history_position(), (count, count));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(label.plain()),
        "step {count}"
    );
}

#[test]
fn add_component_gives_a_new_vehicle_the_default_engine() {
    let instance = AddComponent::Vehicle.instance("car-vehicle".into());
    let Component::Vehicle(vehicle) = instance.kind else {
        unreachable!()
    };
    assert_eq!(vehicle.engine, Some(Engine::default()));
}

#[test]
fn engine_fields_commit_one_undo_step_each() {
    let mut rig = vehicle_rig();
    let mut history = vec![rig.editor.session.scene().clone()];
    assert_eq!(vehicle(&rig).engine, None);
    assert!(
        component_field::test_field(&rig.ctx, Text::VehicleIdleRpm).is_none(),
        "no engine rows while it is off"
    );

    press(&mut rig, Text::VehicleEngine);
    assert_eq!(vehicle(&rig).engine, Some(Engine::default()));
    steps(&rig, 1, Text::VehicleEngine);
    history.push(rig.editor.session.scene().clone());

    let mut step = 1;
    let mut edit = |rig: &mut Rig, field: Text, value: &str, check: &dyn Fn(&Engine) -> bool| {
        enter(rig, field, value);
        step += 1;
        let engine = vehicle(rig).engine.unwrap();
        assert!(check(&engine), "{}: {engine:?}", field.plain());
        steps(rig, step, field);
        rig.editor.session.scene().clone()
    };
    for (field, value, check) in [
        (
            Text::VehicleIdleRpm,
            "900",
            (|e: &Engine| e.idle_rpm == 900.0) as fn(&Engine) -> bool,
        ),
        (Text::VehicleMaxRpm, "6500", |e| e.max_rpm == 6500.0),
        // The last gear's row is the one the test finds.
        (Text::VehicleGearRatio, "0.8", |e| e.gears[4] == 0.8),
        (Text::VehicleReverseRatio, "3", |e| e.reverse_ratio == 3.0),
        (Text::VehicleFinalDrive, "3.5", |e| e.final_drive == 3.5),
        (Text::VehicleShiftUpRpm, "5800", |e| {
            e.shift_up_rpm == 5800.0
        }),
        (Text::VehicleShiftDownRpm, "2800", |e| {
            e.shift_down_rpm == 2800.0
        }),
        (Text::VehicleShiftTime, "0.4", |e| e.shift_time == 0.4),
    ] {
        history.push(edit(&mut rig, field, value, &check));
    }

    press(&mut rig, Text::VehicleAddGear);
    let gears = vehicle(&rig).engine.unwrap().gears;
    assert_eq!(gears.len(), 6);
    assert!((gears[5] - 0.6).abs() < 1e-6, "{gears:?}");
    step += 1;
    steps(&rig, step, Text::VehicleAddGear);
    history.push(rig.editor.session.scene().clone());

    press(&mut rig, Text::VehicleRemoveGear);
    assert_eq!(vehicle(&rig).engine.unwrap().gears.len(), 5);
    step += 1;
    steps(&rig, step, Text::VehicleRemoveGear);
    history.push(rig.editor.session.scene().clone());

    // The torque curve opens in the curve editor; its first key's value.
    press(&mut rig, Text::ScriptCurve);
    enter(&mut rig, Text::ScriptCurveValue, "180");
    let curve = vehicle(&rig).engine.unwrap().torque_curve;
    assert_eq!(curve.keys[0].value, 180.0, "{curve:?}");
    step += 1;
    steps(&rig, step, Text::VehicleTorqueCurve);

    // Max Engine Force is unused while the engine is on.
    let force = component_field::test_field(&rig.ctx, Text::VehicleEngineForce).unwrap();
    assert!(!rig.ctx.read_response(force).unwrap().enabled());

    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    while let Some(expected) = history.pop() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &expected);
    }
    assert_eq!(vehicle(&rig).engine, None);
}

#[test]
fn mcp_sets_and_reads_the_engine_and_refuses_a_bad_one() {
    use serde_json::json;
    let mut rig = vehicle_rig();
    let car = rig.editor.session.scene().objects[0].id.clone();
    let before = rig.editor.session.scene().clone();
    let edit = |rig: &mut Rig, component: serde_json::Value| {
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":"0","edits":[
                    {"operation":"replace","object_id":car,"component":component}
                ]
            }),
        )
    };
    let wheels = json!([
        {"position":[-0.75,0.0,-1.25],"steers":true},
        {"position":[0.75,0.0,1.25],"drives":true}
    ]);
    let rejected = edit(
        &mut rig,
        json!({"id":"car-vehicle","enabled":true,"type":"vehicle","wheels":wheels,
            "engine":{"gears":[]}}),
    );
    assert!(
        rejected["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("engine needs 1 to 8 gears")),
        "{rejected}"
    );
    assert_eq!(rig.editor.session.scene(), &before);
    let component = json!({
        "id":"car-vehicle","enabled":true,"type":"vehicle","wheels":wheels,
        "engine":{
            "idle_rpm":900.0,"max_rpm":7000.0,
            "torque_curve":{"keys":[{"time":900.0,"value":150.0},{"time":5000.0,"value":250.0,"ease":"smooth"}]},
            "gears":[3.0,2.0,1.25],"reverse_ratio":2.5,"final_drive":4.0,
            "shift_up_rpm":6500.0,"shift_down_rpm":3000.0,"shift_time":0.5
        }
    });
    let reply = edit(&mut rig, component.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let engine = vehicle(&rig).engine.unwrap();
    assert_eq!(engine.gears, [3.0, 2.0, 1.25]);
    assert_eq!(engine.torque_curve.keys.len(), 2);
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":car,"component_id":"car-vehicle"}),
    );
    assert_eq!(inspected["result"]["component"], component, "{inspected}");
    // The default engine reads back as an empty object.
    let reply = rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &json!({
            "expected_session_token":"scene","expected_revision":"1","edits":[
                {"operation":"replace","object_id":car,"component":{
                    "id":"car-vehicle","enabled":true,"type":"vehicle","wheels":wheels,"engine":{}}}
            ]
        }),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(vehicle(&rig).engine, Some(Engine::default()));
    rig.editor.command(Action::Undo);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}
