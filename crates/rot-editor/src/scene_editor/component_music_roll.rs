//! The one-bar piano roll. The grid has one tab stop and keeps arrow keys
//! local while focused. Pointer and keyboard use the same cell selection.
use crate::editor_theme;
use eframe::egui::{
    self, Align2, Color32, FontId, Key, Modifiers, Pos2, Rect, Stroke, StrokeKind, Vec2,
};
use rot_assets::music::{Note, Pattern, STEPS_PER_BAR as STEPS};

const PITCHES: u8 = 19;
const LABEL_WIDTH: f32 = 42.0;
const ROW_HEIGHT: f32 = 15.0;
const BEAT_HEIGHT: f32 = 18.0;

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    pub(super) pitch: u8,
    pub(super) step: u8,
    low: u8,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            pitch: 69,
            step: 0,
            low: 60,
        }
    }
}

impl Cursor {
    pub(super) fn change_octave(&mut self, higher: bool) {
        self.pitch = if higher {
            self.pitch.saturating_add(12).min(127)
        } else {
            self.pitch.saturating_sub(12)
        };
        self.low = if higher {
            self.low.saturating_add(12).min(128 - PITCHES)
        } else {
            self.low.saturating_sub(12)
        };
    }

    pub(super) fn note(self, pattern: &Pattern) -> Option<usize> {
        pattern.notes.iter().position(|note| {
            note.pitch == self.pitch
                && (note.start..note.start + note.duration).contains(&self.step)
        })
    }

    pub(super) fn caption(self) -> String {
        format!("{} · Step {}", pitch_name(self.pitch), self.step + 1)
    }

    fn keep_visible(&mut self) {
        if self.pitch < self.low {
            self.low = self.pitch;
        } else if self.pitch >= self.low + PITCHES {
            self.low = self.pitch + 1 - PITCHES;
        }
    }
}

fn pitch_name(pitch: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    format!(
        "{}{}",
        NAMES[usize::from(pitch % 12)],
        i16::from(pitch / 12) - 1
    )
}

/// Return true when the creator activated the selected cell.
pub(super) fn show(ui: &mut egui::Ui, pattern: &Pattern, cursor: &mut Cursor) -> bool {
    let size = Vec2::new(
        ui.available_width(),
        BEAT_HEIGHT + f32::from(PITCHES) * ROW_HEIGHT,
    );
    let (_, outer) = ui.allocate_space(size);
    let id = ui.make_persistent_id("piano-grid");
    let response = ui.interact(outer, id, egui::Sense::click());
    let grid = Rect::from_min_max(outer.min + egui::vec2(LABEL_WIDTH, BEAT_HEIGHT), outer.max);
    let cell_width = grid.width() / f32::from(STEPS);
    let key = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let mut toggle = false;
    let secondary = response.clicked_by(egui::PointerButton::Secondary);
    if response.clicked() || secondary {
        response.request_focus();
        if let Some(pointer) = response
            .interact_pointer_pos()
            .filter(|p| grid.contains(*p))
        {
            let column = ((pointer.x - grid.left()) / cell_width) as u8;
            let row = ((pointer.y - grid.top()) / ROW_HEIGHT) as u8;
            cursor.step = column.min(STEPS - 1);
            cursor.pitch = cursor.low + PITCHES - 1 - row.min(PITCHES - 1);
            toggle = cursor.note(pattern).is_some() == secondary;
        }
    }
    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        if key(Key::ArrowLeft) {
            cursor.step = cursor.step.saturating_sub(1);
        }
        if key(Key::ArrowRight) {
            cursor.step = (cursor.step + 1).min(STEPS - 1);
        }
        if key(Key::ArrowUp) {
            cursor.pitch = (cursor.pitch + 1).min(127);
        }
        if key(Key::ArrowDown) {
            cursor.pitch = cursor.pitch.saturating_sub(1);
        }
        toggle |= key(Key::Enter) || key(Key::Space);
        if key(Key::Delete) && cursor.note(pattern).is_some() {
            toggle = true;
        }
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
    }
    cursor.keep_visible();
    let note_state = if cursor.note(pattern).is_some() {
        "note"
    } else {
        "empty"
    };
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            response.enabled(),
            format!(
                "Piano roll, {}, {note_state}. Arrow keys move. Space toggles the note.",
                cursor.caption()
            ),
        )
    });
    paint(ui, outer, grid, cell_width, pattern, *cursor);
    editor_theme::paint_focus_ring(ui, &response);
    toggle
}

fn paint(
    ui: &egui::Ui,
    outer: Rect,
    grid: Rect,
    cell_width: f32,
    pattern: &Pattern,
    cursor: Cursor,
) {
    let visuals = ui.visuals();
    let painter = ui.painter();
    let row_rect = |row: u8| {
        let top = grid.top() + f32::from(row) * ROW_HEIGHT;
        Rect::from_min_max(
            Pos2::new(outer.left(), top),
            Pos2::new(grid.right(), top + ROW_HEIGHT),
        )
    };
    let line = Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color);
    let font = FontId::proportional(11.0);
    painter.rect_filled(outer, 0.0, visuals.extreme_bg_color);
    for row in 0..PITCHES {
        let pitch = cursor.low + PITCHES - 1 - row;
        let rect = row_rect(row);
        if matches!(pitch % 12, 1 | 3 | 6 | 8 | 10) {
            painter.rect_filled(rect, 0.0, visuals.faint_bg_color);
        }
        painter.hline(rect.x_range(), rect.bottom(), line);
        painter.text(
            rect.left_center() + egui::vec2(6.0, 0.0),
            Align2::LEFT_CENTER,
            pitch_name(pitch),
            font.clone(),
            visuals.text_color(),
        );
    }
    for step in 0..=STEPS {
        let x = grid.left() + f32::from(step) * cell_width;
        let beat = step % 4 == 0;
        let stroke = if beat {
            Stroke::new(
                1.0,
                visuals.widgets.inactive.fg_stroke.color.gamma_multiply(0.7),
            )
        } else {
            line
        };
        painter.vline(x, grid.y_range(), stroke);
        if beat && step < STEPS {
            painter.text(
                Pos2::new(x + 6.0, outer.top() + BEAT_HEIGHT / 2.0),
                Align2::LEFT_CENTER,
                (step / 4 + 1).to_string(),
                font.clone(),
                visuals.text_color(),
            );
        }
    }
    let note_rect = |pitch: u8, step: u8, duration: u8| {
        let row = row_rect(cursor.low + PITCHES - 1 - pitch);
        let left = grid.left() + f32::from(step) * cell_width;
        Rect::from_min_size(
            Pos2::new(left, row.top()),
            egui::vec2(f32::from(duration) * cell_width, ROW_HEIGHT),
        )
    };
    for &Note {
        pitch,
        start,
        duration,
        velocity: _,
    } in &pattern.notes
    {
        if (cursor.low..cursor.low + PITCHES).contains(&pitch) {
            painter.rect_filled(
                note_rect(pitch, start, duration).shrink(1.0),
                2.0,
                visuals.selection.bg_fill,
            );
        }
    }
    let cursor_stroke = Stroke::new(
        1.5,
        if visuals.dark_mode {
            Color32::WHITE
        } else {
            Color32::BLACK
        },
    );
    painter.rect_stroke(
        note_rect(cursor.pitch, cursor.step, 1).shrink(1.0),
        0.0,
        cursor_stroke,
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabbed_roll_moves_and_toggles_using_keyboard() {
        let ctx = egui::Context::default();
        let pattern = Pattern {
            id: "a".into(),
            name: "A".into(),
            notes: Vec::new(),
        };
        let mut cursor = Cursor::default();
        let mut frame = |key: Option<Key>| {
            let events = key
                .into_iter()
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect();
            let mut toggled = false;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    toggled = show(ui, &pattern, &mut cursor);
                },
            );
            output.textures_delta.clear();
            (cursor.pitch, cursor.step, toggled)
        };
        frame(None);
        frame(Some(Key::Tab));
        assert_eq!(frame(Some(Key::ArrowUp)), (70, 0, false));
        assert_eq!(frame(Some(Key::ArrowRight)), (70, 1, false));
        assert_eq!(frame(Some(Key::Space)), (70, 1, true));
    }

    #[test]
    fn piano_cursor_reaches_the_full_midi_range_and_selects_sustains() {
        let mut cursor = Cursor::default();
        for _ in 0..12 {
            cursor.change_octave(true);
        }
        assert_eq!((cursor.pitch, cursor.low), (127, 128 - PITCHES));
        let pattern = Pattern {
            id: "a".into(),
            name: "A".into(),
            notes: vec![Note {
                pitch: 127,
                start: 2,
                duration: 3,
                velocity: 90,
            }],
        };
        cursor.step = 4;
        assert_eq!(cursor.note(&pattern), Some(0));
        cursor.step = 5;
        assert_eq!(cursor.note(&pattern), None);
        for _ in 0..12 {
            cursor.change_octave(false);
        }
        assert_eq!((cursor.pitch, cursor.low), (0, 0));
    }
}
