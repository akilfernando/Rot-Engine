//! Inspector controls for a Mesh Renderer's shadow casting and Static flag,
//! for shadow softness and for a Light's Affects Layers.
use super::combo_focus::ComboFocus;
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::CastShadows;

pub(super) fn cast_shadows_label(mode: CastShadows) -> Text {
    match mode {
        CastShadows::On => Text::CastShadowsOn,
        CastShadows::Off => Text::CastShadowsOff,
        CastShadows::ShadowsOnly => Text::CastShadowsOnly,
    }
}

/// The Mesh Renderer's **Cast Shadows** dropdown.
pub(super) fn cast_shadows_field(ui: &mut egui::Ui, mode: &mut CastShadows) -> bool {
    let before = *mode;
    ui_kit::property_row_with_label(ui, Text::CastShadows.plain(), |ui, label| {
        let salt = "mesh-cast-shadows";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let combo = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(cast_shadows_label(*mode).plain())
            .show_ui(ui, |ui| {
                for choice in CastShadows::ALL {
                    if ui
                        .selectable_value(mode, choice, cast_shadows_label(choice).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &combo.response, chosen);
        combo
            .response
            .labelled_by(label)
            .on_hover_text(Text::CastShadowsHint.plain());
    });
    if before != *mode {
        component_field::note(ui, Text::CastShadows);
    }
    before != *mode
}

/// The Mesh Renderer's **Static** checkbox.
pub(super) fn static_field(ui: &mut egui::Ui, is_static: &mut bool) -> bool {
    tick_field(ui, is_static, Text::MeshStatic, Text::MeshStaticHint)
}

/// A property row with one checkbox.
pub(super) fn tick_field(ui: &mut egui::Ui, value: &mut bool, text: Text, hint: Text) -> bool {
    let before = *value;
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        let response = ui.checkbox(value, "").labelled_by(label);
        #[cfg(test)]
        component_field::remember_test_field(ui, text, response.id);
        let (enabled, selected) = (response.enabled(), *value);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, selected, text.plain())
        });
        response.on_hover_text(hint.plain());
    });
    if before != *value {
        component_field::note(ui, text);
    }
    before != *value
}

/// A light's shadow **Softness**, from 0 (sharp) to 1.
pub(super) fn softness_field(ui: &mut egui::Ui, softness: &mut f32) -> bool {
    let before = *softness;
    ui_kit::property_row_with_label(ui, Text::ShadowSoftness.plain(), |ui, label| {
        component_field::number(ui, softness, Text::ShadowSoftness, 0.01, 0.0..=1.0)
            .labelled_by(label)
            .on_hover_text(Text::ShadowSoftnessHint.plain());
    });
    before != *softness
}

#[cfg(test)]
fn affects_tick_id(layer: u8) -> egui::Id {
    egui::Id::unique("light-affects-tick").with(layer)
}

/// The id of a layer's Affects Layers tick in the last frame, for tests.
#[cfg(test)]
pub(super) fn affects_tick(ctx: &egui::Context, layer: u8) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(affects_tick_id(layer)))
}

/// A Light's **Affects Layers**: one tick for each named project layer,
/// ticked while the light reaches its objects, as Culling Layers are on a
/// Camera. Unnamed layers stay lit, so a layer added later is ticked.
pub(super) fn affects_layers_field(
    ui: &mut egui::Ui,
    affects: &mut u32,
    settings: &rot_scene::physics_settings::PhysicsSettings,
) -> bool {
    let before = *affects;
    let text = Text::LightAffectsLayers;
    ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
        ui.vertical(|ui| {
            for layer in 0..rot_scene::physics_settings::LAYER_COUNT as u8 {
                let Some(name) = settings.name(layer) else {
                    continue;
                };
                let bit = 1u32 << layer;
                let mut lit = *affects & bit != 0;
                let tick = ui
                    .push_id(("light-affects", layer), |ui| ui.checkbox(&mut lit, name))
                    .inner
                    .labelled_by(label)
                    .on_hover_text(Text::LightAffectsLayersHint.plain());
                #[cfg(test)]
                ui.data_mut(|data| data.insert_temp(affects_tick_id(layer), tick.id));
                if tick.changed() {
                    *affects ^= bit;
                }
            }
        });
    });
    if *affects != before {
        component_field::note(ui, text);
    }
    *affects != before
}

/// A Light's Affects Layers, when an AI app replaces the light without
/// naming them: kept, as a Camera's Culling Layers are.
pub(super) fn light_layers_to_keep(
    object: &rot_scene::component_scene::ObjectNode,
    fields: &serde_json::Value,
) -> Option<(String, u32)> {
    if fields.get("affects_layers").is_some() || fields["type"] != "light" {
        return None;
    }
    let id = fields["id"].as_str()?;
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            rot_scene::component_scene::Component::Light { affects_layers, .. }
                if component.id == id =>
            {
                Some((id.to_owned(), *affects_layers))
            }
            _ => None,
        })
}

pub(super) fn keep_light_layers(
    object: &mut rot_scene::component_scene::ObjectNode,
    (id, kept): (String, u32),
) {
    for component in &mut object.components {
        if let rot_scene::component_scene::Component::Light { affects_layers, .. } =
            &mut component.kind
        {
            if component.id == id {
                *affects_layers = kept;
            }
        }
    }
}

/// The Shadow Distance a cleared Automatic box starts from, in metres.
const FIRST_SHADOW_DISTANCE: f32 = 60.0;

/// The Scene Display dialog's Shadow Distance, as typed.
pub(super) struct ShadowDistanceDraft {
    automatic: bool,
    metres: String,
}

impl ShadowDistanceDraft {
    pub(super) fn new(value: Option<f32>) -> Self {
        Self {
            automatic: value.is_none(),
            metres: format!("{}", value.unwrap_or(FIRST_SHADOW_DISTANCE)),
        }
    }

    pub(super) fn value(&self) -> Result<Option<f32>, Text> {
        if self.automatic {
            return Ok(None);
        }
        let metres = self
            .metres
            .trim()
            .parse::<f32>()
            .map_err(|_| Text::ShadowDistanceInvalid)?;
        rot_scene::validate_shadow_distance(Some(metres))
            .map(|()| Some(metres))
            .map_err(|_| Text::ShadowDistanceInvalid)
    }
}

/// **Shadow Distance**: an **Automatic** box and the metres when it is clear.
pub(super) fn edit_shadow_distance(ui: &mut egui::Ui, draft: &mut ShadowDistanceDraft) {
    ui_kit::property_row_with_label(ui, Text::ShadowDistance.plain(), |ui, label| {
        ui.horizontal(|ui| {
            let automatic = ui
                .checkbox(&mut draft.automatic, Text::ShadowDistanceAuto.plain())
                .on_hover_text(Text::ShadowDistanceAutoHint.plain());
            if automatic.changed() {
                component_field::note(ui, Text::ShadowDistance);
            }
            if !draft.automatic {
                let before = draft.metres.clone();
                let width = ui.available_width();
                let _field = component_field::text(ui, &mut draft.metres, |field| {
                    field.char_limit(16).desired_width(width)
                })
                .labelled_by(label)
                .on_hover_text(Text::ShadowDistanceHint.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ShadowDistance, _field.id);
                if draft.metres != before {
                    component_field::note(ui, Text::ShadowDistance);
                }
            }
        });
    });
}

/// What a Mesh Renderer replaced through MCP keeps, as it keeps its LODs:
/// its Cast Shadows when `cast_shadows` is omitted, its Static flag when
/// `static` is, its Cross-Fade when `cross_fade` is and its blend shape
/// weights when `shapes` is.
pub(super) struct KeptRenderer {
    id: String,
    cast_shadows: Option<CastShadows>,
    is_static: Option<bool>,
    cross_fade: Option<bool>,
    shapes: Option<rot_scene::ShapeWeights>,
}

pub(super) fn renderer_to_keep(
    object: &rot_scene::component_scene::ObjectNode,
    fields: &serde_json::Value,
) -> Option<KeptRenderer> {
    if fields["type"] != "mesh_renderer" {
        return None;
    }
    let keep_casting = fields.get("cast_shadows").is_none();
    let keep_static = fields.get("static").is_none();
    let keep_fade = fields.get("cross_fade").is_none();
    let keep_shapes = fields.get("shapes").is_none();
    if !keep_casting && !keep_static && !keep_fade && !keep_shapes {
        return None;
    }
    let id = fields["id"].as_str()?;
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            rot_scene::component_scene::Component::MeshRenderer {
                cast_shadows,
                is_static,
                cross_fade,
                shapes,
                ..
            } if component.id == id => Some(KeptRenderer {
                id: id.to_owned(),
                cast_shadows: keep_casting.then_some(*cast_shadows),
                is_static: keep_static.then_some(*is_static),
                cross_fade: keep_fade.then_some(*cross_fade),
                shapes: keep_shapes.then(|| shapes.clone()),
            }),
            _ => None,
        })
}

pub(super) fn keep_renderer(
    object: &mut rot_scene::component_scene::ObjectNode,
    mut kept: KeptRenderer,
) {
    for component in &mut object.components {
        if let rot_scene::component_scene::Component::MeshRenderer {
            cast_shadows,
            is_static,
            cross_fade,
            shapes,
            ..
        } = &mut component.kind
        {
            if component.id == kept.id {
                if let Some(mode) = kept.cast_shadows {
                    *cast_shadows = mode;
                }
                if let Some(value) = kept.is_static {
                    *is_static = value;
                }
                if let Some(value) = kept.cross_fade {
                    *cross_fade = value;
                }
                if let Some(weights) = kept.shapes.take() {
                    *shapes = weights;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_distance_draft_reads_automatic_metres_and_rejects_out_of_range() {
        let automatic = ShadowDistanceDraft::new(None);
        assert_eq!(automatic.value(), Ok(None));
        let mut draft = ShadowDistanceDraft::new(Some(10.0));
        assert_eq!(draft.value(), Ok(Some(10.0)));
        for bad in ["", "0.5", "1001", "far", "NaN"] {
            draft.metres = bad.into();
            assert_eq!(draft.value(), Err(Text::ShadowDistanceInvalid), "{bad}");
        }
        draft.automatic = true;
        assert_eq!(draft.value(), Ok(None));
    }
}
