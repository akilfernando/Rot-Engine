//! A bus's equaliser, compressor and reverb and echo tuning on the Audio
//! page. Each control commits one edit, so each is one Undo step.
use super::{AudioEdit, CompressorPatch, EqPatch, EFFECTS_INDENT};
use crate::{scene_editor::component_field, strings::Text};
use eframe::egui;
use rot_scene::audio_mixer::{
    AudioBus, BusCompressor, BusEq, COMPRESSOR_ATTACK_RANGE, COMPRESSOR_MAKEUP_RANGE,
    COMPRESSOR_RATIO_RANGE, COMPRESSOR_RELEASE_RANGE, COMPRESSOR_THRESHOLD_RANGE,
    ECHO_FEEDBACK_RANGE, ECHO_TIME_RANGE, EQ_FREQUENCY_RANGE, EQ_GAIN_RANGE, EQ_WIDTH_RANGE,
    REVERB_TUNING_RANGE,
};

/// One number field: its short label (if it shows one), the name a screen
/// reader and the UI driver find it by, its hover tip, step, limits and unit.
struct Field<'a> {
    label: Option<Text>,
    name: &'a str,
    help: Text,
    step: f64,
    range: std::ops::RangeInclusive<f32>,
    suffix: &'a str,
}

/// Draw `field` for `value`; returns the new value once it is committed.
fn number(ui: &mut egui::Ui, field: Field, value: f32) -> Option<f32> {
    if let Some(label) = field.label {
        ui.label(label.plain()).on_hover_text(field.help.plain());
    }
    let mut typed = value;
    let response = component_field::number_with_suffix(
        ui,
        &mut typed,
        field.label.unwrap_or(field.help),
        field.step,
        field.range,
        field.suffix,
    );
    let enabled = response.enabled();
    let shown = f64::from(typed);
    response.widget_info(|| egui::WidgetInfo {
        label: Some(field.name.to_owned()),
        ..egui::WidgetInfo::drag_value(enabled, shown)
    });
    response.on_hover_text(field.help.plain());
    (typed != value).then_some(typed)
}

/// Reverb Size and Damping, on a line of their own while the reverb is on.
pub(in crate::scene_editor) fn reverb_tuning(
    ui: &mut egui::Ui,
    bus: &AudioBus,
) -> Option<AudioEdit> {
    if bus.reverb <= 0.0 {
        return None;
    }
    ui.horizontal(|ui| {
        ui.add_space(EFFECTS_INDENT);
        let size = number(
            ui,
            Field {
                label: Some(Text::AudioReverbSize),
                name: Text::AudioReverbSizeName.plain(),
                help: Text::AudioReverbSizeHelp,
                step: 0.01,
                range: REVERB_TUNING_RANGE,
                suffix: "",
            },
            bus.reverb_size,
        );
        let damping = number(
            ui,
            Field {
                label: Some(Text::AudioReverbDamping),
                name: Text::AudioReverbDampingName.plain(),
                help: Text::AudioReverbDampingHelp,
                step: 0.01,
                range: REVERB_TUNING_RANGE,
                suffix: "",
            },
            bus.reverb_damping,
        );
        (size.is_some() || damping.is_some()).then(|| AudioEdit::SetReverb {
            bus_id: bus.id.clone(),
            amount: None,
            size,
            damping,
        })
    })
    .inner
}

/// Echo Time and Feedback, on a line of their own while the echo is on.
pub(in crate::scene_editor) fn echo_tuning(ui: &mut egui::Ui, bus: &AudioBus) -> Option<AudioEdit> {
    if bus.echo <= 0.0 {
        return None;
    }
    ui.horizontal(|ui| {
        ui.add_space(EFFECTS_INDENT);
        let time_ms = number(
            ui,
            Field {
                label: Some(Text::AudioEchoTime),
                name: Text::AudioEchoTimeName.plain(),
                help: Text::AudioEchoTimeHelp,
                step: 5.0,
                range: ECHO_TIME_RANGE,
                suffix: " ms",
            },
            bus.echo_ms,
        );
        let feedback_db = number(
            ui,
            Field {
                label: Some(Text::AudioEchoFeedback),
                name: Text::AudioEchoFeedbackName.plain(),
                help: Text::AudioEchoFeedbackHelp,
                step: 0.5,
                range: ECHO_FEEDBACK_RANGE,
                suffix: " dB",
            },
            bus.echo_feedback_db,
        );
        (time_ms.is_some() || feedback_db.is_some()).then(|| AudioEdit::SetEcho {
            bus_id: bus.id.clone(),
            amount: None,
            time_ms,
            feedback_db,
        })
    })
    .inner
}

/// The equaliser's box, and its three bands while it is on.
pub(in crate::scene_editor) fn eq_controls(ui: &mut egui::Ui, bus: &AudioBus) -> Option<AudioEdit> {
    let mut edit = None;
    ui.horizontal_wrapped(|ui| {
        ui.add_space(EFFECTS_INDENT);
        let mut on = bus.eq.is_some();
        if ui
            .checkbox(&mut on, Text::AudioEq.plain())
            .on_hover_text(Text::AudioEqHelp.plain())
            .changed()
        {
            edit = Some(AudioEdit::SetEq {
                bus_id: bus.id.clone(),
                eq: on.then(|| EqPatch::whole(BusEq::default())),
            });
        }
        let Some(current) = bus.eq else {
            return;
        };
        let mut eq = current;
        let named = |name: Text, band: Text| name.plain().replace("{band}", band.plain());
        let bands = [
            (
                Text::AudioEqLow,
                &mut eq.low_hz,
                &mut eq.low_db,
                [Text::AudioEqLowFrequencyHelp, Text::AudioEqLowGainHelp],
            ),
            (
                Text::AudioEqMid,
                &mut eq.mid_hz,
                &mut eq.mid_db,
                [Text::AudioEqMidFrequencyHelp, Text::AudioEqMidGainHelp],
            ),
            (
                Text::AudioEqHigh,
                &mut eq.high_hz,
                &mut eq.high_db,
                [Text::AudioEqHighFrequencyHelp, Text::AudioEqHighGainHelp],
            ),
        ];
        for (band, frequency, gain, [frequency_help, gain_help]) in bands {
            let frequency_name = named(Text::AudioEqFrequencyName, band);
            let field = Field {
                label: Some(band),
                name: &frequency_name,
                help: frequency_help,
                step: 10.0,
                range: EQ_FREQUENCY_RANGE,
                suffix: " Hz",
            };
            if let Some(value) = number(ui, field, *frequency) {
                *frequency = value;
            }
            let gain_name = named(Text::AudioEqGainName, band);
            let field = Field {
                label: None,
                name: &gain_name,
                help: gain_help,
                step: 0.5,
                range: EQ_GAIN_RANGE,
                suffix: " dB",
            };
            if let Some(value) = number(ui, field, *gain) {
                *gain = value;
            }
        }
        let field = Field {
            label: None,
            name: Text::AudioEqWidthName.plain(),
            help: Text::AudioEqWidthHelp,
            step: 0.05,
            range: EQ_WIDTH_RANGE,
            suffix: " oct",
        };
        if let Some(value) = number(ui, field, eq.mid_octaves) {
            eq.mid_octaves = value;
        }
        if eq != current {
            edit = Some(AudioEdit::SetEq {
                bus_id: bus.id.clone(),
                eq: Some(EqPatch::whole(eq)),
            });
        }
    });
    edit
}

/// The compressor's box, and its settings while it is on.
pub(in crate::scene_editor) fn compressor_controls(
    ui: &mut egui::Ui,
    bus: &AudioBus,
) -> Option<AudioEdit> {
    let mut edit = None;
    ui.horizontal_wrapped(|ui| {
        ui.add_space(EFFECTS_INDENT);
        let mut on = bus.compressor.is_some();
        if ui
            .checkbox(&mut on, Text::AudioCompressor.plain())
            .on_hover_text(Text::AudioCompressorHelp.plain())
            .changed()
        {
            edit = Some(AudioEdit::SetCompressor {
                bus_id: bus.id.clone(),
                compressor: on.then(|| CompressorPatch::whole(BusCompressor::default())),
            });
        }
        let Some(current) = bus.compressor else {
            return;
        };
        let mut compressor = current;
        let fields = [
            (
                Text::AudioThreshold,
                Text::AudioThresholdHelp,
                &mut compressor.threshold_db,
                0.5,
                COMPRESSOR_THRESHOLD_RANGE,
                " dB",
            ),
            (
                Text::AudioRatio,
                Text::AudioRatioHelp,
                &mut compressor.ratio,
                0.1,
                COMPRESSOR_RATIO_RANGE,
                ":1",
            ),
            (
                Text::AudioAttack,
                Text::AudioAttackHelp,
                &mut compressor.attack_ms,
                1.0,
                COMPRESSOR_ATTACK_RANGE,
                " ms",
            ),
            (
                Text::AudioRelease,
                Text::AudioReleaseHelp,
                &mut compressor.release_ms,
                5.0,
                COMPRESSOR_RELEASE_RANGE,
                " ms",
            ),
            (
                Text::AudioMakeup,
                Text::AudioMakeupHelp,
                &mut compressor.makeup_db,
                0.5,
                COMPRESSOR_MAKEUP_RANGE,
                " dB",
            ),
        ];
        for (label, help, value, step, range, suffix) in fields {
            let field = Field {
                label: Some(label),
                name: label.plain(),
                help,
                step,
                range,
                suffix,
            };
            if let Some(typed) = number(ui, field, *value) {
                *value = typed;
            }
        }
        if compressor != current {
            edit = Some(AudioEdit::SetCompressor {
                bus_id: bus.id.clone(),
                compressor: Some(CompressorPatch::whole(compressor)),
            });
        }
    });
    edit
}
