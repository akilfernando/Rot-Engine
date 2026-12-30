//! Apply to Scene: copies what the selected objects have in the running
//! game, their places included, into the open scene in one Undo step. It
//! works while Play or Simulate runs, and stays after Stop.
use super::{component_live, ComponentWorkspace};
use crate::console::Level;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::ObjectNode;
use std::collections::{HashMap, HashSet};

impl ComponentWorkspace {
    pub(super) fn apply_play_values_refusal(&self) -> Option<Text> {
        if !self.runtime.in_play_mode() {
            Some(Text::ApplyPlayValuesNoPlay)
        } else if self.selection.is_empty() {
            Some(Text::ApplyPlayValuesNothing)
        } else {
            None
        }
    }

    /// The Edit menu item: disabled with its reason, else its hint.
    pub(super) fn apply_play_values_menu_item(&mut self, ui: &mut egui::Ui, action: Action) {
        let refusal = self.apply_play_values_refusal();
        let response = ui.add_enabled(
            refusal.is_none(),
            egui::Button::new(action.label()).shortcut_text(self.workspace.shortcut_hint(action)),
        );
        let response = match refusal {
            Some(reason) => response.on_disabled_hover_text(reason.plain()),
            None => response.on_hover_text(Text::ComponentApplyToSceneHint.plain()),
        };
        if response.clicked() {
            ui.close();
            self.command_from_ui(ui.ctx(), action);
        }
    }

    pub(super) fn apply_selected_play_values(&mut self) {
        self.error = None;
        if let Some(reason) = self.apply_play_values_refusal() {
            self.error = Some(reason.plain().into());
            return;
        }
        let ids = self.selection.clone();
        if !self.apply_play_values_of(&ids) && self.error.is_none() {
            self.error = Some(Text::ApplyPlayValuesSame.plain().into());
        }
    }

    /// Apply the Play values of the objects with these IDs. An object that
    /// only the game has, or that the game destroyed, is left out and
    /// counted. True when the scene changed.
    pub(super) fn apply_play_values_of(&mut self, ids: &HashSet<String>) -> bool {
        let Some(frame) = self.live_inspector_frame().cloned() else {
            self.error = Some(Text::ComponentWaitingForPlayFrame.plain().into());
            return false;
        };
        // The game's list is the scene's until it destroys or adds objects.
        let live: HashMap<&str, usize> =
            frame
                .component_scene
                .as_deref()
                .map_or_else(HashMap::new, |scene| {
                    scene
                        .objects
                        .iter()
                        .enumerate()
                        .map(|(index, object)| (object.id.as_str(), index))
                        .collect()
                });
        let objects: Vec<ObjectNode> = self
            .session
            .scene()
            .objects
            .iter()
            .filter(|object| ids.contains(&object.id))
            .filter_map(|object| {
                let index = *live.get(object.id.as_str())?;
                let live = component_live::effective_live_object(&frame, index)?;
                Some(component_live::merge_live_into_authored(object, &live))
            })
            .collect();
        let left_out = ids.len() - objects.len();
        let changed = !objects.is_empty() && self.apply_play_values(objects);
        if left_out > 0 {
            let message = Text::ApplyPlayValuesLeftOut
                .plain()
                .replace("{count}", &left_out.to_string());
            if changed {
                self.console
                    .push(Level::Warning, Text::ComponentApplyToScene.plain(), message);
            } else {
                self.error = Some(message);
            }
        }
        changed
    }

    /// Put merged objects into the scene. The saved start of an object that
    /// Play From Scene View moved stays as saved. True when the scene
    /// changed.
    pub(super) fn apply_play_values(&mut self, mut objects: Vec<ObjectNode>) -> bool {
        if let Some(start) = self.runtime.play_start() {
            let scene = self.session.scene();
            let mut kept = false;
            for object in &mut objects {
                if let Some(saved) = scene.objects.iter().find(|o| o.id == object.id) {
                    kept |= start.keep_saved(saved, object);
                }
            }
            if kept {
                self.console
                    .push(Level::Warning, "Play", Text::PlayFromViewApplyKept.plain());
            }
        }
        let revision = self.session.revision();
        match self.session.put_objects(revision, objects) {
            Ok(next) if next != revision => {
                self.session
                    .label_edit(revision, Text::ComponentApplyToScene.plain());
                self.refresh();
                true
            }
            Ok(_) => false,
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }
}
