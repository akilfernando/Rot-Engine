//! Sliders for the blend shapes of a mesh: a Mesh Renderer's **Blend
//! Shapes** in the Inspector, and the rows they share with the model preview.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentScene, Geometry};
use rot_scene::{ShapeWeights, MAX_ACTIVE_SHAPES};
use std::collections::BTreeMap;

/// The component, shape and weight of a held slider, and the frame it drew.
type Held = ((String, String, f32), u64);

fn held_id() -> egui::Id {
    egui::Id::unique("blend-shape-slider-held")
}

/// The shape a held slider shows before it is let go, for the Scene view:
/// its component, its name and the weight.
pub(super) fn held(ctx: &egui::Context) -> Option<(String, String, f32)> {
    let now = ctx.cumulative_frame_nr();
    ctx.data(|data| data.get_temp::<Held>(held_id()))
        .filter(|(_, frame)| now.saturating_sub(*frame) <= 1)
        .map(|(shape, _)| shape)
}

/// The Mesh Renderer's **Blend Shapes**: a slider for each shape of its
/// mesh, then the weights that name no shape of it. Drawn only when there is
/// one or the other.
pub(super) fn fields(
    ui: &mut egui::Ui,
    component: &str,
    geometry: &Geometry,
    shapes: &mut ShapeWeights,
    meshes: &rot_app::MeshMap,
) {
    let mesh = match geometry {
        Geometry::Imported { asset } => meshes.get(asset),
        Geometry::Cube | Geometry::Primitive { .. } => None,
    };
    let names: Vec<&str> = mesh
        .iter()
        .flat_map(|mesh| &mesh.shapes)
        .map(|shape| shape.name.as_str())
        .collect();
    // An imported mesh that is not loaded yet says nothing about its names.
    let known = mesh.is_some() || !matches!(geometry, Geometry::Imported { .. });
    let gone: Vec<String> = shapes
        .iter()
        .map(|(name, _)| name)
        .filter(|name| !names.contains(name))
        .map(str::to_owned)
        .collect();
    if names.is_empty() && gone.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(Text::BlendShapes.plain())
        .default_open(true)
        .show(ui, |ui| {
            for name in &names {
                let before = shapes.get(name);
                let row = weight_row(ui, name, before);
                if let Some(weight) = row.commit {
                    shapes.set(name, weight);
                    component_field::note(ui, Text::BlendShapes);
                } else if row.shown != before {
                    let shape = (component.to_owned(), (*name).to_owned(), row.shown);
                    let held: Held = (shape, ui.ctx().cumulative_frame_nr());
                    ui.data_mut(|data| data.insert_temp(held_id(), held));
                }
            }
            if shapes.len() > MAX_ACTIVE_SHAPES {
                ui.label(Text::BlendShapesLimit.plain());
            }
            for name in gone {
                ui_kit::property_row(ui, &name, |ui| {
                    if known {
                        component_field::warn(ui, Text::BlendShapeGone);
                    }
                    if ui_kit::button(ui, Text::BlendShapeRemove.plain())
                        .on_hover_text(Text::BlendShapeRemoveTip.plain())
                        .clicked()
                    {
                        shapes.set(&name, 0.0);
                        component_field::note(ui, Text::BlendShapes);
                    }
                });
            }
        })
        .header_response
        .on_hover_text(Text::BlendShapesTip.plain());
}

/// What one shape's row shows, and the weight to keep when an edit ends.
pub(super) struct WeightRow {
    pub shown: f32,
    pub commit: Option<f32>,
}

/// One shape: a slider from 0 to 1 and its number. A drag is one edit, kept
/// when the slider is let go; Escape while it is held puts the weight back.
pub(super) fn weight_row(ui: &mut egui::Ui, name: &str, weight: f32) -> WeightRow {
    ui_kit::property_row_with_label(ui, name, |ui, label| {
        ui.push_id(("blend-shape", name), |ui| {
            let id = ui.make_persistent_id("blend-shape-slider");
            let stored = ui
                .data_mut(|data| data.remove_temp::<(f32, f32, bool)>(id))
                .filter(|(baseline, _, _)| *baseline == weight);
            let (_, mut shown, mut cancelled) = stored.unwrap_or((weight, weight, false));
            let number_width = 56.0;
            ui.spacing_mut().slider_width =
                (ui.available_width() - number_width - ui.spacing().item_spacing.x).max(40.0);
            let slider = ui
                .add(
                    egui::Slider::new(&mut shown, 0.0..=1.0)
                        .show_value(false)
                        .step_by(0.01)
                        .text(""),
                )
                .labelled_by(label)
                .on_hover_text(Text::BlendShapeTip.plain());
            slider
                .widget_info(|| egui::WidgetInfo::slider(slider.enabled(), f64::from(shown), name));
            component_field::remember_input(&slider);
            #[cfg(test)]
            ui.data_mut(|data| data.insert_temp(slider_id(name), slider.id));
            let pointer = slider.is_pointer_button_down_on();
            // egui ends a drag on Escape before the slider sees it, so one
            // that was held last frame also counts.
            if (pointer || stored.is_some())
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                cancelled = true;
            }
            if cancelled {
                shown = weight;
            }
            if pointer {
                ui.data_mut(|data| data.insert_temp(id, (weight, shown, cancelled)));
            }
            // The number follows a held slider and is typed into otherwise.
            let number = if pointer { shown } else { weight };
            let mut typed = number;
            component_field::number(ui, &mut typed, Text::BlendShapes, 0.01, 0.0..=1.0)
                .labelled_by(label)
                .on_hover_text(Text::BlendShapeTip.plain());
            let commit = if typed != number {
                Some(typed)
            } else {
                (!pointer && !cancelled && shown != weight).then_some(shown)
            };
            WeightRow { shown, commit }
        })
        .inner
    })
}

/// One blend shape a clip's weight track moves, for the clip preview.
pub(super) struct ClipShape {
    /// The Mesh Renderer.
    pub component: String,
    /// The track's place among the clip's shapes, and the name's in it.
    track: usize,
    at: usize,
}

impl ClipShape {
    pub fn name<'a>(&self, clip: &'a rot_scene::Clip) -> &'a str {
        &clip.shapes()[self.track].names[self.at]
    }

    pub fn sample(&self, clip: &rot_scene::Clip, seconds: f32) -> f32 {
        clip.shapes()[self.track].sample(self.at, seconds)
    }
}

/// The shapes `clip` moves in the scene, found as Play finds them: on each
/// node's object, and on its children that show the mesh's other surfaces.
pub(super) fn clip_shapes(
    clip: &rot_scene::Clip,
    targets: &BTreeMap<String, String>,
    scene: &ComponentScene,
    parents: &[Option<usize>],
    meshes: &rot_app::MeshMap,
) -> Vec<ClipShape> {
    let mut found = Vec::new();
    for (track, shapes) in clip.shapes().iter().enumerate() {
        let Some(node) = targets.get(&shapes.node) else {
            continue;
        };
        for (index, object) in scene.objects.iter().enumerate() {
            let part = parents[index].is_some_and(|parent| scene.objects[parent].id == *node)
                && !targets.values().any(|id| *id == object.id);
            if object.id != *node && !part {
                continue;
            }
            for component in &object.components {
                let Component::MeshRenderer {
                    geometry: Geometry::Imported { asset },
                    ..
                } = &component.kind
                else {
                    continue;
                };
                let Some(mesh) = meshes.get(asset) else {
                    continue;
                };
                let known = shapes.names.iter().enumerate();
                found.extend(known.filter(|(_, name)| mesh.shape(name).is_some()).map(
                    |(at, _)| ClipShape {
                        component: component.id.clone(),
                        track,
                        at,
                    },
                ));
            }
        }
    }
    found
}

/// Where a test finds a shape's slider.
#[cfg(test)]
pub(super) fn slider_id(name: &str) -> egui::Id {
    egui::Id::unique("blend-shape-slider-test").with(name)
}
