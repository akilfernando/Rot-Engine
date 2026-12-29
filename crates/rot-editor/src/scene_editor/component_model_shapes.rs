//! A model's blend shapes in the asset Inspector: the model drawn from the
//! front, with a slider for each shape. The weights only move this preview;
//! they start at the model's own and nothing is saved.
use super::ComponentWorkspace;
use crate::{scene_editor::component_shapes, strings::Text};
use eframe::egui;
use rot_scene::component_scene::{Component, Geometry, TransformCameraPose};
use rot_scene::{SceneDrawFrame, SceneError, ShapeWeights};
use std::collections::BTreeSet;

const ASPECT: f32 = 4.0 / 3.0;

#[derive(Default)]
pub(in crate::scene_editor) struct Preview {
    navigation: rot_render::NavigationOptions,
    /// The model and the hash of the file the weights belong to.
    model: Option<(String, String)>,
    /// The names of the model's shapes, in the order of its meshes.
    names: Vec<String>,
    /// The weights the model starts with and those the sliders set.
    rest: ShapeWeights,
    weights: ShapeWeights,
    /// The weights last drawn and their scene.
    built: Option<(ShapeWeights, SceneDrawFrame, TransformCameraPose)>,
}

impl ComponentWorkspace {
    /// The selected model's **Blend Shapes**, when it has some.
    pub(super) fn model_shape_controls(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.asset_browser.selected.clone() else {
            return;
        };
        let Some(model) = self.assets.as_ref().and_then(|store| store.model(&id)) else {
            return;
        };
        let current = (id.clone(), model.hash.clone());
        if self.model_shapes.model.as_ref() != Some(&current) {
            let mut seen = BTreeSet::new();
            let mut names = Vec::new();
            let mut rest = ShapeWeights::default();
            let mut loaded = true;
            for node in model.nodes.values() {
                let Some(mesh) = &node.mesh_id else { continue };
                let Some(mesh) = self.meshes.get(mesh) else {
                    loaded = false;
                    continue;
                };
                for shape in &mesh.shapes {
                    if seen.insert(shape.name.clone()) {
                        names.push(shape.name.clone());
                    }
                }
                for (name, weight) in &node.shape_weights {
                    rest.set(name, *weight);
                }
            }
            let preview = Preview {
                // Looked at again until every mesh is loaded.
                model: loaded.then_some(current),
                names,
                weights: rest.clone(),
                rest,
                ..Default::default()
            };
            let navigation = std::mem::take(&mut self.model_shapes.navigation);
            self.model_shapes = Preview {
                navigation,
                ..preview
            };
            self.model_shapes.navigation.view_content_epoch += 1;
        }
        if self.model_shapes.names.is_empty() {
            return;
        }
        ui.push_id(("model-shapes", &id), |ui| {
            egui::CollapsingHeader::new(Text::BlendShapes.plain())
                .default_open(true)
                .show(ui, |ui| {
                    self.model_shape_rows(ui, &id);
                })
                .header_response
                .on_hover_text(Text::ModelShapesTip.plain());
        });
    }

    fn model_shape_rows(&mut self, ui: &mut egui::Ui, model: &str) {
        let width = ui.available_width().min(320.0);
        if !width.is_finite() || width <= 0.0 {
            return;
        }
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(width, width / ASPECT), egui::Sense::empty());
        let preview = &mut self.model_shapes;
        let mut shown = preview.weights.clone();
        for name in &preview.names {
            let row = component_shapes::weight_row(ui, name, preview.weights.get(name));
            shown.set(name, row.shown);
            if let Some(weight) = row.commit {
                preview.weights.set(name, weight);
                shown.set(name, weight);
            }
        }
        if shown.len() > rot_scene::MAX_ACTIVE_SHAPES {
            ui.label(Text::BlendShapesLimit.plain());
        }
        let changed = preview.weights != preview.rest;
        if ui
            .add_enabled(changed, egui::Button::new(Text::ModelShapesReset.plain()))
            .on_hover_text(Text::ModelShapesResetTip.plain())
            .on_disabled_hover_text(Text::ModelShapesResetTip.plain())
            .clicked()
        {
            preview.weights = preview.rest.clone();
            shown = preview.rest.clone();
        }
        if ui.is_rect_visible(rect) {
            self.draw_model_shapes(ui, rect, model, shown);
        }
    }

    fn draw_model_shapes(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        model: &str,
        shown: ShapeWeights,
    ) {
        if self
            .model_shapes
            .built
            .as_ref()
            .is_none_or(|(built, ..)| *built != shown)
        {
            match self.model_shape_scene(model, &shown) {
                Ok((frame, pose)) => {
                    self.model_shapes.built = Some((shown, frame, pose));
                    self.model_shapes.navigation.view_content_epoch += 1;
                }
                Err(error) => {
                    let colors = crate::editor_theme::colors(ui);
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        error,
                        egui::TextStyle::Small.resolve(ui.style()),
                        colors.error,
                    );
                    return;
                }
            }
        }
        let Some((frame, pose)) = self
            .model_shapes
            .built
            .as_ref()
            .map(|(_, frame, pose)| (frame.clone(), *pose))
        else {
            return;
        };
        ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt("preview").max_rect(rect));
        child.set_clip_rect(ui.clip_rect().intersect(rect));
        let navigation = &mut self.model_shapes.navigation;
        navigation.view_key = rot_render::ViewKey::ModelPreview;
        navigation.enabled = false;
        navigation.show_controls = false;
        navigation.player_view = true;
        let mut surface = rot_render::allocate_viewport(&mut child, frame.scene(), &[], navigation);
        surface.input_owned = true;
        surface.set_transform_camera(Some(pose));
        rot_render::render_viewport_draw_frame(
            &mut child,
            &frame,
            &[],
            &self.meshes,
            &self.textures,
            navigation,
            surface,
        );
        self.live_views.push(rot_render::ViewKey::ModelPreview);
    }

    /// The model as Place Model would add it, with these weights.
    fn model_shape_scene(
        &self,
        model: &str,
        weights: &ShapeWeights,
    ) -> Result<(SceneDrawFrame, TransformCameraPose), SceneError> {
        let (mut objects, materials) = self.model_objects(model, "preview", None, None)?;
        for component in objects.iter_mut().flat_map(|object| &mut object.components) {
            let Component::MeshRenderer {
                geometry: Geometry::Imported { asset },
                shapes,
                ..
            } = &mut component.kind
            else {
                continue;
            };
            let Some(mesh) = self.meshes.get(asset) else {
                continue;
            };
            for shape in &mesh.shapes {
                shapes.set(&shape.name, weights.get(&shape.name));
            }
        }
        rot_render::model_preview::model_preview(objects, materials, &self.meshes, ASPECT)
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn previewed_shapes(&self) -> Option<&ShapeWeights> {
        self.model_shapes.built.as_ref().map(|(shown, ..)| shown)
    }
}
