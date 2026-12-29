//! Inspector controls and asset guard for authored Mesh Renderer LODs.
use super::component_field;
use super::component_inspector::{geometry_choices, geometry_name};
use super::component_workspace::asset_panel::{AssetDrag, Browser};
use crate::{scene_editor::combo_focus::ComboFocus, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{
    Component, Geometry, MeshLodLevel, ObjectNode, MAX_MESH_LOD_LEVELS,
};

/// The Screen Heights that Use Model LODs and model placement start from.
pub(super) const MODEL_LOD_HEIGHTS: [f32; 3] = [0.30, 0.15, 0.07];

/// One level per generated LOD mesh, at the starting Screen Heights.
pub(super) fn model_lod_levels(lod_ids: &[String]) -> Vec<MeshLodLevel> {
    lod_ids
        .iter()
        .zip(MODEL_LOD_HEIGHTS)
        .map(|(id, screen_height)| MeshLodLevel {
            screen_height,
            geometry: Geometry::Imported { asset: id.clone() },
        })
        .collect()
}

/// The generated LOD meshes of the model mesh `base` uses, if any.
pub(super) fn model_lods_for<'a>(
    assets: Option<&'a rot_assets::AssetStore>,
    base: &Geometry,
) -> &'a [String] {
    let Geometry::Imported { asset } = base else {
        return &[];
    };
    assets
        .and_then(|store| store.model_mesh_owner(asset))
        .and_then(|model| {
            model
                .nodes
                .values()
                .find(|node| node.mesh_id.as_ref() == Some(asset))
        })
        .map_or(&[], |node| node.lod_mesh_ids.as_slice())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fields(
    ui: &mut egui::Ui,
    base: &Geometry,
    levels: &mut Vec<MeshLodLevel>,
    cross_fade: &mut bool,
    meshes: &rot_app::MeshMap,
    assets: Option<&rot_assets::AssetStore>,
    browser: &Browser,
    has_active_skin: bool,
) {
    if has_active_skin && !levels.is_empty() {
        component_field::warn(ui, Text::MeshLodSkinned);
    }
    let generated = model_lods_for(assets, base);
    let lods = egui::CollapsingHeader::new(Text::MeshLods.plain())
        .default_open(!levels.is_empty() || !generated.is_empty())
        .show(ui, |ui| {
            if !levels.is_empty() || *cross_fade {
                super::component_shadows::tick_field(
                    ui,
                    cross_fade,
                    Text::MeshCrossFade,
                    Text::MeshCrossFadeHint,
                );
            }
            let mut remove = None;
            for index in 0..levels.len() {
                let upper = index
                    .checked_sub(1)
                    .map(|previous| levels[previous].screen_height);
                let lower = levels
                    .get(index + 1)
                    .map_or(0.0, |level| level.screen_height);
                let level = &mut levels[index];
                ui.push_id(("mesh-lod", index), |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("{} {}", Text::MeshLodLevel.plain(), index + 1));
                        if ui_kit::button(ui, Text::MeshLodRemove.plain()).clicked() {
                            remove = Some(index);
                        }
                    });
                    let mut percent = f64::from(level.screen_height) * 100.0;
                    let before = percent;
                    let response = ui_kit::property_row_with_label(
                        ui,
                        Text::MeshLodScreenHeight.plain(),
                        |ui, label| {
                            #[cfg(test)]
                            component_field::remember_test_field(
                                ui,
                                Text::MeshLodScreenHeight,
                                ui.next_auto_id(),
                            );
                            component_field::number_with_suffix(
                                ui,
                                &mut percent,
                                Text::MeshLodScreenHeight,
                                0.1,
                                0.0..=100.0,
                                "%",
                            )
                            .labelled_by(label)
                            .on_hover_text(Text::MeshLodScreenHeightHint.plain())
                        },
                    );
                    let invalid = if percent != before {
                        let height = (percent * 0.01) as f32;
                        let valid = height > lower && upper.is_none_or(|upper| height < upper);
                        if valid {
                            level.screen_height = height;
                            component_field::note(ui, Text::MeshLodScreenHeight);
                        }
                        Some(!valid)
                    } else {
                        None
                    };
                    component_field::number_feedback(ui, &response, invalid);
                    ui_kit::property_row_with_label(
                        ui,
                        Text::ComponentGeometry.plain(),
                        |ui, label| {
                            let prior = level.geometry.clone();
                            let mut chosen = false;
                            let salt = "mesh-lod-geometry";
                            let focus = ComboFocus::capture(ui, salt);
                            let combo = egui::ComboBox::from_id_salt(salt)
                                .width(ui.available_width())
                                .truncate()
                                .selected_text(geometry_name(&level.geometry, browser))
                                .show_ui(ui, |ui| {
                                    for choice in geometry_choices(meshes) {
                                        let title = geometry_name(&choice, browser).to_owned();
                                        if ui
                                            .selectable_value(&mut level.geometry, choice, title)
                                            .clicked()
                                        {
                                            chosen = true;
                                            ui.close();
                                        }
                                    }
                                });
                            focus.restore(ui, &combo.response, chosen);
                            let response = combo
                                .response
                                .labelled_by(label)
                                .on_hover_text(geometry_name(&level.geometry, browser));
                            if let Some(choice) = response
                                .dnd_hover_payload::<AssetDrag>()
                                .and_then(|drag| drag.geometry(assets, meshes))
                                .filter(|_| AssetDrag::released(ui, &response).is_some())
                            {
                                level.geometry = choice;
                            }
                            if prior != level.geometry {
                                component_field::note(ui, Text::ComponentGeometry);
                            }
                        },
                    );
                });
            }
            if let Some(index) = remove {
                levels.remove(index);
                component_field::note(ui, Text::MeshLodRemove);
            }
            let next = levels.last().map_or(0.5, |level| level.screen_height * 0.5);
            let can_add = levels.len() < MAX_MESH_LOD_LEVELS
                && next > 0.0
                && levels.last().is_none_or(|last| next < last.screen_height);
            let added = ui
                .add_enabled_ui(can_add, |ui| ui_kit::button(ui, Text::MeshLodAdd.plain()))
                .inner;
            if added.clicked() {
                let geometry = levels.last().map_or(base, |level| &level.geometry).clone();
                levels.push(MeshLodLevel {
                    screen_height: next,
                    geometry,
                });
                component_field::note(ui, Text::MeshLodAdd);
            }
            if !generated.is_empty() {
                let target = model_lod_levels(generated);
                let used = ui
                    .add_enabled_ui(*levels != target, |ui| {
                        ui_kit::button(ui, Text::MeshLodUseModel.plain())
                            .on_hover_text(Text::MeshLodUseModelHint.plain())
                    })
                    .inner;
                if used.clicked() {
                    *levels = target;
                    component_field::note(ui, Text::MeshLodUseModel);
                }
            }
        });
    lods.header_response
        .on_hover_text(Text::MeshLodsTip.plain());
}

pub(super) fn new_imported<'a>(
    before: &'a ObjectNode,
    next: &'a ObjectNode,
) -> impl Iterator<Item = &'a str> {
    next.components.iter().flat_map(move |component| {
        let levels = |kind: &'a Component| match kind {
            Component::MeshRenderer { lod_levels, .. } => lod_levels.as_slice(),
            _ => &[],
        };
        let prior = before
            .components
            .iter()
            .find(|prior| prior.id == component.id)
            .map_or(&[][..], |prior| levels(&prior.kind));
        levels(&component.kind).iter().filter_map(move |level| {
            let Geometry::Imported { asset } = &level.geometry else {
                return None;
            };
            (!prior.iter().any(|prior| prior.geometry == level.geometry)).then_some(asset.as_str())
        })
    })
}
