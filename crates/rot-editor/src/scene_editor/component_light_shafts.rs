//! **Light Shafts**: the rows under Fog in the Scene Display dialog, and a
//! Point or Spot Light's own switch in the Inspector.
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::{component_field, component_shadows};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::{
    DisplayProfile, Fog, LightKind, LightShafts, ShaftQuality, SHAFT_SCATTERING, SHAFT_STRENGTH,
};

fn quality_label(quality: ShaftQuality) -> Text {
    match quality {
        ShaftQuality::Low => Text::SceneFogShaftLow,
        ShaftQuality::Medium => Text::SceneFogShaftMedium,
        ShaftQuality::High => Text::SceneFogShaftHigh,
    }
}

/// The rows under Fog: the switch, and the rest while it is on.
pub(super) fn edit_fog_shafts(ui: &mut egui::Ui, shafts: &mut LightShafts) {
    component_shadows::tick_field(
        ui,
        &mut shafts.enabled,
        Text::LightShafts,
        Text::SceneFogShaftsTip,
    );
    if !shafts.enabled {
        return;
    }
    for (value, (low, high), speed, text, hint) in [
        (
            &mut shafts.strength,
            SHAFT_STRENGTH,
            0.05,
            Text::SceneFogShaftStrength,
            Text::SceneFogShaftStrengthTip,
        ),
        (
            &mut shafts.scattering,
            SHAFT_SCATTERING,
            0.01,
            Text::SceneFogShaftScattering,
            Text::SceneFogShaftScatteringTip,
        ),
    ] {
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            component_field::number(ui, value, text, speed, low..=high)
                .labelled_by(label)
                .on_hover_text(hint.plain());
        });
    }
    quality_row(
        ui,
        "fog-shaft-quality",
        (Text::SceneFogShaftQuality, Text::SceneFogShaftQualityTip),
        &mut shafts.quality,
    );
}

/// Low, Medium or High.
pub(super) fn quality_row(
    ui: &mut egui::Ui,
    salt: &str,
    (text, tip): (Text, Text),
    quality: &mut ShaftQuality,
) {
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let combo = egui::ComboBox::from_id_salt(salt)
            .selected_text(quality_label(*quality).plain())
            .show_ui(ui, |ui| {
                for choice in ShaftQuality::ALL {
                    let shown = quality_label(choice).plain();
                    if ui.selectable_value(quality, choice, shown).clicked() {
                        chosen = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, chosen);
        combo.response.labelled_by(label).on_hover_text(tip.plain());
        if chosen {
            component_field::note(ui, text);
        }
    });
}

/// Why a light's switch would show nothing in this scene, if it would not.
pub(in crate::scene_editor) fn hidden_by(
    display: DisplayProfile,
    fog: Option<&Fog>,
) -> Option<Text> {
    if display == DisplayProfile::LegacySdr {
        Some(Text::LightShaftsSurfaceHdrOnly)
    } else if !fog.is_some_and(|fog| fog.light_shafts.enabled) {
        Some(Text::LightShaftsNeedFog)
    } else {
        None
    }
}

/// A Point or Spot Light's switch, and why it shows nothing yet.
pub(in crate::scene_editor) fn light_field(
    ui: &mut egui::Ui,
    kind: &LightKind,
    on: &mut bool,
    hidden: Option<Text>,
) -> bool {
    if !kind.takes_light_shafts() {
        return false;
    }
    let changed = component_shadows::tick_field(ui, on, Text::LightShafts, Text::LightShaftsTip);
    if let Some(why) = hidden.filter(|_| *on) {
        ui.weak(why.plain());
    }
    changed
}

/// `scene_display_set`'s fog without `light_shafts` keeps the scene's.
pub(super) fn keep_in_fog(scene: Option<&Fog>, sent: &serde_json::Value, fog: &mut Option<Fog>) {
    if let (Some(had), Some(fog)) = (scene, fog) {
        if sent.get("light_shafts").is_none() {
            fog.light_shafts = had.light_shafts;
        }
    }
}

/// A light's switch, when an AI app replaces the light without naming it:
/// kept, as its cookie is.
pub(super) fn to_keep(object: &ObjectNode, fields: &serde_json::Value) -> Option<String> {
    if fields.get("light_shafts").is_some() || fields["type"] != "light" {
        return None;
    }
    let id = fields["id"].as_str()?;
    let on = object.components.iter().any(|part| {
        part.id == id
            && matches!(
                part.kind,
                Component::Light {
                    light_shafts: true,
                    ..
                }
            )
    });
    on.then(|| id.to_owned())
}

/// Turn the switch back on, if the light's new kind takes one.
pub(super) fn keep(object: &mut ObjectNode, id: &str) {
    for part in object.components.iter_mut().filter(|part| part.id == id) {
        if let Component::Light {
            kind, light_shafts, ..
        } = &mut part.kind
        {
            *light_shafts = kind.takes_light_shafts();
        }
    }
}

#[cfg(test)]
#[path = "component_light_shafts_tests.rs"]
mod tests;
