//! The Water component: Inspector fields, which components may sit beside
//! it, and Object > 3D Object > Water.
use super::{component_field, ComponentWorkspace};
use crate::scene_editor::component_workspace::component_inspector::AddComponent;
use crate::workspace::Action;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::water::Water;
use rot_scene::{SceneError, Transform};
use std::ops::RangeInclusive;

pub(in crate::scene_editor) fn fields(ui: &mut egui::Ui, value: &mut Water, legacy_display: bool) {
    let [x, z] = &mut value.size;
    for (label, side) in [(Text::WaterSizeX, x), (Text::WaterSizeZ, z)] {
        number(ui, label, side, 0.1, 0.01..=Water::MAX_SIZE);
    }
    ui_kit::with_row_tip(ui, Some(Text::WaterDepthHint.plain()), |ui| {
        let range = Water::MIN_DEPTH..=Water::MAX_DEPTH;
        measure(ui, Text::WaterDepth, &mut value.depth, 0.1, range, " m");
    });
    color(ui, Text::Color, &mut value.color);
    color(ui, Text::WaterDeepColor, &mut value.deep_color);
    number(
        ui,
        Text::WaterClarity,
        &mut value.clarity,
        0.05,
        Water::MIN_CLARITY..=Water::MAX_CLARITY,
    );
    number(
        ui,
        Text::WaterShoreFade,
        &mut value.shore_fade,
        0.01,
        0.0..=Water::MAX_SHORE_FADE,
    );
    number(ui, Text::WaterOpacity, &mut value.opacity, 0.01, 0.0..=1.0);
    number(
        ui,
        Text::WaterSmoothness,
        &mut value.smoothness,
        0.01,
        0.0..=1.0,
    );
    number(
        ui,
        Text::WaterWaveHeight,
        &mut value.wave_height,
        0.01,
        0.0..=Water::MAX_WAVE_HEIGHT,
    );
    number(
        ui,
        Text::WaterWaveLength,
        &mut value.wave_length,
        0.05,
        Water::MIN_WAVE_LENGTH..=Water::MAX_WAVE_LENGTH,
    );
    number(
        ui,
        Text::WaterWaveSpeed,
        &mut value.wave_speed,
        0.05,
        0.0..=Water::MAX_WAVE_SPEED,
    );
    number(
        ui,
        Text::WaterDirection,
        &mut value.direction,
        1.0,
        -Water::MAX_DIRECTION..=Water::MAX_DIRECTION,
    );
    number(
        ui,
        Text::WaterFoam,
        &mut value.foam,
        0.01,
        0.0..=Water::MAX_FOAM,
    );
    color(ui, Text::WaterFoamColor, &mut value.foam_color);
    number(
        ui,
        Text::WaterWhitecaps,
        &mut value.whitecaps,
        0.01,
        0.0..=1.0,
    );
    number(
        ui,
        Text::WaterBuoyancy,
        &mut value.buoyancy,
        0.01,
        0.0..=Water::MAX_BUOYANCY,
    );
    number(
        ui,
        Text::WaterDrag,
        &mut value.drag,
        0.05,
        0.0..=Water::MAX_DRAG,
    );
    underwater(ui, value);
    if legacy_display {
        ui.weak(Text::WaterSurfaceHdrOnly.plain());
    }
}

/// What a camera under the surface sees; the rest shows while it is on.
fn underwater(ui: &mut egui::Ui, value: &mut Water) {
    let label = Text::WaterUnderwater;
    if ui_kit::checkbox_row(ui, &mut value.underwater, label.plain())
        .on_hover_text(Text::WaterUnderwaterHint.plain())
        .changed()
    {
        component_field::note(ui, label);
    }
    if !value.underwater {
        return;
    }
    color_with_tip(
        ui,
        Text::WaterUnderwaterColor,
        Text::WaterUnderwaterColorHint,
        &mut value.underwater_color,
    );
    for (label, hint, number, speed, range, unit) in [
        (
            Text::WaterVisibility,
            Text::WaterVisibilityHint,
            &mut value.underwater_visibility,
            0.1,
            Water::MIN_VISIBILITY..=Water::MAX_VISIBILITY,
            " m",
        ),
        (
            Text::WaterDistortion,
            Text::WaterDistortionHint,
            &mut value.underwater_distortion,
            0.01,
            0.0..=1.0,
            "",
        ),
    ] {
        ui_kit::with_row_tip(ui, Some(hint.plain()), |ui| {
            measure(ui, label, number, speed, range, unit);
        });
    }
}

/// A number with its unit, its tip taken from the row.
fn measure(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut f32,
    speed: f64,
    range: RangeInclusive<f32>,
    unit: &str,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number_with_suffix(ui, value, label, speed, range, unit).labelled_by(id);
    });
}

fn number(ui: &mut egui::Ui, label: Text, value: &mut f32, speed: f64, range: RangeInclusive<f32>) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(label.plain());
    });
}

fn color(ui: &mut egui::Ui, label: Text, value: &mut [f32; 3]) {
    color_with_tip(ui, label, label, value);
}

fn color_with_tip(ui: &mut egui::Ui, label: Text, tip: Text, value: &mut [f32; 3]) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        let mut picked = *value;
        if ui
            .color_edit_button_rgb(&mut picked)
            .labelled_by(id)
            .on_hover_text(tip.plain())
            .changed()
        {
            *value = picked.map(|channel| channel.clamp(0.0, 1.0));
            component_field::note(ui, label);
        }
    });
}

/// Add Component offers Water only to an object without a renderer or
/// another Water, and no renderer to an object with Water.
pub(in crate::scene_editor) fn can_add(kind: &AddComponent, owner: &ObjectNode) -> bool {
    let has = |test: fn(&Component) -> bool| owner.components.iter().any(|part| test(&part.kind));
    match kind {
        AddComponent::Water => !has(|kind| {
            matches!(
                kind,
                Component::Water(_) | Component::MeshRenderer { .. } | Component::SpriteRenderer(_)
            )
        }),
        AddComponent::MeshRenderer | AddComponent::SpriteRenderer => {
            !has(|kind| matches!(kind, Component::Water(_)))
        }
        _ => true,
    }
}

impl ComponentWorkspace {
    /// Object > 3D Object > Water: a 20 by 20 surface at the origin, one
    /// Undo step. `None` when `action` is another command.
    pub(super) fn create_water(
        &mut self,
        action: Action,
        parent: Option<String>,
    ) -> Option<Result<String, SceneError>> {
        if action != Action::CreateWater {
            return None;
        }
        let transform = self.at_view_focus(parent.as_deref(), Transform::default(), [0.0; 3]);
        Some(
            self.fresh_object_ids(None, "water")
                .and_then(|(id, component_id)| {
                    self.insert_object(ObjectNode {
                        tags: Vec::new(),
                        layer: 0,
                        layer_generation: 0,
                        id,
                        name: action.label().into(),
                        enabled: true,
                        parent,
                        transform,
                        components: vec![AddComponent::Water.instance(component_id)],
                    })
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::ComponentWorkspace;
    use crate::workspace::{Action, Workspace};
    use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
    use rot_scene::water::Water;
    use rot_scene::{Scene, Session};
    use serde_json::json;

    fn editor(folder: &tempfile::TempDir) -> (ComponentWorkspace, std::path::PathBuf) {
        let path = folder.path().join("scene.scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("water")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        (editor, path)
    }

    fn stored(editor: &ComponentWorkspace) -> Option<Water> {
        editor
            .session
            .scene()
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::Water(water) => Some(water.clone()),
                _ => None,
            })
    }

    #[test]
    fn create_water_is_one_undo_step_with_a_20_by_20_surface() {
        let folder = tempfile::tempdir().unwrap();
        let (mut editor, _) = editor(&folder);
        let before = editor.session.scene().clone();
        editor.command(Action::CreateWater);
        let created = editor.session.scene().objects.last().unwrap().clone();
        assert_eq!(created.name, "Water");
        assert_eq!(stored(&editor).unwrap().size, [20.0, 20.0]);
        assert_eq!(stored(&editor).unwrap().buoyancy, 1.0, "floats bodies");
        assert_eq!(stored(&editor).unwrap().drag, 1.0);
        assert_eq!(stored(&editor).unwrap().foam, 0.15, "a foam line");
        assert!(stored(&editor).unwrap().underwater, "seen from below");
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
    }

    #[test]
    fn water_is_added_and_edited_through_mcp_with_undo() {
        let folder = tempfile::tempdir().unwrap();
        let (mut editor, path) = editor(&folder);
        let created = editor.ai_command(
            "session",
            // An empty object: water does not sit beside a mesh.
            "scene_group_create",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "object_id":"pond",
                "name":"Pond",
            }),
        );
        assert_eq!(created["ok"], true, "{created}");
        let before = editor.session.scene().clone();
        let edit = |editor: &mut ComponentWorkspace, operation: &str, id: &str, value| {
            let mut component = json!({"id":id, "enabled":true, "type":"water"});
            component
                .as_object_mut()
                .unwrap()
                .extend(serde_json::Value::as_object(&value).unwrap().clone());
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":operation, "object_id":"pond", "component":component}],
                }),
            )
        };
        let added = edit(&mut editor, "add", "pond-water", json!({}));
        assert_eq!(added["ok"], true, "{added}");
        assert_eq!(stored(&editor), Some(Water::default()));
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &before, "one Undo step");
        editor.command(Action::Redo);

        let changed = edit(
            &mut editor,
            "replace",
            "pond-water",
            json!({"wave_height":0.4, "direction":90.0, "opacity":0.5,
                   "clarity":5.0, "shore_fade":0.0, "buoyancy":0.8, "drag":2.5,
                   "foam":0.3, "foam_color":[0.9, 0.95, 0.8], "whitecaps":0.4,
                   "depth":3.0, "underwater":true, "underwater_color":[0.1, 0.2, 0.3],
                   "underwater_visibility":6.0, "underwater_distortion":0.0}),
        );
        assert_eq!(changed["ok"], true, "{changed}");
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"pond", "component_id":"pond-water"}),
        );
        let component = &inspected["result"]["component"];
        assert_eq!(component["type"], "water", "{inspected}");
        assert_eq!(component["wave_height"].as_f64().unwrap() as f32, 0.4);
        assert_eq!(component["clarity"].as_f64().unwrap() as f32, 5.0);
        assert_eq!(component["shore_fade"].as_f64().unwrap() as f32, 0.0);
        assert_eq!(component["buoyancy"].as_f64().unwrap() as f32, 0.8);
        assert_eq!(component["drag"].as_f64().unwrap() as f32, 2.5);
        assert_eq!(component["foam"].as_f64().unwrap() as f32, 0.3);
        assert_eq!(component["foam_color"][1].as_f64().unwrap() as f32, 0.95);
        assert_eq!(component["whitecaps"].as_f64().unwrap() as f32, 0.4);
        let stored_foam = stored(&editor).unwrap();
        assert_eq!(
            (
                stored_foam.foam,
                stored_foam.foam_color,
                stored_foam.whitecaps
            ),
            (0.3, [0.9, 0.95, 0.8], 0.4)
        );
        assert_eq!(component["depth"].as_f64(), Some(3.0));
        assert_eq!(component["underwater"], true);
        assert_eq!(component["underwater_visibility"].as_f64(), Some(6.0));
        assert_eq!(component["underwater_distortion"].as_f64(), Some(0.0));
        assert_eq!(stored_foam.underwater_color, [0.1, 0.2, 0.3]);
        let revision = editor.session.revision();
        for invalid in [
            json!({"opacity":2.0}),
            json!({"wave_length":0.0}),
            json!({"clarity":0.0}),
            json!({"shore_fade":20.0}),
            json!({"buoyancy":11.0}),
            json!({"drag":-1.0}),
            json!({"foam":11.0}),
            json!({"foam_color":[1.5, 1.0, 1.0]}),
            json!({"whitecaps":2.0}),
            json!({"depth":0.0}),
            json!({"underwater_color":[0.0, 0.0, 2.0]}),
            json!({"underwater_visibility":0.0}),
            json!({"underwater_distortion":1.5}),
        ] {
            let refused = edit(&mut editor, "replace", "pond-water", invalid);
            assert_eq!(refused["ok"], false, "{refused}");
        }
        let second = edit(&mut editor, "add", "pond-water-2", json!({}));
        assert_eq!(second["ok"], false, "one Water per object: {second}");
        assert_eq!(editor.session.revision(), revision);
        // Add Component hides a second Water and a renderer beside it.
        let pond = editor.session.scene().objects[0].clone();
        use super::super::component_inspector::AddComponent;
        assert!(!super::can_add(&AddComponent::Water, &pond));
        assert!(!super::can_add(&AddComponent::MeshRenderer, &pond));
        assert!(super::can_add(&AddComponent::Collider, &pond));
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(&path).unwrap().scene(),
            editor.session.scene()
        );
    }
}
