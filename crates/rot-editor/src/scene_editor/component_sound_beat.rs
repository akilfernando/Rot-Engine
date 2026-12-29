//! A sound's Tempo, Beats in Bar and First Beat in its import settings.
//! Tap sets the tempo from the time between clicks of the button.
use crate::strings::Text;
use eframe::egui;
use rot_assets::{sound_beat, SoundBeat};

/// A tap this long after the last starts over; the tempo is saved after it.
const TAP_SECONDS: f64 = 2.0;
/// The tempo is worked out over this many taps.
const MAX_TAPS: usize = 9;

/// What the rows show before it is saved.
#[derive(Clone, Default)]
struct Draft {
    beat: Option<SoundBeat>,
    /// When Tap was clicked, in seconds.
    taps: Vec<f64>,
}

/// The rows, in the import settings' two column grid. Returns the beat to
/// save: a drag is saved when it ends, and taps when they stop.
pub(super) fn rows(ui: &mut egui::Ui, sound: &str, before: Option<SoundBeat>) -> Option<SoundBeat> {
    let mut has = before.is_some();
    let label = ui.label(Text::SoundBeat.plain());
    ui.checkbox(&mut has, "")
        .labelled_by(label.id)
        .on_hover_text(Text::SoundBeatHint.plain());
    ui.end_row();
    let memory = egui::Id::unique(("sound-beat-draft", sound));
    let Some(saved) = before.filter(|_| has) else {
        ui.data_mut(|data| data.remove::<Draft>(memory));
        return has.then(|| SoundBeat::new(120.0));
    };
    let mut draft = ui
        .data(|data| data.get_temp::<Draft>(memory))
        .unwrap_or_default();
    let mut value = draft.beat.unwrap_or(saved);
    let mut done = false;
    let mut number = |ui: &mut egui::Ui, text: Text, hint: Text, drag: egui::DragValue<'_>| {
        let label = ui.label(text.plain());
        ui.horizontal(|ui| {
            let response = ui
                .add(drag)
                .labelled_by(label.id)
                .on_hover_text(hint.plain());
            done |= response.drag_stopped() || response.lost_focus();
            response.changed()
        })
        .inner
    };
    let tempo = egui::DragValue::new(&mut value.tempo)
        .range(sound_beat::TEMPO_RANGE)
        .speed(0.1)
        .max_decimals(2);
    let mut changed = number(ui, Text::SoundTempo, Text::SoundTempoHint, tempo);
    ui.end_row();
    ui.label("");
    let tap = ui
        .button(Text::SoundTap.plain())
        .on_hover_text(Text::SoundTapHint.plain());
    ui.end_row();
    let bar = egui::DragValue::new(&mut value.beats_in_bar).range(sound_beat::BEATS_IN_BAR_RANGE);
    changed |= number(ui, Text::SoundBeatsInBar, Text::SoundBeatsInBarHint, bar);
    ui.end_row();
    let first = egui::DragValue::new(&mut value.first_beat)
        .range(0.0..=sound_beat::MAX_FIRST_BEAT_SECONDS)
        .speed(0.001)
        .max_decimals(4)
        .suffix(" s");
    changed |= number(ui, Text::SoundFirstBeat, Text::SoundFirstBeatHint, first);
    ui.end_row();

    let now = ui.input(|input| input.time);
    if tap.clicked() {
        if draft
            .taps
            .last()
            .is_some_and(|last| now - last > TAP_SECONDS)
        {
            draft.taps.clear();
        }
        draft.taps.push(now);
        if draft.taps.len() > MAX_TAPS {
            draft.taps.remove(0);
        }
        if let Some(tempo) = tapped_tempo(&draft.taps) {
            value.tempo = tempo;
            changed = true;
        }
    }
    if changed {
        draft.beat = Some(value);
    }
    if let Some(last) = draft.taps.last() {
        let left = last + TAP_SECONDS - now;
        if left > 0.0 {
            // Still tapping.
            done = false;
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(left));
        } else {
            draft.taps.clear();
            done = true;
        }
    }
    if done {
        ui.data_mut(|data| data.remove::<Draft>(memory));
        return Some(value);
    }
    ui.data_mut(|data| data.insert_temp(memory, draft));
    Some(saved)
}

/// The whole beats a minute nearest to the taps, from the second on.
fn tapped_tempo(taps: &[f64]) -> Option<f64> {
    let (first, last) = (taps.first()?, taps.last()?);
    let beats = taps.len() as f64 - 1.0;
    let tempo = (60.0 * beats / (last - first)).round();
    (beats > 0.0 && tempo.is_finite()).then(|| {
        tempo.clamp(
            *sound_beat::TEMPO_RANGE.start(),
            *sound_beat::TEMPO_RANGE.end(),
        )
    })
}

#[cfg(test)]
#[path = "component_sound_beat_tests.rs"]
mod tests;
