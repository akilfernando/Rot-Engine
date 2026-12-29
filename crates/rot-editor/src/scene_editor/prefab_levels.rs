//! Apply to a chosen prefab. An override of an object that comes through
//! several prefabs has an Apply menu naming each that could own the value,
//! inner first, with what else would change. `rot-scene`'s
//! `component_prefab_apply.rs` finds them and writes the choice. The menu
//! and the MCP `scene_prefab` action `apply` with `prefab_id` both end in
//! `apply_override_to`.
use super::prefab_marks::display_name;
use super::prefab_overrides::Row;
use super::{project_directory, ComponentWorkspace};
use crate::strings::Text;
use eframe::egui;
use rot_scene::component_scene::{PrefabApplyLevel, PrefabProperty};
use rot_scene::SceneError;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_levels_tests.rs"]
mod tests;

fn invalid(message: impl Into<String>) -> SceneError {
    SceneError::Invalid(message.into())
}

/// Whether Apply is a menu: there is a choice, or the only prefab that can
/// take the value is not the one the plain button writes.
pub(super) fn has_menu(row: &Row) -> bool {
    row.apply_to.len() > 1 || (row.apply_to.len() == 1 && row.apply_blocked.is_some())
}

impl ComponentWorkspace {
    /// How messages and menus name a prefab.
    pub(super) fn prefab_display_name(&self, asset: &str) -> String {
        self.prefab_files
            .get(asset)
            .map_or(asset, |file| display_name(&file.source))
            .to_owned()
    }

    /// What else changes when the value goes to `level`, one line each.
    fn reach_lines(&self, ui: &egui::Ui, object: &str, level: &PrefabApplyLevel) -> Vec<String> {
        // Counting reads every prefab, so an open menu does it once.
        let key = egui::Id::unique("prefab_apply_reach").with((
            self.session.revision(),
            self.prefab_generation,
            object,
            &level.asset,
        ));
        let (prefabs, copies) = ui
            .data(|data| data.get_temp::<(usize, usize)>(key))
            .unwrap_or_else(|| {
                let library = self.prefab_library();
                let reach = self
                    .session
                    .prefab_apply_reach(&library, object, &level.asset);
                ui.data_mut(|data| data.insert_temp(key, reach));
                reach
            });
        let mut lines = vec![Text::PrefabApplyReach
            .plain()
            .replace("{prefabs}", &prefabs.to_string())
            .replace("{copies}", &copies.to_string())];
        lines.extend(level.clears.iter().map(|asset| {
            Text::PrefabApplyClears
                .plain()
                .replace("{prefab}", &self.prefab_display_name(asset))
        }));
        lines
    }

    /// The Apply menu of one override. Returns the prefab chosen.
    pub(super) fn apply_menu(
        &self,
        ui: &mut egui::Ui,
        label: &str,
        row: &Row,
        blocked: Option<&str>,
        can_edit: bool,
    ) -> Option<String> {
        let mut chosen = None;
        ui.add_enabled_ui(can_edit && blocked.is_none(), |ui| {
            let menu = ui.menu_button(label, |ui| {
                for level in &row.apply_to {
                    let name = self.prefab_display_name(&level.asset);
                    let lines = self.reach_lines(ui, &row.object, level);
                    let tip = match row.property {
                        PrefabProperty::RemovedObject(_) => Text::PrefabApplyLevelRemoveTip,
                        _ => Text::PrefabApplyLevelTip,
                    };
                    let tip = tip
                        .plain()
                        .replace("{field}", &row.field)
                        .replace("{prefab}", &name);
                    if ui.button(name).on_hover_text(tip).clicked() {
                        chosen = Some(level.asset.clone());
                        ui.close();
                    }
                    for line in lines {
                        ui.weak(line);
                    }
                }
            });
            menu.response
                .on_hover_text(
                    Text::PrefabApplyMenuTip
                        .plain()
                        .replace("{field}", &row.field),
                )
                .on_disabled_hover_text(blocked.unwrap_or_default());
        });
        chosen
    }

    /// Write one override into the prefab `level` and refresh what uses it,
    /// as one Undo step. Every prefab on the way must still be on disk as
    /// the editor read it.
    pub(super) fn apply_override_to(
        &mut self,
        object: &str,
        property: &PrefabProperty,
        level: &str,
    ) -> Result<(), SceneError> {
        if self.prefab_stage.is_some() {
            let name = self
                .prefab_files
                .get(level)
                .map_or(level, |file| super::prefabs::prefab_name(&file.source));
            return Err(invalid(
                Text::PrefabApplyInStage.plain().replace("{name}", name),
            ));
        }
        let library = self.prefab_library();
        let root = project_directory(&self.path);
        let files = &self.prefab_files;
        for level in self.session.prefab_apply_levels(&library, object, property) {
            let Some(file) = files.get(&level.asset) else {
                continue;
            };
            rot_assets::verify_project_prefab(root, &file.source, &file.id, &file.bytes)
                .map_err(|error| invalid(error.to_string()))?;
        }
        let mut published = Vec::new();
        let revision = self.session.revision();
        self.session.apply_prefab_override_at(
            revision,
            (object, property),
            level,
            &library,
            |edit| {
                published.push(super::prefabs::publish(root, files, edit)?);
                Ok(())
            },
        )?;
        let name = self.prefab_display_name(level);
        self.session.label_edit(
            revision,
            Text::PrefabApplyHistory.plain().replace("{prefab}", &name),
        );
        for edit in published {
            self.accept_prefab_edit(edit);
        }
        self.warn_prefab_drops(&name);
        self.refresh();
        Ok(())
    }
}
