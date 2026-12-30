//! Physics Material files in the editor: the files read from Assets, the
//! Inspector for a selected file, writing one as an Undo step, and sending
//! a changed file to a running Play session at once.
use super::{project_directory, ComponentWorkspace};
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui;
use rot_scene::component_scene::ProjectFileEdit;
use rot_scene::physics_material::{CombineRule, PhysicsMaterial, PHYSICS_MATERIAL_EXTENSION};
use rot_scene::SceneError;
use std::collections::BTreeMap;
use std::sync::Arc;

#[path = "physics_material_mcp.rs"]
pub(in crate::scene_editor) mod mcp;
#[cfg(test)]
#[path = "physics_material_tests.rs"]
mod tests;

/// The file name of `source` without its folder and ending.
pub(in crate::scene_editor) fn physics_material_name(source: &str) -> String {
    let leaf = source.rsplit('/').next().unwrap_or(source);
    leaf.strip_suffix(PHYSICS_MATERIAL_EXTENSION)
        .unwrap_or(leaf)
        .to_owned()
}

pub(in crate::scene_editor) fn combine_label(rule: CombineRule) -> Text {
    match rule {
        CombineRule::Average => Text::CombineAverage,
        CombineRule::Minimum => Text::CombineMinimum,
        CombineRule::Multiply => Text::CombineMultiply,
        CombineRule::Maximum => Text::CombineMaximum,
    }
}

/// A combine rule picker. Returns whether a rule was chosen.
fn combine_field(
    ui: &mut egui::Ui,
    label: Text,
    hint: Text,
    salt: &str,
    rule: &mut Option<CombineRule>,
    default: CombineRule,
) -> bool {
    let mut chosen = false;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
        let current = rule.unwrap_or(default);
        let focus = crate::scene_editor::combo_focus::ComboFocus::capture(ui, salt);
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(combine_label(current).plain())
            .show_ui(ui, |ui| {
                for choice in CombineRule::ALL {
                    if ui
                        .selectable_label(choice == current, combine_label(choice).plain())
                        .clicked()
                        && choice != current
                    {
                        *rule = Some(choice);
                        chosen = true;
                    }
                }
            });
        focus.restore(ui, &response.response, chosen);
        response
            .response
            .labelled_by(field_label)
            .on_hover_text(hint.plain());
    });
    chosen
}

/// A 0..1 number row. Returns whether the value is final: typed and left,
/// or a drag released.
fn unit_field(ui: &mut egui::Ui, label: Text, hint: Text, value: &mut f32) -> bool {
    let mut done = false;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
        let response =
            crate::scene_editor::component_field::number(ui, value, label, 0.01, 0.0..=1.0)
                .labelled_by(field_label);
        done = response.drag_stopped()
            || response.lost_focus()
            || (response.changed() && !response.dragged() && !response.has_focus());
        response.on_hover_text(hint.plain());
    });
    done
}

/// The four rows of a Physics Material. Returns whether the shown values
/// are final and should be written.
pub(in crate::scene_editor) fn material_fields(
    ui: &mut egui::Ui,
    material: &mut PhysicsMaterial,
) -> bool {
    let friction = unit_field(
        ui,
        Text::ColliderFriction,
        Text::PhysicsMaterialFrictionHint,
        &mut material.friction,
    );
    let bounce = unit_field(
        ui,
        Text::ColliderBounciness,
        Text::PhysicsMaterialBouncinessHint,
        &mut material.bounciness,
    );
    let friction_rule = combine_field(
        ui,
        Text::PhysicsMaterialFrictionCombine,
        Text::PhysicsMaterialFrictionCombineHint,
        "physics_material_friction_combine",
        &mut material.friction_combine,
        CombineRule::FRICTION_DEFAULT,
    );
    let bounce_rule = combine_field(
        ui,
        Text::PhysicsMaterialBounceCombine,
        Text::PhysicsMaterialBounceCombineHint,
        "physics_material_bounce_combine",
        &mut material.bounce_combine,
        CombineRule::BOUNCE_DEFAULT,
    );
    friction || bounce || friction_rule || bounce_rule
}

fn content_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

impl ComponentWorkspace {
    /// Keep the Physics Material files of an Assets snapshot, and send any
    /// whose values changed to a running Play session.
    pub(in crate::scene_editor) fn adopt_physics_materials(
        &mut self,
        files: Vec<rot_assets::PhysicsMaterialFile>,
    ) {
        let next: BTreeMap<_, _> = files
            .into_iter()
            .map(|file| (file.id.clone(), file))
            .collect();
        let changed: Vec<(String, PhysicsMaterial)> = next
            .values()
            .filter(|file| {
                self.physics_material_files
                    .get(&file.id)
                    .is_none_or(|old| old.hash != file.hash)
            })
            .filter_map(|file| {
                Some((
                    file.id.clone(),
                    PhysicsMaterial::read_json(&file.bytes).ok()?,
                ))
            })
            .collect();
        self.physics_material_files = next;
        self.send_physics_materials_to_play(changed);
    }

    /// A running Play session takes changed files at once: every Collider
    /// that names one changes its contacts without restarting. Returns
    /// whether Play took the change.
    fn send_physics_materials_to_play(&mut self, changed: Vec<(String, PhysicsMaterial)>) -> bool {
        if changed.is_empty() || !self.runtime.in_play_mode() {
            return false;
        }
        let patch = rot_behavior::LiveComponentPatch {
            physics_materials: changed.into_iter().collect(),
            ..Default::default()
        };
        self.runtime.submit_live_patch(patch)
    }

    /// Record a file this editor just wrote or restored. Returns whether a
    /// running Play session took the new values.
    pub(in crate::scene_editor) fn accept_physics_material_bytes(
        &mut self,
        asset: String,
        source: String,
        bytes: Arc<[u8]>,
    ) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        self.own_files.wrote(&asset);
        let read = PhysicsMaterial::read_json(&bytes).ok();
        self.physics_material_files.insert(
            asset.clone(),
            rot_assets::PhysicsMaterialFile {
                id: asset.clone(),
                source,
                hash: content_hash(&bytes),
                bytes,
            },
        );
        read.is_some_and(|material| self.send_physics_materials_to_play(vec![(asset, material)]))
    }

    /// Replace the file `asset` with `material` as one Undo step. Returns
    /// whether a running Play session took the new values.
    pub(in crate::scene_editor) fn write_physics_material(
        &mut self,
        asset: &str,
        material: &PhysicsMaterial,
    ) -> Result<bool, String> {
        material.validate().map_err(|error| error.to_string())?;
        let file = self
            .physics_material_files
            .get(asset)
            .cloned()
            .ok_or_else(|| Text::PhysicsMaterialNotFound.plain().to_owned())?;
        let after: Arc<[u8]> = material.to_json().into_bytes().into();
        if *after == *file.bytes {
            return Ok(false);
        }
        let root = project_directory(&self.path).to_path_buf();
        let edit = ProjectFileEdit::PhysicsMaterial {
            asset: asset.to_owned(),
            path: file.source.clone(),
            before: file.bytes.clone(),
            after: after.clone(),
        };
        let label = format!(
            "{} {}",
            Text::PhysicsMaterialEdit.plain(),
            physics_material_name(&file.source)
        );
        self.session
            .edit_project_file(self.session.revision(), &label, edit, || {
                rot_assets::publish_project_physics_material(
                    &root,
                    &file.source,
                    asset,
                    Some(&file.bytes),
                    Some(&after),
                )
                .map_err(|error| SceneError::Invalid(error.to_string()))
            })
            .map_err(|error| match error {
                SceneError::Invalid(message) => message,
                other => other.to_string(),
            })?;
        Ok(self.accept_physics_material_bytes(asset.to_owned(), file.source, after))
    }

    /// The Inspector for a Physics Material file selected in Assets.
    pub(in crate::scene_editor) fn physics_material_inspector(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) {
        let Some(id) = self.asset_browser.selected.clone() else {
            return;
        };
        let Some(file) = self.physics_material_files.get(&id).cloned() else {
            return;
        };
        ui.separator();
        let saved = match PhysicsMaterial::read_json(&file.bytes) {
            Ok(material) => material,
            Err(error) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    Text::PhysicsMaterialUnreadable
                        .plain()
                        .replace("{error}", &error.to_string()),
                );
                return;
            }
        };
        let draft_id = egui::Id::unique("physics_material_draft").with((&id, &file.hash));
        let mut material = ui
            .data(|data| data.get_temp::<PhysicsMaterial>(draft_id))
            .unwrap_or(saved);
        let enabled = !blocked && !self.authored_edit_pending();
        let done = ui
            .add_enabled_ui(enabled, |ui| {
                ui.push_id(("physics_material", &id), |ui| {
                    material_fields(ui, &mut material)
                })
                .inner
            })
            .inner;
        if material == saved {
            ui.data_mut(|data| data.remove::<PhysicsMaterial>(draft_id));
        } else if done {
            ui.data_mut(|data| data.remove::<PhysicsMaterial>(draft_id));
            if let Err(error) = self.write_physics_material(&id, &material) {
                self.inspector_error = Some(error);
            }
        } else {
            ui.data_mut(|data| data.insert_temp(draft_id, material));
        }
    }
}
