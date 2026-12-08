//! The Animation Player Inspector card: Clip, Play on Start, Loop and Speed.
use std::collections::BTreeMap;

use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::animation_clip::{AnimationPlayer, CLIP_EXTENSION};
use rot_scene::timeline::MAX_TIMELINE_SPEED;

/// A clip file's name as the Assets pane shows it: the file name without
/// its folder or `.anim.json`.
pub(in crate::scene_editor) fn clip_name(source: &str) -> &str {
    let name = source.rsplit('/').next().unwrap_or(source);
    name.strip_suffix(CLIP_EXTENSION).unwrap_or(name)
}

/// Clip, Play on Start, Loop and Speed.
pub(in crate::scene_editor) fn settings(
    ui: &mut egui::Ui,
    component_id: &str,
    player: &mut AnimationPlayer,
    clips: &BTreeMap<String, rot_assets::AnimationClipFile>,
) {
    ui_kit::property_row_with_label(ui, Text::AnimationPlayerClip.plain(), |ui, label| {
        let salt = format!("animation_player_clip_{component_id}");
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = if player.clip.is_empty() {
            Text::AnimationPlayerNoClip.plain()
        } else {
            clips
                .get(&player.clip)
                .map_or(Text::AnimationPlayerMissingClip.plain(), |file| {
                    clip_name(&file.source)
                })
        };
        let mut sorted: Vec<_> = clips.values().collect();
        sorted.sort_by(|a, b| a.source.cmp(&b.source));
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(player.clip.is_empty(), Text::AnimationPlayerNoClip.plain())
                    .clicked()
                {
                    player.clip.clear();
                    selected = true;
                    ui.close();
                }
                for file in sorted {
                    if ui
                        .selectable_label(player.clip == file.id, clip_name(&file.source))
                        .on_hover_text(&file.source)
                        .clicked()
                    {
                        player.clip.clone_from(&file.id);
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::AnimationPlayerClipHint.plain());
        if selected {
            component_field::note(ui, Text::AnimationPlayerClip);
        }
    });
    ui.checkbox(&mut player.play_on_start, Text::TimelinePlayOnStart.plain());
    ui.checkbox(&mut player.looping, Text::TimelineLoop.plain());
    ui_kit::property_row_with_label(ui, Text::NavSpeed.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut player.speed,
            Text::NavSpeed,
            0.01,
            0.0..=MAX_TIMELINE_SPEED,
        )
        .labelled_by(id)
        .on_hover_text(Text::AnimationPlayerSpeedHint.plain());
    });
}
