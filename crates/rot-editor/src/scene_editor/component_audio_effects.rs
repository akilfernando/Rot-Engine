//! A bus's equaliser, compressor and reverb and echo tuning on the Audio
//! page. Each control commits one edit, so each is one Undo step.
use super::{AudioEdit, CompressorPatch, DuckPatch, EqPatch, EFFECTS_INDENT};
use crate::{scene_editor::component_field, strings::Text};
use eframe::egui;
use rot_scene::audio_mixer::{
    AudioBus, BusCompressor, BusDuck, BusEq, COMPRESSOR_ATTACK_RANGE, COMPRESSOR_MAKEUP_RANGE,
    COMPRESSOR_RATIO_RANGE, COMPRESSOR_RELEASE_RANGE, COMPRESSOR_THRESHOLD_RANGE,
    DUCK_AMOUNT_RANGE, DUCK_ATTACK_RANGE, DUCK_RELEASE_RANGE, DUCK_THRESHOLD_RANGE,
    ECHO_FEEDBACK_RANGE, ECHO_TIME_RANGE, EQ_FREQUENCY_RANGE, EQ_GAIN_RANGE, EQ_WIDTH_RANGE,
    MASTER_BUS, REVERB_TUNING_RANGE,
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

/// One effect's controls: across the Audio page, or down a narrow strip of
/// the Audio Mixer.
fn block<R>(ui: &mut egui::Ui, narrow: bool, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if narrow {
        return ui.vertical(body).inner;
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_space(EFFECTS_INDENT);
        body(ui)
    })
    .inner
}

/// Controls that stay on one line of a [`block`].
fn line<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if ui.layout().is_vertical() {
        ui.horizontal(body).inner
    } else {
        body(ui)
    }
}

/// Draw `field` for `value`; returns the new value once it is committed.
fn number(ui: &mut egui::Ui, field: Field, value: f32) -> Option<f32> {
    line(ui, |ui| number_field(ui, field, value))
}

fn number_field(ui: &mut egui::Ui, field: Field, value: f32) -> Option<f32> {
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
    narrow: bool,
) -> Option<AudioEdit> {
    if bus.reverb <= 0.0 {
        return None;
    }
    block(ui, narrow, |ui| {
        let size = number(
            ui,
            Field {
                label: Some(if narrow {
                    Text::AudioReverbSizeName
                } else {
                    Text::AudioReverbSize
                }),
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
                label: Some(if narrow {
                    Text::AudioReverbDampingName
                } else {
                    Text::AudioReverbDamping
                }),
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
}

/// Echo Time and Feedback, on a line of their own while the echo is on.
pub(in crate::scene_editor) fn echo_tuning(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    narrow: bool,
) -> Option<AudioEdit> {
    if bus.echo <= 0.0 {
        return None;
    }
    block(ui, narrow, |ui| {
        let time_ms = number(
            ui,
            Field {
                label: Some(if narrow {
                    Text::AudioEchoTimeName
                } else {
                    Text::AudioEchoTime
                }),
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
                label: Some(if narrow {
                    Text::AudioEchoFeedbackName
                } else {
                    Text::AudioEchoFeedback
                }),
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
}

/// The equaliser's box, and its three bands while it is on.
pub(in crate::scene_editor) fn eq_controls(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    narrow: bool,
) -> Option<AudioEdit> {
    let mut edit = None;
    block(ui, narrow, |ui| {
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
            line(ui, |ui| {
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
            });
        }
        let field = Field {
            label: narrow.then_some(Text::AudioEqWidthName),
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
    narrow: bool,
) -> Option<AudioEdit> {
    let mut edit = None;
    block(ui, narrow, |ui| {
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

/// The bus this one ducks under, chosen from the others (not Master), and
/// the Duck's settings while it has one. Each change is one edit.
pub(in crate::scene_editor) fn duck_controls(
    ui: &mut egui::Ui,
    bus: &AudioBus,
    buses: &[AudioBus],
) -> Option<AudioEdit> {
    if bus.id == MASTER_BUS {
        return None;
    }
    let mut edit = None;
    ui.horizontal_wrapped(|ui| {
        ui.add_space(EFFECTS_INDENT);
        ui.label(Text::AudioDuck.plain())
            .on_hover_text(Text::AudioDuckHelp.plain());
        let current = bus.duck.as_ref().map(|duck| duck.listen_to.as_str());
        let shown = current.map_or(Text::AudioDuckNone.plain(), |id| {
            buses
                .iter()
                .find(|other| other.id == id)
                .map_or(id, |other| other.name.as_str())
        });
        let mut chosen = current.map(str::to_owned);
        let response = egui::ComboBox::from_id_salt("duck-under")
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, None, Text::AudioDuckNone.plain());
                for other in buses
                    .iter()
                    .filter(|other| other.id != bus.id && other.id != MASTER_BUS)
                {
                    ui.selectable_value(&mut chosen, Some(other.id.clone()), &other.name);
                }
            })
            .response;
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ComboBox, true, Text::AudioDuck.plain())
        });
        response.on_hover_text(Text::AudioDuckHelp.plain());
        if chosen.as_deref() != current {
            edit = Some(AudioEdit::SetDuck {
                bus_id: bus.id.clone(),
                duck: chosen.map(|listen_to| {
                    DuckPatch::whole(BusDuck {
                        listen_to,
                        ..bus.duck.clone().unwrap_or_else(|| BusDuck::under(""))
                    })
                }),
            });
        }
        let Some(current) = &bus.duck else {
            return;
        };
        let mut duck = current.clone();
        let fields = [
            (
                Text::AudioThreshold,
                Text::AudioDuckThresholdName,
                Text::AudioDuckThresholdHelp,
                &mut duck.threshold_db,
                0.5,
                DUCK_THRESHOLD_RANGE,
                " dB",
            ),
            (
                Text::AudioDuckAmount,
                Text::AudioDuckAmountName,
                Text::AudioDuckAmountHelp,
                &mut duck.amount_db,
                0.5,
                DUCK_AMOUNT_RANGE,
                " dB",
            ),
            (
                Text::AudioAttack,
                Text::AudioDuckAttackName,
                Text::AudioDuckAttackHelp,
                &mut duck.attack_ms,
                5.0,
                DUCK_ATTACK_RANGE,
                " ms",
            ),
            (
                Text::AudioRelease,
                Text::AudioDuckReleaseName,
                Text::AudioDuckReleaseHelp,
                &mut duck.release_ms,
                10.0,
                DUCK_RELEASE_RANGE,
                " ms",
            ),
        ];
        for (label, name, help, value, step, range, suffix) in fields {
            let field = Field {
                label: Some(label),
                name: name.plain(),
                help,
                step,
                range,
                suffix,
            };
            if let Some(typed) = number(ui, field, *value) {
                *value = typed;
            }
        }
        if &duck != current && edit.is_none() {
            edit = Some(AudioEdit::SetDuck {
                bus_id: bus.id.clone(),
                duck: Some(DuckPatch::whole(duck)),
            });
        }
    });
    edit
}
