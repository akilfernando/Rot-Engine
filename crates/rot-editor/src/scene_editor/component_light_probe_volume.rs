//! Light Probe Volume Inspector rows. The bake job is the Light Probe's.
use super::{
    component_field,
    component_inspector::vector,
    component_reflection_probe::{bake_row, Controls, Edit},
};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::AssetStore;
use rot_render::light_probe_volume::{decode, FileProblem};
use rot_scene::light_probe_volume::{
    LightProbeVolume, MAX_AXIS_PROBES, MAX_VOLUME_PROBES, MIN_AXIS_PROBES,
};

/// What the Inspector says about a volume's baked file.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum State {
    Unbaked,
    /// Baked, with this many probes inside solid scenery.
    Baked(usize),
    Missing,
    Damaged,
}

pub(super) fn state(volume: &LightProbeVolume, assets: Option<&AssetStore>) -> State {
    let Some(baked) = &volume.baked else {
        return State::Unbaked;
    };
    let Some(assets) = assets else {
        // Assets still loading: say nothing alarming yet.
        return State::Baked(0);
    };
    match decode(assets.texture(&baked.texture), volume.probe_count()) {
        Ok(probes) => State::Baked(probes.iter().filter(|probe| probe.is_none()).count()),
        Err(FileProblem::Missing) => State::Missing,
        Err(FileProblem::Damaged) => State::Damaged,
    }
}

/// Keep at most 256 probes by lowering the axis just edited.
fn limit_probes(probes: &mut [u32; 3], edited: usize) {
    while probes.iter().product::<u32>() > MAX_VOLUME_PROBES && probes[edited] > MIN_AXIS_PROBES {
        probes[edited] -= 1;
    }
}

pub(super) fn fields(
    ui: &mut egui::Ui,
    id: &str,
    volume: &mut LightProbeVolume,
    enabled: bool,
    assets: Option<&AssetStore>,
    controls: &Controls,
) -> (bool, Option<Edit>) {
    let size = ui.scope(|ui| {
        vector(
            ui,
            Text::ComponentSize,
            &mut volume.size,
            0.05,
            0.01..=f32::MAX,
        )
        .submit
    });
    size.response
        .on_hover_text(Text::LightProbeVolumeSizeTip.plain());
    let mut changed = size.inner;
    let before = volume.probes;
    ui_kit::vector_row(
        ui,
        Text::LightProbeVolumeProbes.plain(),
        |ui, axis, width| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
                egui::Layout::centered_and_justified(ui.layout().main_dir()),
                |ui| {
                    component_field::number(
                        ui,
                        &mut volume.probes[axis],
                        Text::LightProbeVolumeProbes,
                        0.05,
                        MIN_AXIS_PROBES..=MAX_AXIS_PROBES,
                    )
                    .on_hover_text(Text::LightProbeVolumeProbesTip.plain());
                },
            );
        },
    );
    if let Some(edited) = (0..3).find(|&axis| volume.probes[axis] != before[axis]) {
        limit_probes(&mut volume.probes, edited);
        changed = true;
    }
    for (label, value, tip) in [
        (
            Text::ReflectionProbeIntensity,
            &mut volume.intensity,
            Text::LightProbeVolumeIntensityTip,
        ),
        (
            Text::ReflectionProbeBlend,
            &mut volume.blend_distance,
            Text::LightProbeVolumeBlendTip,
        ),
    ] {
        changed |= ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
            component_field::number(ui, value, label, 0.05, 0.0..=f32::MAX)
                .labelled_by(label_id)
                .on_hover_text(tip.plain())
                .changed()
        });
    }
    ui_kit::property_row(ui, Text::LightProbeState.plain(), |ui| {
        match state(volume, assets) {
            State::Unbaked => {
                ui_kit::status_warning(ui, Text::LightProbeUnbaked.plain());
            }
            State::Baked(0) => {
                ui.label(Text::LightProbeBaked.plain());
            }
            State::Baked(inside) => {
                ui.label(Text::LightProbeBaked.plain());
                ui.weak(
                    Text::LightProbeVolumeInside
                        .plain()
                        .replace("{count}", &inside.to_string()),
                )
                .on_hover_text(Text::LightProbeVolumeInsideTip.plain());
            }
            State::Missing => {
                ui_kit::status_warning(ui, Text::LightProbeVolumeMissing.plain());
            }
            State::Damaged => {
                ui_kit::status_warning(ui, Text::LightProbeVolumeDamaged.plain());
            }
        }
    });
    let action = bake_row(
        ui,
        id,
        enabled,
        controls,
        Text::LightProbeBaking,
        Text::LightProbeVolumeBakeTip,
    );
    (changed, action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_one_axis_keeps_at_most_256_probes() {
        let mut probes = [8, 4, 8];
        probes[1] = 5;
        limit_probes(&mut probes, 1);
        assert_eq!(probes, [8, 4, 8]);
        let mut probes = [2, 2, 2];
        limit_probes(&mut probes, 0);
        assert_eq!(probes, [2, 2, 2]);
    }
}
