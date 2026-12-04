//! Project Settings → Physics → Sorting Layers, beside the collision layers,
//! and the Sorting Layer choice on Sprite Renderer, Tilemap and Decal.
//!
//! A draw names its layer by a stable ID. Renaming a layer keeps every draw
//! on it. Removing one moves its draws to Default, which the page says with
//! the open scene's count; the Inspector then shows the draw's removed layer
//! as drawing on Default, and Undo puts the layer back.
use super::ComponentWorkspace;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    component_scene::{Component, ComponentScene},
    sorting_layers::{SortingLayer, SortingLayers, DEFAULT_SORTING_LAYER, MAX_SORTING_LAYERS},
    SceneError,
};

/// One change on the page, applied after the rows are drawn.
#[derive(Debug, PartialEq)]
enum Change {
    Rename(u32, String),
    Move(usize, usize),
    Remove(u32),
    Add,
}

/// Sprite Renderers, Tilemaps and Decals in `scene` on layer `id`.
pub(super) fn draws_on(scene: &ComponentScene, id: u32) -> usize {
    scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|component| match &component.kind {
            Component::SpriteRenderer(sprite) => sprite.sorting_layer == id,
            Component::Tilemap(tilemap) => tilemap.sorting_layer == id,
            Component::Decal(decal) => decal.sorting_layer == id,
            _ => false,
        })
        .count()
}

/// The first free name of the form "Layer n".
fn new_name(layers: &SortingLayers) -> String {
    (1..)
        .map(|n| format!("{} {n}", Text::SortingLayerNewName.plain()))
        .find(|name| {
            !layers
                .layers()
                .iter()
                .any(|layer| layer.name.eq_ignore_ascii_case(name))
        })
        .expect("a free name")
}

/// `layers` after `change`, checked.
fn changed(layers: &SortingLayers, change: &Change) -> Result<SortingLayers, String> {
    let mut list = layers.layers().to_vec();
    match change {
        Change::Rename(id, name) => {
            let layer = list
                .iter_mut()
                .find(|layer| layer.id == *id)
                .ok_or("That sorting layer no longer exists.")?;
            layer.name = name.trim().to_owned();
        }
        Change::Move(from, to) => {
            if *from >= list.len() || *to >= list.len() {
                return Err("That sorting layer moved.".into());
            }
            let layer = list.remove(*from);
            list.insert(*to, layer);
        }
        Change::Remove(id) => list.retain(|layer| layer.id != *id),
        Change::Add => return layers.added(&new_name(layers)).map(|(next, _)| next),
    }
    layers.replaced(list)
}

impl ComponentWorkspace {
    /// `project_sorting_layers_set`: the whole list in draw order. Entries
    /// with an `id` keep that layer; entries without one are new.
    pub(super) fn edit_sorting_layers(
        &mut self,
        requested: &serde_json::Value,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        let invalid = |message: String| ("invalid_sorting_layers", message);
        let current = self.physics_settings.sorting_layers().clone();
        let mut next = current.clone();
        let mut list = Vec::new();
        for entry in requested.as_array().into_iter().flatten() {
            let name = entry["name"].as_str().unwrap_or_default().to_owned();
            let id = match entry.get("id").and_then(serde_json::Value::as_u64) {
                Some(id) => {
                    let id = u32::try_from(id).map_err(|_| invalid(format!("Unknown ID {id}.")))?;
                    if current.get(id).is_none() {
                        return Err(invalid(format!(
                            "Sorting layer ID {id} is not in the project; omit id for a new layer."
                        )));
                    }
                    id
                }
                None => {
                    let (added, id) = next.added(&name).map_err(invalid)?;
                    next = added;
                    id
                }
            };
            list.push(SortingLayer { id, name });
        }
        let layers = next.replaced(list).map_err(invalid)?;
        let removed: Vec<_> = current
            .layers()
            .iter()
            .filter(|layer| layers.get(layer.id).is_none())
            .map(|layer| {
                serde_json::json!({"id":layer.id,"name":layer.name,
                    "draws_now_on_default":draws_on(self.session.scene(), layer.id)})
            })
            .collect();
        self.set_sorting_layers(layers.clone())
            .map_err(|error| ("physics_settings_unavailable", error.to_string()))?;
        Ok(serde_json::json!({
            "sorting_layers": layers.layers(),
            "removed": removed,
            "revision": self.session.revision().to_string(),
        }))
    }

    /// Replace the project's Sorting Layers in one shared Undo step.
    pub(super) fn set_sorting_layers(&mut self, layers: SortingLayers) -> Result<(), SceneError> {
        let before = self.physics_settings.clone();
        let mut after = before.clone();
        after.set_sorting_layers(layers);
        let observed = self.observed_physics()?;
        self.publish_physics_edit(&observed, &before, after, Text::SortingLayers)
    }

    pub(super) fn show_sorting_layers(&mut self, ui: &mut egui::Ui, editable: bool) {
        ui.add_space(ui_kit::tokens::SPACE_S);
        ui.heading(Text::SortingLayers.plain())
            .on_hover_text(Text::SortingLayersHint.plain());
        let layers = self.physics_settings.sorting_layers().clone();
        let count = layers.layers().len();
        let change = ui
            .add_enabled_ui(editable && self.physics_removal.is_none(), |ui| {
                let mut change = None;
                for (index, layer) in layers.layers().iter().enumerate() {
                    ui.push_id(("sorting-layer", layer.id), |ui| {
                        if let Some(next) = layer_row(ui, index, count, layer) {
                            change = Some(next);
                        }
                    });
                }
                let room = count < MAX_SORTING_LAYERS;
                if ui
                    .add_enabled(room, egui::Button::new(Text::SortingLayerAdd.plain()))
                    .clicked()
                {
                    change = Some(Change::Add);
                }
                change
            })
            .inner;
        if let Some(notice) = &self.sorting_notice {
            ui_kit::status_warning(ui, notice);
        }
        let Some(change) = change else {
            return;
        };
        let removed = match &change {
            Change::Remove(id) => layers.get(*id).map(|layer| (layer.name.clone(), *id)),
            _ => None,
        };
        let result = changed(&layers, &change)
            .map_err(SceneError::Invalid)
            .and_then(|next| self.set_sorting_layers(next));
        self.sorting_notice = match (result, removed) {
            (Err(error), _) => Some(error.to_string()),
            (Ok(()), Some((name, id))) => {
                let count = draws_on(self.session.scene(), id);
                Some(
                    Text::SortingLayerRemoved
                        .plain()
                        .replace("{layer}", &name)
                        .replace("{count}", &count.to_string()),
                )
            }
            (Ok(()), None) => None,
        };
    }
}

fn layer_row(
    ui: &mut egui::Ui,
    index: usize,
    count: usize,
    layer: &SortingLayer,
) -> Option<Change> {
    // A small button whose name for assistive tools is its action.
    let action = |ui: &mut egui::Ui, enabled: bool, glyph: &str, label: &str| {
        let response = ui
            .add_enabled(enabled, egui::Button::new(glyph).small())
            .on_hover_text(label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
        response.clicked()
    };
    let title = format!("{} {}", Text::SortingLayer.plain(), index + 1);
    let mut change = None;
    ui_kit::property_row_with_label(ui, &title, |ui, label| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let default = layer.id == DEFAULT_SORTING_LAYER;
            let remove = Text::SortingLayerRemove
                .plain()
                .replace("{layer}", &layer.name);
            if action(ui, !default, "\u{00d7}", &remove) {
                change = Some(Change::Remove(layer.id));
            }
            if action(
                ui,
                index + 1 < count,
                "\u{2193}",
                Text::ListMoveDown.plain(),
            ) {
                change = Some(Change::Move(index, index + 1));
            }
            if action(ui, index > 0, "\u{2191}", Text::ListMoveUp.plain()) {
                change = Some(Change::Move(index, index - 1));
            }
            if default {
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.label(&layer.name).labelled_by(label);
                });
                return;
            }
            let mut name = layer.name.clone();
            let width = ui.available_width();
            let id = ui.make_persistent_id("sorting-layer-name");
            component_field::text_with_id(ui, id, &mut name, |edit| edit.desired_width(width))
                .labelled_by(label)
                .on_hover_text(&title);
            if name != layer.name && !name.trim().is_empty() {
                change = Some(Change::Rename(layer.id, name));
            }
        });
    });
    change
}

/// The Inspector's Sorting Layer choice. A draw whose layer was removed
/// shows that it draws on Default until another layer is chosen.
pub(in crate::scene_editor) fn sorting_layer_field(
    ui: &mut egui::Ui,
    value: &mut u32,
    layers: &SortingLayers,
) {
    let current = layers.get(*value);
    let shown = current.map_or_else(
        || Text::SortingLayerMissing.plain().to_owned(),
        |layer| layer.name.clone(),
    );
    ui_kit::property_row_with_label(ui, Text::SortingLayer.plain(), |ui, label| {
        let mut chosen = *value;
        egui::ComboBox::from_id_salt("sorting-layer")
            .width(ui.available_width())
            .selected_text(&shown)
            .show_ui(ui, |ui| {
                for layer in layers.layers() {
                    ui.selectable_value(&mut chosen, layer.id, &layer.name);
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::SortingLayerHint.plain());
        if chosen != *value {
            *value = chosen;
            component_field::note(ui, Text::SortingLayer);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(id: u32, name: &str) -> SortingLayer {
        SortingLayer {
            id,
            name: name.into(),
        }
    }

    #[test]
    fn page_changes_keep_ids_and_refuse_bad_names() {
        let base = SortingLayers::default();
        let added = changed(&base, &Change::Add).unwrap();
        assert_eq!(added.layers()[1], layer(1, "Layer 1"));
        let two = changed(&added, &Change::Add).unwrap();
        assert_eq!(two.layers()[2].name, "Layer 2");
        // Move Layer 2 to the back: its ID stays, so its draws keep it.
        let moved = changed(&two, &Change::Move(2, 0)).unwrap();
        assert_eq!(moved.layers()[0], layer(2, "Layer 2"));
        let renamed = changed(&moved, &Change::Rename(2, " Background ".into())).unwrap();
        assert_eq!(renamed.layers()[0], layer(2, "Background"));
        assert!(changed(&renamed, &Change::Rename(1, "default".into())).is_err());
        assert!(changed(&renamed, &Change::Remove(DEFAULT_SORTING_LAYER)).is_err());
        let removed = changed(&renamed, &Change::Remove(2)).unwrap();
        assert!(removed.get(2).is_none());
        // The removed ID is not reused by the next layer.
        assert_eq!(changed(&removed, &Change::Add).unwrap().layers()[2].id, 3);
    }

    #[test]
    fn mcp_sets_up_layers_and_a_sprite_on_one_with_shared_undo() {
        use crate::workspace::Action;
        use rot_scene::component_scene::ComponentSession;
        use rot_scene::{Scene, Session};
        use serde_json::json;
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("level")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.command(Action::CreateSprite);
        let object = editor.session.scene().objects.last().unwrap();
        let (object_id, component_id) = (object.id.clone(), object.components[0].id.clone());
        let inspected = editor.ai_command("session", "scene_inspect", &json!({}));
        assert_eq!(
            inspected["result"]["project_physics"]["sorting_layers"],
            json!([{"id":0,"name":"Default"}])
        );
        let set = |editor: &mut ComponentWorkspace, layers| {
            editor.ai_command(
                "session",
                "project_sorting_layers_set",
                &json!({"expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "layers":layers}),
            )
        };
        // A new layer behind Default, and one in front.
        let reply = set(
            &mut editor,
            json!([{"name":"Background"},{"id":0,"name":"Default"},{"name":"Front"}]),
        );
        assert_eq!(reply["ok"], true, "{reply}");
        assert_eq!(
            reply["result"]["sorting_layers"],
            json!([{"id":1,"name":"Background"},{"id":0,"name":"Default"},
                   {"id":2,"name":"Front"}])
        );
        // Unknown IDs and a list without Default are refused by name.
        for bad in [
            json!([{"id":9,"name":"Nine"},{"id":0,"name":"Default"}]),
            json!([{"id":1,"name":"Background"}]),
        ] {
            let refused = set(&mut editor, bad);
            assert_eq!(
                refused["error"]["code"], "invalid_sorting_layers",
                "{refused}"
            );
        }
        let edit = editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({"expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "edits":[{"operation":"replace","object_id":object_id,"component":{
                    "id":component_id,"enabled":true,"type":"sprite_renderer",
                    "sorting_layer":1,"sorting_order":5}}]}),
        );
        assert_eq!(edit["ok"], true, "{edit}");
        // The Scene view draws it behind every Default draw.
        let preview = editor.preview.as_ref().unwrap();
        let key = |preview: &rot_render::component_preview::ComponentPreview| {
            preview
                .sprite_table()
                .and_then(|table| table.get(&format!("sprite.{component_id}")).copied())
                .map(|draw| draw.sorting_order)
        };
        assert!(key(preview).unwrap() < -32_768);
        // Removing Background says where its sprite went.
        let removed = set(
            &mut editor,
            json!([{"id":0,"name":"Default"},{"id":2,"name":"Front"}]),
        );
        assert_eq!(
            removed["result"]["removed"],
            json!([{"id":1,"name":"Background","draws_now_on_default":1}])
        );
        assert_eq!(key(editor.preview.as_ref().unwrap()), Some(5));
        // The sprite keeps its layer ID, so Undo brings its place back.
        editor.command(Action::Undo);
        assert!(editor.physics_settings.sorting_layers().get(1).is_some());
        assert!(key(editor.preview.as_ref().unwrap()).unwrap() < -32_768);
        // The project file holds the list; the scene file only the ID.
        assert!(editor.save());
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("\"sorting_layer\": 1"), "{saved}");
        assert!(!saved.contains("Background"));
    }
}
