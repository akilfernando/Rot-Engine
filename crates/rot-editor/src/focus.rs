//! Keyboard focus helpers shared by every panel.

use eframe::egui;

// Keyboard focus is per window, and egui's data store is shared by all of
// them, so each window keeps its own entries.
fn last_id(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique("rot_last_focused_widget").with(ctx.viewport_id())
}

fn pending_id(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique("rot_focus_scroll_pending").with(ctx.viewport_id())
}

fn move_on_id(ctx: &egui::Context) -> egui::Id {
    egui::Id::unique("rot_focus_move_on").with(ctx.viewport_id())
}

/// Move focus one stop forward at the start of the next frame. (egui clears
/// a focus move made late in a frame, so it is replayed here.)
pub fn move_on_next_frame(ctx: &egui::Context) {
    let move_on = move_on_id(ctx);
    ctx.data_mut(|data| data.insert_temp(move_on, true));
    ctx.request_repaint();
}

/// Notice when keyboard focus moved to another widget. Call once at the start
/// of each frame; [`scroll_focus_into_view`] then scrolls it into view.
pub fn track_focus(ctx: &egui::Context) {
    // Ids first: reading the window while `data` is locked would deadlock.
    let (move_on, last, pending) = (move_on_id(ctx), last_id(ctx), pending_id(ctx));
    if ctx
        .data_mut(|data| data.remove_temp::<bool>(move_on))
        .is_some()
    {
        ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::Next));
    }
    let focused = ctx.memory(|memory| memory.focused());
    let previous = ctx.data(|data| data.get_temp::<egui::Id>(last));
    if focused == previous {
        return;
    }
    ctx.data_mut(|data| {
        data.remove::<egui::Id>(last);
        data.remove::<egui::Id>(pending);
        if let Some(id) = focused {
            data.insert_temp(last, id);
            data.insert_temp(pending, id);
        }
    });
}

/// Call first thing inside a scroll area's contents. If focus just moved to a
/// widget in this column, scroll it into view, so Tab never lands on a control
/// the creator cannot see. (egui only honours scroll requests made from
/// inside the scroll area.)
pub fn scroll_focus_into_view(ui: &mut egui::Ui) {
    let pending = pending_id(ui.ctx());
    let Some(id) = ui.data(|data| data.get_temp::<egui::Id>(pending)) else {
        return;
    };
    let Some(response) = ui.ctx().read_response(id) else {
        return;
    };
    let column = ui.max_rect().x_range();
    if response.layer_id != ui.layer_id()
        || response.rect.max.x <= column.min
        || response.rect.min.x >= column.max
    {
        return;
    }
    ui.data_mut(|data| data.remove::<egui::Id>(pending));
    ui.scroll_to_rect(response.rect, None);
}

#[cfg(test)]
mod tests {
    use super::{egui, scroll_focus_into_view, track_focus};

    fn tab() -> egui::Event {
        egui::Event::Key {
            key: egui::Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Tab through a short scroll area of buttons; the focused button must
    /// end up inside the visible area.
    #[test]
    fn tab_scrolls_the_focused_control_into_view() {
        let ctx = egui::Context::default();
        let mut events = Vec::new();
        let mut last_rect = egui::Rect::NOTHING;
        let mut clip = egui::Rect::NOTHING;
        for frame in 0..80 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(200.0, 120.0),
                )),
                time: Some(f64::from(frame) * 0.1),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                track_focus(ui.ctx());
                egui::ScrollArea::vertical()
                    .max_height(80.0)
                    .show(ui, |ui| {
                        scroll_focus_into_view(ui);
                        clip = ui.clip_rect();
                        for row in 0..20 {
                            let response = ui.button(format!("Row {row}"));
                            if response.has_focus() {
                                last_rect = response.rect;
                            }
                        }
                    });
            });
            output.textures_delta.clear();
            // Press Tab every fourth frame so focus and scrolling can settle.
            if frame % 4 == 0 && frame < 60 {
                events.push(tab());
            }
        }
        assert!(last_rect.is_positive(), "a row received focus");
        assert!(
            clip.contains_rect(last_rect),
            "focused row {last_rect:?} is outside the visible area {clip:?}"
        );
    }
}
