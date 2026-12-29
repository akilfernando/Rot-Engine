//! Inspector rows for a Light 2D, and the Lit switch of a Sprite Renderer and
//! a Tilemap with what is missing while nothing lights them.
use super::component_field;
use super::component_particles::{choice, number};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use rot_scene::light_2d::{Light2d, Light2dKind};
use rot_scene::sorting_layers::SortingLayers;

pub(in crate::scene_editor) const KINDS: [(Light2dKind, Text); 2] = [
    (Light2dKind::Global, Text::Light2dGlobal),
    (Light2dKind::Point, Text::Light2dPoint),
];

pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    light: &mut Light2d,
    layers: &SortingLayers,
) {
    let tip = |ui: &mut egui::Ui, hint: Text, row: &mut dyn FnMut(&mut egui::Ui)| {
        ui_kit::with_row_tip(ui, Some(hint.plain()), row);
    };
    tip(ui, Text::Light2dKindHint, &mut |ui| {
        choice(ui, Text::Light2dKind, &mut light.kind, false, &KINDS);
    });
    ui_kit::property_row_with_label(ui, Text::UiColor.plain(), |ui, row| {
        // The button can round a colour it only draws.
        let mut picked = light.color;
        if ui
            .color_edit_button_rgb(&mut picked)
            .labelled_by(row)
            .on_hover_text(Text::Light2dColorHint.plain())
            .changed()
        {
            light.color = picked.map(|channel| channel.clamp(0.0, 1.0));
            component_field::note(ui, Text::UiColor);
        }
    });
    tip(ui, Text::Light2dIntensityHint, &mut |ui| {
        let range = Light2d::INTENSITY;
        let value = &mut light.intensity;
        number(ui, Text::Intensity, value, 0.02, range, false, "");
    });
    if light.kind == Light2dKind::Point {
        tip(ui, Text::Light2dInnerRadiusHint, &mut |ui| {
            let range = 0.0..=light.outer_radius;
            let value = &mut light.inner_radius;
            number(ui, Text::Light2dInnerRadius, value, 0.02, range, false, "");
        });
        tip(ui, Text::Light2dOuterRadiusHint, &mut |ui| {
            let range = Light2d::OUTER_RADIUS;
            let value = &mut light.outer_radius;
            number(ui, Text::Light2dOuterRadius, value, 0.02, range, false, "");
        });
        light.inner_radius = light.inner_radius.min(light.outer_radius);
        tip(ui, Text::Light2dAngleHint, &mut |ui| {
            let range = Light2d::ANGLE;
            let value = &mut light.angle;
            number(ui, Text::Light2dAngle, value, 0.5, range, false, "°");
        });
    }
    layer_ticks(ui, light, layers);
    tip(ui, Text::Light2dOrderHint, &mut |ui| {
        let lowest = *Light2d::ORDER.start()..=light.max_order;
        let value = &mut light.min_order;
        number(ui, Text::Light2dMinOrder, value, 0.05, lowest, false, "");
        let highest = light.min_order..=*Light2d::ORDER.end();
        let value = &mut light.max_order;
        number(ui, Text::Light2dMaxOrder, value, 0.05, highest, false, "");
    });
}

/// One tick for each Sorting Layer. All of them are stored as none, so a
/// layer added later is lit too; the last one ticked stays.
fn layer_ticks(ui: &mut egui::Ui, light: &mut Light2d, layers: &SortingLayers) {
    let all = layers.layers();
    // A layer the project no longer has draws on Default.
    let default = rot_scene::sorting_layers::DEFAULT_SORTING_LAYER;
    let stored: Vec<u32> = (light.sorting_layers.iter())
        .map(|id| layers.get(*id).map_or(default, |layer| layer.id))
        .collect();
    let ticked = |id: u32| stored.is_empty() || stored.contains(&id);
    let count = all.iter().filter(|layer| ticked(layer.id)).count();
    let mut change = None;
    let text = Text::SortingLayers;
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        ui.vertical(|ui| {
            for layer in all {
                let mut lit = ticked(layer.id);
                let tick = ui
                    .push_id(("light-2d-layer", layer.id), |ui| {
                        let free = !lit || count > 1;
                        ui.add_enabled(free, egui::Checkbox::new(&mut lit, &layer.name))
                    })
                    .inner
                    .labelled_by(label)
                    .on_hover_text(Text::Light2dLayersHint.plain())
                    .on_disabled_hover_text(Text::Light2dLastLayerHint.plain());
                if tick.changed() {
                    change = Some(layer.id);
                }
            }
        });
    });
    let Some(changed) = change else {
        return;
    };
    let next: Vec<u32> = (all.iter().map(|layer| layer.id))
        .filter(|id| ticked(*id) != (*id == changed))
        .collect();
    light.sorting_layers = if next.len() == all.len() {
        Vec::new()
    } else {
        next
    };
    component_field::note(ui, text);
}

/// The Lit switch of a Sprite Renderer or Tilemap.
pub(in crate::scene_editor) fn lit_field(ui: &mut egui::Ui, lit: &mut bool) {
    ui_kit::with_row_tip(ui, Some(Text::SpriteLitHint.plain()), |ui| {
        if ui_kit::checkbox_row(ui, lit, Text::SpriteLit.plain()).changed() {
            component_field::note(ui, Text::SpriteLit);
        }
    });
}

/// Say that nothing lights a Lit draw. `objects` are the open scenes' and
/// `reached` what of it draws; None says nothing, as in Prefab Mode, where
/// it shows its own colours.
pub(in crate::scene_editor) fn dark_hint(
    ui: &mut egui::Ui,
    lit: bool,
    objects: Option<&[ObjectNode]>,
    layers: &SortingLayers,
    sort_keys: impl IntoIterator<Item = i32>,
) {
    let Some(objects) = objects.filter(|_| lit) else {
        return;
    };
    let lights = rot_scene::light_2d::enabled_lights(objects, layers);
    let reached = (sort_keys.into_iter())
        .any(|key| (lights.iter()).any(|reach| rot_scene::light_2d::reaches(reach, key)));
    if !reached {
        ui.weak(Text::SpriteDarkHint.plain());
    }
}
