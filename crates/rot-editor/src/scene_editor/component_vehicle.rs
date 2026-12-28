//! Inspector rows for a Vehicle: engine, brake and steering for the car,
//! then one section per wheel with Add Wheel and Remove. Each change is one
//! edit and one Undo step.
use super::{combo_focus::ComboFocus, component_field};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::vehicle::{
    Engine, Vehicle, Wheel, MAX_GEARS, MAX_RATIO, MAX_RPM, MAX_SHIFT_TIME, MAX_STEER_DEGREES,
    MAX_WHEELS,
};
use std::ops::RangeInclusive;

/// The id of a picker item in the last frame, for keyboard tests.
#[cfg(test)]
pub(super) fn test_item(ctx: &egui::Context, label: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique("vehicle-item").with(label)))
}

#[cfg(test)]
fn remember_item(ui: &egui::Ui, label: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("vehicle-item").with(label), id));
}

/// The wheel's Object: none, or a child of the car not shown by another
/// wheel.
fn object_field(
    ui: &mut egui::Ui,
    salt: &str,
    value: &mut Option<String>,
    choices: &[&ObjectNode],
) {
    let name = |id: Option<&str>| match id {
        None => Text::VehicleWheelNone.plain().to_owned(),
        Some(id) => choices
            .iter()
            .find(|object| object.id == id)
            .map_or_else(|| id.to_owned(), |object| object.name.clone()),
    };
    let label = Text::VehicleWheelObject;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        let focus = ComboFocus::capture(ui, salt);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(value.as_deref()))
            .show_ui(ui, |ui| {
                let options =
                    std::iter::once(None).chain(choices.iter().map(|object| Some(&object.id)));
                for option in options {
                    let selected = value.as_ref() == option;
                    let shown = name(option.map(String::as_str));
                    let item = ui.selectable_label(selected, &shown);
                    #[cfg(test)]
                    remember_item(ui, &shown, item.id);
                    if item.clicked() {
                        if !selected {
                            component_field::note(ui, label);
                            *value = option.cloned();
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(row)
            .on_hover_text(Text::VehicleWheelObjectTip.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
    });
}

fn number(ui: &mut egui::Ui, label: Text, tip: Text, value: &mut f32, speed: f64, max: f32) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        component_field::number(ui, value, label, speed, 0.0..=max)
            .labelled_by(row)
            .on_hover_text(tip.plain());
    });
}

fn checkbox(ui: &mut egui::Ui, label: Text, tip: Text, value: &mut bool) {
    let tick = crate::ui_kit::checkbox_row(ui, value, label.plain()).on_hover_text(tip.plain());
    if tick.changed() {
        component_field::note(ui, label);
    }
    #[cfg(test)]
    component_field::remember_test_field(ui, label, tick.id);
}

/// Draw the rows. The draft changes in place; each change is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    vehicle: &mut Vehicle,
    owner: &str,
    component_id: &str,
    objects: &[ObjectNode],
) {
    ui.add_enabled_ui(vehicle.engine.is_none(), |ui| {
        number(
            ui,
            Text::VehicleEngineForce,
            Text::VehicleEngineForceTip,
            &mut vehicle.max_engine_force,
            50.0,
            1.0e6,
        );
    })
    .response
    .on_disabled_hover_text(Text::VehicleEngineForceUnused.plain());
    number(
        ui,
        Text::VehicleBrakeForce,
        Text::VehicleBrakeForceTip,
        &mut vehicle.max_brake_force,
        50.0,
        1.0e6,
    );
    number(
        ui,
        Text::VehicleSteer,
        Text::VehicleSteerTip,
        &mut vehicle.max_steer_degrees,
        0.5,
        MAX_STEER_DEGREES,
    );
    engine_fields(ui, &mut vehicle.engine);

    let children: Vec<&ObjectNode> = objects
        .iter()
        .filter(|object| object.parent.as_deref() == Some(owner))
        .collect();
    let count = vehicle.wheels.len();
    let mut remove = None;
    for index in 0..count {
        // A child another wheel shows is not offered.
        let choices: Vec<&ObjectNode> = children
            .iter()
            .copied()
            .filter(|child| {
                !vehicle.wheels.iter().enumerate().any(|(other, wheel)| {
                    other != index && wheel.object.as_deref() == Some(child.id.as_str())
                })
            })
            .collect();
        let wheel = &mut vehicle.wheels[index];
        let title = Text::VehicleWheelTitle
            .plain()
            .replace("{number}", &(index + 1).to_string());
        ui.push_id(("vehicle-wheel", index), |ui| {
            egui::CollapsingHeader::new(title)
                .id_salt("wheel")
                .default_open(index == 0)
                .show(ui, |ui| {
                    object_field(
                        ui,
                        &format!("vehicle-wheel-object-{component_id}-{index}"),
                        &mut wheel.object,
                        &choices,
                    );
                    super::component_inspector::vector(
                        ui,
                        Text::VehicleWheelPosition,
                        &mut wheel.position,
                        0.05,
                        -1.0e4..=1.0e4,
                    );
                    number(
                        ui,
                        Text::VehicleWheelRadius,
                        Text::VehicleWheelRadiusTip,
                        &mut wheel.radius,
                        0.01,
                        1.0e3,
                    );
                    number(
                        ui,
                        Text::VehicleWheelRestLength,
                        Text::VehicleWheelRestLengthTip,
                        &mut wheel.rest_length,
                        0.01,
                        1.0e3,
                    );
                    number(
                        ui,
                        Text::VehicleWheelStiffness,
                        Text::VehicleWheelStiffnessTip,
                        &mut wheel.stiffness,
                        100.0,
                        1.0e9,
                    );
                    number(
                        ui,
                        Text::VehicleWheelDamping,
                        Text::VehicleWheelDampingTip,
                        &mut wheel.damping,
                        50.0,
                        1.0e9,
                    );
                    number(
                        ui,
                        Text::VehicleWheelGrip,
                        Text::VehicleWheelGripTip,
                        &mut wheel.grip,
                        0.05,
                        1.0e3,
                    );
                    checkbox(
                        ui,
                        Text::VehicleWheelSteers,
                        Text::VehicleWheelSteersTip,
                        &mut wheel.steers,
                    );
                    checkbox(
                        ui,
                        Text::VehicleWheelDrives,
                        Text::VehicleWheelDrivesTip,
                        &mut wheel.drives,
                    );
                    let response = ui
                        .add_enabled(
                            count > 1,
                            egui::Button::new(Text::VehicleRemoveWheel.plain()),
                        )
                        .on_hover_text(Text::VehicleRemoveWheel.plain())
                        .on_disabled_hover_text(Text::VehicleLastWheel.plain());
                    crate::editor_theme::paint_focus_ring(ui, &response);
                    #[cfg(test)]
                    component_field::remember_test_field(ui, Text::VehicleRemoveWheel, response.id);
                    if response.clicked() {
                        remove = Some(index);
                    }
                });
        });
    }
    if let Some(index) = remove {
        vehicle.wheels.remove(index);
        component_field::note(ui, Text::VehicleRemoveWheel);
    }
    let response = ui
        .add_enabled(
            count < MAX_WHEELS,
            egui::Button::new(Text::VehicleAddWheel.plain()),
        )
        .on_hover_text(Text::VehicleAddWheelTip.plain())
        .on_disabled_hover_text(Text::VehicleWheelLimit.plain());
    crate::editor_theme::paint_focus_ring(ui, &response);
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::VehicleAddWheel, response.id);
    if response.clicked() {
        vehicle.wheels.push(next_wheel(&vehicle.wheels));
        component_field::note(ui, Text::VehicleAddWheel);
    }
    ui.weak(Text::VehiclePlayOnly.plain());
}

/// A number row whose value stays in `range`.
fn ranged(
    ui: &mut egui::Ui,
    label: Text,
    tip: Text,
    value: &mut f32,
    speed: f64,
    range: RangeInclusive<f32>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(row)
            .on_hover_text(tip.plain());
    });
}

fn button(ui: &mut egui::Ui, label: Text, tip: Text, enabled: bool, refused: Text) -> bool {
    let response = ui
        .add_enabled(enabled, egui::Button::new(label.plain()))
        .on_hover_text(tip.plain())
        .on_disabled_hover_text(refused.plain());
    crate::editor_theme::paint_focus_ring(ui, &response);
    #[cfg(test)]
    component_field::remember_test_field(ui, label, response.id);
    response.clicked()
}

/// The Engine switch and, while it is on, its revs, torque curve, gears
/// and shift points.
fn engine_fields(ui: &mut egui::Ui, engine: &mut Option<Engine>) {
    let mut on = engine.is_some();
    checkbox(ui, Text::VehicleEngine, Text::VehicleEngineTip, &mut on);
    if on != engine.is_some() {
        *engine = on.then(Engine::default);
    }
    let Some(engine) = engine else {
        return;
    };
    ui.indent("vehicle-engine", |ui| engine_rows(ui, engine));
    fit(engine);
}

fn engine_rows(ui: &mut egui::Ui, engine: &mut Engine) {
    use super::component_workspace::script_curve_field::{curve_field_within, CurveLimits};
    let max = engine.max_rpm;
    ranged(
        ui,
        Text::VehicleIdleRpm,
        Text::VehicleIdleRpmTip,
        &mut engine.idle_rpm,
        10.0,
        span(0.0, max - 1.0),
    );
    ranged(
        ui,
        Text::VehicleMaxRpm,
        Text::VehicleMaxRpmTip,
        &mut engine.max_rpm,
        10.0,
        span((engine.idle_rpm + 1.0).min(MAX_RPM), MAX_RPM),
    );
    let before = engine.torque_curve.clone();
    curve_field_within(
        ui,
        Text::VehicleTorqueCurve.plain(),
        &mut engine.torque_curve,
        CurveLimits {
            time: (0.0, f64::from(engine.max_rpm)),
            value: (0.0, 1.0e9),
        },
        Text::VehicleTorqueCurveTip,
    );
    if engine.torque_curve != before {
        component_field::note(ui, Text::VehicleTorqueCurve);
    }
    for (index, ratio) in engine.gears.iter_mut().enumerate() {
        let title = Text::VehicleGearTitle
            .plain()
            .replace("{number}", &(index + 1).to_string());
        ui.push_id(("vehicle-gear", index), |ui| {
            ui_kit::property_row_with_label(ui, &title, |ui, row| {
                component_field::number(ui, ratio, Text::VehicleGearRatio, 0.01, 0.01..=MAX_RATIO)
                    .labelled_by(row)
                    .on_hover_text(Text::VehicleGearRatioTip.plain());
            });
        });
    }
    let count = engine.gears.len();
    ui.horizontal(|ui| {
        if button(
            ui,
            Text::VehicleAddGear,
            Text::VehicleAddGearTip,
            count < MAX_GEARS,
            Text::VehicleGearLimit,
        ) {
            // A higher gear: three quarters of the last one's ratio.
            let last = engine.gears.last().copied().unwrap_or(1.0);
            engine.gears.push((last * 0.75).max(0.01));
            component_field::note(ui, Text::VehicleAddGear);
        }
        if button(
            ui,
            Text::VehicleRemoveGear,
            Text::VehicleRemoveGearTip,
            count > 1,
            Text::VehicleLastGear,
        ) {
            engine.gears.pop();
            component_field::note(ui, Text::VehicleRemoveGear);
        }
    });
    ranged(
        ui,
        Text::VehicleReverseRatio,
        Text::VehicleReverseRatioTip,
        &mut engine.reverse_ratio,
        0.01,
        0.01..=MAX_RATIO,
    );
    ranged(
        ui,
        Text::VehicleFinalDrive,
        Text::VehicleFinalDriveTip,
        &mut engine.final_drive,
        0.01,
        0.01..=MAX_RATIO,
    );
    ranged(
        ui,
        Text::VehicleShiftUpRpm,
        Text::VehicleShiftUpRpmTip,
        &mut engine.shift_up_rpm,
        10.0,
        span(engine.idle_rpm + 1.0, engine.max_rpm),
    );
    ranged(
        ui,
        Text::VehicleShiftDownRpm,
        Text::VehicleShiftDownRpmTip,
        &mut engine.shift_down_rpm,
        10.0,
        span(engine.idle_rpm, engine.shift_up_rpm - 1.0),
    );
    ranged(
        ui,
        Text::VehicleShiftTime,
        Text::VehicleShiftTimeTip,
        &mut engine.shift_time,
        0.01,
        0.0..=MAX_SHIFT_TIME,
    );
}

/// Keeps the revs in order after an edit, in the same Undo step: idle
/// below the maximum, shift up from idle to the maximum, shift down from
/// idle to below shift up. Values already in order are left alone.
fn fit(engine: &mut Engine) {
    if engine.idle_rpm > engine.max_rpm - 1.0 {
        engine.idle_rpm = (engine.max_rpm - 1.0).max(0.0);
    }
    if engine.shift_up_rpm > engine.max_rpm {
        engine.shift_up_rpm = engine.max_rpm;
    }
    if engine.shift_up_rpm < engine.idle_rpm + 1.0 {
        engine.shift_up_rpm = (engine.idle_rpm + 1.0).min(engine.max_rpm);
    }
    if engine.shift_down_rpm > engine.shift_up_rpm - 1.0 {
        engine.shift_down_rpm = engine.shift_up_rpm - 1.0;
    }
    if engine.shift_down_rpm < engine.idle_rpm {
        engine.shift_down_rpm = engine.idle_rpm;
    }
}

/// `low..=high`, or just `low` when `high` is below it.
fn span(low: f32, high: f32) -> RangeInclusive<f32> {
    low..=high.max(low)
}

/// A new wheel copies the last one's settings one wheelbase step behind it,
/// so a six-wheeler grows backward.
fn next_wheel(wheels: &[Wheel]) -> Wheel {
    let Some(last) = wheels.last() else {
        return Wheel::at([0.0; 3]);
    };
    let mut wheel = last.clone();
    wheel.object = None;
    wheel.position[2] += 1.3;
    wheel.steers = false;
    wheel
}
