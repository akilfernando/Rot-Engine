//! The scene's **Wind** in the Scene Display dialog and through
//! `scene_display_set`: direction, strength and speed for Foliage with a
//! Wind Response.
use super::ComponentWorkspace;
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::wind::{Wind, MAX_SPEED, MAX_STRENGTH};
use rot_scene::SceneError;

/// The Scene Display dialog's Wind, as edited.
pub(super) struct WindDraft {
    /// What the scene held when the dialog opened.
    original: Option<Wind>,
    wind: Wind,
}

impl WindDraft {
    pub(super) fn new(value: Option<Wind>) -> Self {
        Self {
            original: value,
            wind: value.unwrap_or_default(),
        }
    }

    /// The scene value: unchanged values keep what was saved, and the
    /// defaults (calm) are not written.
    pub(super) fn value(&self) -> Option<Wind> {
        if self.wind == self.original.unwrap_or_default() {
            self.original
        } else {
            (self.wind != Wind::default()).then_some(self.wind)
        }
    }
}

/// **Wind Direction**, **Wind Strength** and **Wind Speed** rows.
pub(super) fn edit_wind(ui: &mut egui::Ui, draft: &mut WindDraft) {
    let wind = &mut draft.wind;
    let row = |ui: &mut egui::Ui,
               label: Text,
               hint: Text,
               value: &mut f32,
               speed: f64,
               range: std::ops::RangeInclusive<f32>,
               suffix: &str| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number_with_suffix(ui, value, label, speed, range, suffix)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    };
    row(
        ui,
        Text::WindDirection,
        Text::WindDirectionHint,
        &mut wind.direction,
        1.0,
        0.0..=360.0,
        "°",
    );
    row(
        ui,
        Text::WindStrength,
        Text::WindStrengthHint,
        &mut wind.strength,
        0.01,
        0.0..=MAX_STRENGTH,
        "",
    );
    row(
        ui,
        Text::WindSpeed,
        Text::WindSpeedHint,
        &mut wind.speed,
        0.05,
        0.0..=MAX_SPEED,
        "",
    );
}

impl ComponentWorkspace {
    /// Set the scene's Wind as one Undo step, and draw it at once.
    pub(super) fn commit_wind(
        &mut self,
        revision: u64,
        wind: Option<Wind>,
    ) -> Result<u64, SceneError> {
        let next = self.session.set_wind(revision, wind)?;
        if revision != next {
            if let Ok(preview) = &mut self.preview {
                preview.set_wind(wind);
            }
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
            self.observe_runtime();
            self.session.label_edit(revision, Text::SceneWind.plain());
        }
        Ok(next)
    }
}

/// `scene_display_set`'s `wind`: absent keeps the scene's, null is calm.
pub(super) fn wind_argument(
    current: Option<Wind>,
    value: Option<&serde_json::Value>,
) -> Result<Option<Wind>, (String, String)> {
    let invalid = |message: String| ("invalid_arguments".to_owned(), message);
    match value {
        None => Ok(current),
        Some(value) if value.is_null() => Ok(None),
        Some(value) => {
            let wind: Wind = serde_json::from_value(value.clone())
                .map_err(|error| invalid(format!("wind: {error}")))?;
            wind.validate()
                .map_err(|error| invalid(error.to_string()))?;
            Ok(Some(wind))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An AI app sets, reads and clears the Wind with `scene_display_set`,
    /// each change is one Undo step, and the Scene view draws it at once.
    #[cfg(unix)]
    #[test]
    fn mcp_sets_reads_and_clears_the_wind_with_undo() {
        use crate::workspace::Action;
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use serde_json::json;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::authored_empty("windy")).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let display = |editor: &mut ComponentWorkspace, value: serde_json::Value| {
            editor.ai_command(
                "scene",
                "scene_display_set",
                &json!({"expected_session_token":"scene",
                    "expected_revision":editor.session.revision().to_string(),
                    "wind":value}),
            )
        };
        for bad in [
            json!({"strength":1.5}),
            json!({"gust":1}),
            json!({"speed":"fast"}),
        ] {
            let refused = display(&mut editor, bad);
            assert_eq!(refused["error"]["code"], "invalid_arguments", "{refused}");
        }
        let set = display(&mut editor, json!({"direction":90, "strength":0.3}));
        assert_eq!(set["ok"], true, "{set}");
        let breeze = Wind {
            direction: 90.0,
            strength: 0.3,
            ..Wind::default()
        };
        assert_eq!(
            set["result"]["wind"],
            json!({"direction":90.0, "strength":0.3_f32})
        );
        assert_eq!(editor.session.scene().wind, Some(breeze));
        assert_eq!(editor.preview.as_ref().unwrap().scene().wind, Some(breeze));
        let cleared = display(&mut editor, serde_json::Value::Null);
        assert_eq!(cleared["result"]["wind"], serde_json::Value::Null);
        assert_eq!(editor.session.scene().wind, None);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().wind, Some(breeze));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene().wind, None);
        // Saved and reopened, the Wind is the scene file's.
        editor.command(Action::Redo);
        editor.session.save(&path).unwrap();
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene().wind,
            Some(breeze)
        );
    }

    #[test]
    fn untouched_drafts_keep_the_saved_value_and_calm_is_not_written() {
        let breeze = Wind {
            direction: 90.0,
            strength: 0.2,
            speed: 0.5,
        };
        assert_eq!(WindDraft::new(None).value(), None);
        assert_eq!(WindDraft::new(Some(breeze)).value(), Some(breeze));
        assert_eq!(
            WindDraft::new(Some(Wind::default())).value(),
            Some(Wind::default())
        );
        let mut draft = WindDraft::new(None);
        draft.wind.strength = 0.3;
        assert_eq!(
            draft.value(),
            Some(Wind {
                strength: 0.3,
                ..Wind::default()
            })
        );
        let mut draft = WindDraft::new(Some(breeze));
        draft.wind = Wind::default();
        assert_eq!(draft.value(), None);
    }

    #[test]
    fn the_wind_argument_is_checked() {
        use serde_json::json;
        let breeze = Some(Wind {
            strength: 0.4,
            ..Wind::default()
        });
        assert_eq!(wind_argument(breeze, None).unwrap(), breeze);
        assert_eq!(wind_argument(breeze, Some(&json!(null))).unwrap(), None);
        assert_eq!(
            wind_argument(None, Some(&json!({"strength":0.4}))).unwrap(),
            breeze
        );
        for bad in [
            json!({"strength":2}),
            json!({"gust":1}),
            json!({"speed":-1}),
            json!(3),
        ] {
            assert_eq!(
                wind_argument(None, Some(&bad)).unwrap_err().0,
                "invalid_arguments"
            );
        }
    }
}
