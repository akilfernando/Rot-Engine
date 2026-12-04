//! Light Probe Inspector rows. The bake job and the Scene guide are shared
//! with the Reflection Probe.
use super::component_reflection_probe::{bake_row, number, Controls, Edit};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::LightProbe;

pub(super) fn fields(
    ui: &mut egui::Ui,
    id: &str,
    probe: &mut LightProbe,
    enabled: bool,
    controls: &Controls,
) -> (bool, Option<Edit>) {
    let previous = probe.radius;
    let mut changed = number(
        ui,
        Text::ReflectionProbeRadius,
        &mut probe.radius,
        f32::MIN_POSITIVE..=f32::MAX,
    );
    if probe.radius != previous {
        probe.blend_distance = probe.blend_distance.min(probe.radius);
    }
    changed |= number(
        ui,
        Text::ReflectionProbeBlend,
        &mut probe.blend_distance,
        0.0..=probe.radius,
    );
    changed |= number(
        ui,
        Text::ReflectionProbeIntensity,
        &mut probe.intensity,
        0.0..=f32::MAX,
    );
    ui_kit::property_row(ui, Text::LightProbeState.plain(), |ui| {
        if probe.sh.is_some() {
            ui.label(Text::LightProbeBaked.plain());
        } else {
            ui_kit::status_warning(ui, Text::LightProbeUnbaked.plain());
        }
    });
    let action = bake_row(
        ui,
        id,
        enabled,
        controls,
        Text::LightProbeBaking,
        Text::LightProbeBakeTip,
    );
    (changed, action)
}
