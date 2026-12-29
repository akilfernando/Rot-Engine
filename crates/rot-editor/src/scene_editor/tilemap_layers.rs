//! The Tilemap's Layers list in the Inspector: pick the layer the brushes
//! paint, show or hide each, and add, remove, rename, reorder and set the
//! picked layer's order offset and Collision. Each change is one Undo step.
use super::{ComponentWorkspace, Tool};
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::Component,
    tilemap::{TileLayer, Tilemap},
};

/// One change to the layer list.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor::component_workspace) enum LayerEdit {
    Add,
    Remove(usize),
    Rename(usize, String),
    Move(usize, usize),
    Show(usize, bool),
    Order(usize, i32),
    Collision(usize, bool),
}

impl LayerEdit {
    fn label(&self) -> Text {
        match self {
            Self::Add => Text::TilemapLayerAdd,
            Self::Remove(_) => Text::TilemapLayerRemove,
            Self::Rename(..) => Text::TilemapLayerName,
            Self::Move(from, to) if to < from => Text::TilemapLayerUp,
            Self::Move(..) => Text::TilemapLayerDown,
            Self::Show(..) => Text::TilemapLayerEdit,
            Self::Order(..) => Text::TilemapLayerOrder,
            Self::Collision(..) => Text::TilemapCollision,
        }
    }

    /// Apply to a map, returning the layer to pick after, or why not.
    fn apply(self, tilemap: &mut Tilemap) -> Result<usize, String> {
        let count = tilemap.layers.len();
        let exists = |index: usize| {
            (index < count)
                .then_some(index)
                .ok_or_else(|| Text::TilemapMissing.plain().to_owned())
        };
        if let Self::Add = self {
            if count >= *Tilemap::LAYERS.end() {
                return Err(Text::TilemapLayerFull.plain().into());
            }
            let name = tilemap.free_layer_name();
            let order = tilemap.layers.last().map_or(0, |layer| layer.order);
            tilemap.layers.push(TileLayer {
                order,
                ..TileLayer::new(name)
            });
            return Ok(count);
        }
        let layers = &mut tilemap.layers;
        match self {
            Self::Add => unreachable!("added above"),
            Self::Remove(index) => {
                exists(index)?;
                if layers.len() == 1 {
                    return Err(Text::TilemapLayerLast.plain().into());
                }
                layers.remove(index);
                Ok(index.min(layers.len() - 1))
            }
            Self::Rename(index, name) => {
                exists(index)?;
                let name = name.trim().to_owned();
                Tilemap::valid_layer_name(&name)?;
                if layers
                    .iter()
                    .enumerate()
                    .any(|(other, layer)| other != index && layer.name == name)
                {
                    return Err(Text::TilemapLayerNameTaken.plain().into());
                }
                layers[index].name = name;
                Ok(index)
            }
            Self::Move(from, to) => {
                exists(from)?;
                exists(to)?;
                let layer = layers.remove(from);
                layers.insert(to, layer);
                Ok(to)
            }
            Self::Show(index, visible) => {
                exists(index)?;
                layers[index].visible = visible;
                Ok(index)
            }
            Self::Order(index, order) => {
                exists(index)?;
                layers[index].order = order.clamp(
                    *Tilemap::SORTING_ORDER.start(),
                    *Tilemap::SORTING_ORDER.end(),
                );
                Ok(index)
            }
            Self::Collision(index, collision) => {
                exists(index)?;
                layers[index].collision = collision;
                Ok(index)
            }
        }
    }
}

impl Tool {
    /// Pick the layer the brushes paint.
    pub(in crate::scene_editor::component_workspace) fn pick_layer(&mut self, layer: usize) {
        self.layer = layer;
        self.stroke = None;
    }
}

impl ComponentWorkspace {
    /// Change a Tilemap's layers as one Undo entry, keeping the brushes on
    /// the layer the change leaves picked.
    pub(in crate::scene_editor::component_workspace) fn edit_tile_layers(
        &mut self,
        owner: &str,
        component: &str,
        edit: LayerEdit,
        revision: u64,
    ) -> Result<(), String> {
        if self.session.revision() != revision {
            return Err(Text::TilemapSceneChanged.plain().into());
        }
        if self.runtime.in_play_mode() {
            return Err(Text::TilemapStopPlay.plain().into());
        }
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return Err(Text::TilemapWait.plain().into());
        }
        let scene = self.session.scene();
        let Some(row) = scene.objects.iter().position(|object| object.id == owner) else {
            return Err(Text::TilemapMissing.plain().into());
        };
        let mut object = scene.objects[row].clone();
        let Some(Component::Tilemap(tilemap)) = object
            .components
            .iter_mut()
            .find(|part| part.id == component)
            .map(|part| &mut part.kind)
        else {
            return Err(Text::TilemapMissing.plain().into());
        };
        let before = tilemap.clone();
        let label = edit.label();
        let picked = edit.apply(tilemap)?;
        if *tilemap != before {
            self.session
                .put_object(revision, object)
                .map_err(|error| error.to_string())?;
            self.session.label_edit(revision, label.plain());
            self.refresh();
        }
        self.tile_tool.pick_layer(picked);
        Ok(())
    }

    /// The Layers list for the inspected Tilemap, above the Tile Palette.
    pub(in crate::scene_editor::component_workspace) fn draw_tile_layers(
        &mut self,
        ui: &mut egui::Ui,
        owner: &str,
        component: &str,
        tilemap: &Tilemap,
        available: bool,
    ) {
        let picked = self.tile_tool.layer(tilemap);
        let revision = self.session.revision();
        let mut edit = None;
        let mut pick = None;
        let confirm_id = ui.make_persistent_id(("tile_layer_remove", component));
        ui.push_id("tile_layers", |ui| {
            ui_kit::section_title(ui, Text::TilemapLayers.plain());
            ui.add_enabled_ui(available, |ui| {
                for (index, layer) in tilemap.layers.iter().enumerate() {
                    ui.push_id(index, |ui| {
                        ui.horizontal(|ui| {
                            let mut visible = layer.visible;
                            let name = Text::TilemapLayerShow
                                .plain()
                                .replace("{name}", &layer.name);
                            let response = ui.checkbox(&mut visible, "");
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::CheckBox,
                                    true,
                                    layer.visible,
                                    &name,
                                )
                            });
                            if response
                                .on_hover_text(Text::TilemapLayerShowHint.plain())
                                .changed()
                            {
                                edit = Some(LayerEdit::Show(index, visible));
                            }
                            let selected = index == picked;
                            let response = ui.add(
                                egui::Button::selectable(selected, layer.name.as_str())
                                    .min_size(egui::vec2(ui.available_width(), 0.0)),
                            );
                            crate::editor_theme::paint_focus_ring(ui, &response);
                            if response
                                .on_hover_text(Text::TilemapLayerPickHint.plain())
                                .clicked()
                            {
                                pick = Some(index);
                            }
                        });
                    });
                }
                let Some(layer) = tilemap.layers.get(picked) else {
                    return;
                };
                ui_kit::property_row_with_label(ui, Text::TilemapLayerName.plain(), |ui, id| {
                    let mut name = layer.name.clone();
                    let width = ui.available_width();
                    component_field::text(ui, &mut name, |field| field.desired_width(width))
                        .labelled_by(id)
                        .on_hover_text(Text::TilemapLayerNameHint.plain());
                    if name != layer.name {
                        edit = Some(LayerEdit::Rename(picked, name));
                    }
                });
                ui_kit::property_row_with_label(ui, Text::TilemapLayerOrder.plain(), |ui, id| {
                    // A drag changes the offset once, on release.
                    let drag_id = ui.make_persistent_id(("tile_layer_order", picked));
                    let mut order = ui
                        .data(|data| data.get_temp::<i32>(drag_id))
                        .unwrap_or(layer.order);
                    let response =
                        ui.add(egui::DragValue::new(&mut order).speed(0.05).range(
                            *Tilemap::SORTING_ORDER.start()..=*Tilemap::SORTING_ORDER.end(),
                        ))
                        .labelled_by(id)
                        .on_hover_text(Text::TilemapLayerOrderHint.plain());
                    if response.dragged() {
                        ui.data_mut(|data| data.insert_temp(drag_id, order));
                    } else {
                        ui.data_mut(|data| data.remove::<i32>(drag_id));
                        if order != layer.order {
                            edit = Some(LayerEdit::Order(picked, order));
                        }
                    }
                });
                let mut collision = layer.collision;
                if ui
                    .checkbox(&mut collision, Text::TilemapCollision.plain())
                    .on_hover_text(Text::TilemapLayerCollisionHint.plain())
                    .changed()
                {
                    edit = Some(LayerEdit::Collision(picked, collision));
                }
                let count = tilemap.layers.len();
                let confirming = ui.data(|data| data.get_temp::<usize>(confirm_id)) == Some(picked);
                ui.horizontal_wrapped(|ui| {
                    let button = |ui: &mut egui::Ui, enabled, text: Text, hint: Text, off: Text| {
                        let response = ui
                            .add_enabled(enabled, egui::Button::new(text.plain()))
                            .on_hover_text(hint.plain())
                            .on_disabled_hover_text(off.plain());
                        crate::editor_theme::paint_focus_ring(ui, &response);
                        response.clicked()
                    };
                    let full = count >= *Tilemap::LAYERS.end();
                    if button(
                        ui,
                        !full,
                        Text::TilemapLayerAdd,
                        Text::TilemapLayerAddHint,
                        Text::TilemapLayerFull,
                    ) {
                        edit = Some(LayerEdit::Add);
                    }
                    if button(
                        ui,
                        count > 1 && !confirming,
                        Text::TilemapLayerRemove,
                        Text::TilemapLayerRemoveHint,
                        Text::TilemapLayerLast,
                    ) {
                        if layer.has_tiles() {
                            ui.data_mut(|data| data.insert_temp(confirm_id, picked));
                        } else {
                            edit = Some(LayerEdit::Remove(picked));
                        }
                    }
                    if button(
                        ui,
                        picked > 0,
                        Text::TilemapLayerUp,
                        Text::TilemapLayerUpHint,
                        Text::TilemapLayerUpHint,
                    ) {
                        edit = Some(LayerEdit::Move(picked, picked - 1));
                    }
                    if button(
                        ui,
                        picked + 1 < count,
                        Text::TilemapLayerDown,
                        Text::TilemapLayerDownHint,
                        Text::TilemapLayerDownHint,
                    ) {
                        edit = Some(LayerEdit::Move(picked, picked + 1));
                    }
                });
                if confirming {
                    ui_kit::status_warning(
                        ui,
                        &Text::TilemapLayerConfirm
                            .plain()
                            .replace("{name}", &layer.name),
                    );
                    ui.horizontal(|ui| {
                        let remove = ui
                            .button(Text::TilemapLayerRemove.plain())
                            .on_hover_text(Text::TilemapLayerRemoveHint.plain());
                        crate::editor_theme::paint_focus_ring(ui, &remove);
                        let cancel = ui
                            .button(Text::TilemapLayerCancel.plain())
                            .on_hover_text(Text::TilemapLayerCancelHint.plain());
                        crate::editor_theme::paint_focus_ring(ui, &cancel);
                        if remove.clicked() {
                            edit = Some(LayerEdit::Remove(picked));
                        }
                        if remove.clicked() || cancel.clicked() {
                            ui.data_mut(|data| data.remove::<usize>(confirm_id));
                        }
                    });
                }
                if !layer.visible {
                    ui_kit::status_warning(
                        ui,
                        &Text::TilemapLayerHidden
                            .plain()
                            .replace("{name}", &layer.name),
                    );
                }
            });
        });
        if let Some(index) = pick {
            self.tile_tool.pick_layer(index);
            ui.data_mut(|data| data.remove::<usize>(confirm_id));
        }
        if let Some(edit) = edit {
            if let Err(message) = self.edit_tile_layers(owner, component, edit, revision) {
                self.error = Some(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Tilemap {
        let mut map = Tilemap::default();
        map.layers[0].cells = map.painted(0, [(0, 0, 1)]).unwrap();
        map
    }

    #[test]
    fn layer_edits_add_rename_move_and_refuse_by_name() {
        let mut tilemap = map();
        assert_eq!(LayerEdit::Add.apply(&mut tilemap), Ok(1));
        assert_eq!(tilemap.layers[1].name, "Layer 2");
        let taken = LayerEdit::Rename(1, "Layer 1".into()).apply(&mut tilemap);
        assert_eq!(taken, Err(Text::TilemapLayerNameTaken.plain().into()));
        assert_eq!(
            LayerEdit::Rename(1, "  Front ".into()).apply(&mut tilemap),
            Ok(1)
        );
        assert_eq!(tilemap.layers[1].name, "Front");
        assert_eq!(LayerEdit::Move(1, 0).apply(&mut tilemap), Ok(0));
        assert_eq!(tilemap.layers[0].name, "Front");
        assert_eq!(LayerEdit::Order(0, 99_999).apply(&mut tilemap), Ok(0));
        assert_eq!(tilemap.layers[0].order, 32_767);
        assert_eq!(LayerEdit::Remove(0).apply(&mut tilemap), Ok(0));
        let last = LayerEdit::Remove(0).apply(&mut tilemap);
        assert_eq!(last, Err(Text::TilemapLayerLast.plain().into()));
        for _ in 1..8 {
            LayerEdit::Add.apply(&mut tilemap).unwrap();
        }
        let full = LayerEdit::Add.apply(&mut tilemap);
        assert_eq!(full, Err(Text::TilemapLayerFull.plain().into()));
        tilemap.validate("tiles").unwrap();
    }
}
