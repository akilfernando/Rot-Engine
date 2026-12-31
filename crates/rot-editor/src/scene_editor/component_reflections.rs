//! **Screen Reflections** under Post-processing in the Scene Display dialog.
use super::component_light_shafts::quality_row;
use crate::scene_editor::{component_field, component_shadows};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::post_effects::{post_field, PostKind};
use rot_scene::ScreenReflectionSettings;

/// The range a value has in the scene file.
fn range(name: &str) -> std::ops::RangeInclusive<f32> {
    match post_field(&format!("screen_reflections.{name}")).map(|field| field.kind) {
        Some(PostKind::Number { min, max }) => min..=max,
        _ => unreachable!("a number of Screen Reflections"),
    }
}

/// The switch, and the rest while it is on.
pub(super) fn edit(ui: &mut egui::Ui, reflections: &mut ScreenReflectionSettings) {
    component_shadows::tick_field(
        ui,
        &mut reflections.enabled,
        Text::ScenePostReflections,
        Text::ScenePostReflectionsHint,
    );
    if !reflections.enabled {
        return;
    }
    for (value, name, speed, text, hint) in [
        (
            &mut reflections.intensity,
            "intensity",
            0.01,
            Text::ScenePostReflectionIntensity,
            Text::ScenePostReflectionIntensityHint,
        ),
        (
            &mut reflections.distance,
            "distance",
            0.1,
            Text::ScenePostReflectionDistance,
            Text::ScenePostReflectionDistanceHint,
        ),
        (
            &mut reflections.roughness_limit,
            "roughness_limit",
            0.01,
            Text::ScenePostReflectionRoughness,
            Text::ScenePostReflectionRoughnessHint,
        ),
        (
            &mut reflections.thickness,
            "thickness",
            0.01,
            Text::ScenePostReflectionThickness,
            Text::ScenePostReflectionThicknessHint,
        ),
    ] {
        ui_kit::property_row_with_label(ui, text.plain(), |ui, label| {
            component_field::number(ui, value, text, speed, range(name))
                .labelled_by(label)
                .on_hover_text(hint.plain());
        });
    }
    quality_row(
        ui,
        "post-reflection-quality",
        (
            Text::ScenePostReflectionQuality,
            Text::ScenePostReflectionQualityHint,
        ),
        &mut reflections.quality,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts one frame of the rows shows.
    fn shown(reflections: &mut ScreenReflectionSettings) -> Vec<String> {
        let context = egui::Context::default();
        let output = context.run_ui(Default::default(), |ui| edit(ui, reflections));
        let texts = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        output.drop_without_applying_deltas();
        texts
    }

    #[test]
    fn the_rows_show_only_while_the_switch_is_on() {
        let rows = [
            Text::ScenePostReflectionIntensity,
            Text::ScenePostReflectionDistance,
            Text::ScenePostReflectionRoughness,
            Text::ScenePostReflectionThickness,
            Text::ScenePostReflectionQuality,
        ];
        let mut reflections = ScreenReflectionSettings::default();
        let off = shown(&mut reflections);
        reflections.enabled = true;
        let before = reflections;
        let on = shown(&mut reflections);
        for row in rows {
            assert!(!off.iter().any(|text| text == row.plain()));
            assert!(on.iter().any(|text| text == row.plain()), "{on:?}");
        }
        assert_eq!(reflections, before, "drawing the rows changes nothing");
    }
}
