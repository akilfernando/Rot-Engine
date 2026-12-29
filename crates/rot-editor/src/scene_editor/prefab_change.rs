//! Change Prefab: the Prefab row of a selected instance picks another
//! prefab. `rot-scene`'s `component_prefab_swap.rs` plans the change; this
//! lists what the plan drops, asks before dropping it, and says it again in
//! the Console. The row, its dialog and the MCP `scene_prefab` action
//! `change` all end in `commit_prefab_change`.
use super::component_declared_properties::{required_reference_field, ReferenceKind, References};
use super::component_inspector::component_label;
use super::ComponentWorkspace;
use crate::{editor_theme, strings::Text, ui_kit as kit};
use eframe::egui;
use rot_scene::component_scene::{PrefabChange, PrefabDrop, PrefabDropChange};
use rot_scene::SceneError;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "prefab_change_tests.rs"]
mod tests;

/// A planned change, with what it drops in the creator's words.
pub(super) struct Planned {
    plan: PrefabChange,
    asset: String,
    /// One line per dropped value or cleared reference.
    pub(super) lost: Vec<String>,
}

impl Planned {
    pub(super) fn plan(&self) -> &PrefabChange {
        &self.plan
    }
}

/// Change Prefab waiting for the creator's answer.
pub(super) struct Draft {
    planned: Planned,
    effect: String,
    focus_cancel: bool,
}

impl ComponentWorkspace {
    /// Plan the change without making it. `roots` are instance roots.
    pub(super) fn plan_prefab_change(
        &self,
        roots: &[&str],
        asset: &str,
    ) -> Result<Planned, SceneError> {
        if !self.prefab_files.contains_key(asset) {
            return Err(SceneError::Invalid(Text::PrefabUnavailable.plain().into()));
        }
        let library = self.prefab_library();
        let inside = self.prefab_stage.as_ref().map(|stage| &*stage.file.id);
        let plan = self
            .session
            .plan_prefab_change(roots, asset, inside, &library)?;
        let rows: Vec<_> = plan
            .roots
            .iter()
            .flat_map(|root| self.override_rows(root))
            .collect();
        let lost = plan
            .dropped
            .iter()
            .map(|item| match &item.change {
                PrefabDropChange::Override(property) => {
                    let label = rows
                        .iter()
                        .find(|row| row.object == item.object && &row.property == property)
                        .map_or(item.name.as_str(), |row| &row.label);
                    Text::PrefabLostValue.plain().replace("{value}", label)
                }
                _ => self.lost_text(item),
            })
            .collect();
        Ok(Planned {
            plan,
            asset: asset.to_owned(),
            lost,
        })
    }

    fn lost_text(&self, item: &PrefabDrop) -> String {
        let text = match &item.change {
            PrefabDropChange::Reference {
                component,
                field,
                now,
            } => {
                let part = self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .filter(|object| object.id == item.object)
                    .flat_map(|object| &object.components)
                    .find(|part| &part.id == component)
                    .map_or("", |part| component_label(&part.kind).plain());
                let text = match now {
                    _ if field.is_empty() => Text::PrefabLostTracks,
                    Some(_) => Text::PrefabLostTarget,
                    None => Text::PrefabLostReference,
                };
                text.plain()
                    .replace("{component}", part)
                    .replace("{field}", &super::prefab_overrides::field_name(field))
                    .replace("{target}", now.as_deref().unwrap_or_default())
            }
            PrefabDropChange::MovedChild(to) => {
                Text::PrefabLostMoved.plain().replace("{target}", to)
            }
            PrefabDropChange::GameCamera => Text::PrefabLostCamera.plain().to_owned(),
            PrefabDropChange::RenderTexture => Text::PrefabLostPicture.plain().to_owned(),
            PrefabDropChange::Override(_) | PrefabDropChange::BakedLight => {
                Text::PrefabLostBake.plain().to_owned()
            }
        };
        text.replace("{object}", &item.name)
    }

    /// Make the planned change, one Undo step, and say in the Console what
    /// it dropped.
    pub(super) fn commit_prefab_change(&mut self, planned: Planned) -> Result<(), SceneError> {
        let revision = self.session.revision();
        let warnings = planned.plan.warnings.clone();
        self.session.change_prefab(planned.plan)?;
        self.session
            .label_edit(revision, Text::PrefabChangeTitle.plain());
        self.warn_prefabs(&warnings);
        self.warn_prefabs(&planned.lost);
        self.refresh();
        Ok(())
    }

    /// Change the prefab, or first ask when that would lose something.
    fn begin_prefab_change(&mut self, roots: &[String], asset: &str) {
        let roots: Vec<&str> = roots.iter().map(String::as_str).collect();
        let result = self.plan_prefab_change(&roots, asset).and_then(|planned| {
            if planned.lost.is_empty() {
                return self.commit_prefab_change(planned);
            }
            self.prefab_change = Some(Draft {
                effect: self.change_effect(&planned),
                planned,
                focus_cancel: true,
            });
            Ok(())
        });
        self.report_prefab_result(Text::PrefabChangeError, result);
    }

    fn change_effect(&self, planned: &Planned) -> String {
        let prefab = self
            .prefab_files
            .get(&planned.asset)
            .map_or(planned.asset.as_str(), |file| {
                super::prefab_marks::display_name(&file.source)
            });
        let text = match planned.plan.roots.as_slice() {
            [root] => {
                let objects = &self.session.scene().objects;
                let name = objects
                    .iter()
                    .find(|object| &object.id == root)
                    .map_or(root.as_str(), |object| &object.name);
                Text::PrefabChangeOne.plain().replace("{name}", name)
            }
            roots => Text::PrefabChangeMany
                .plain()
                .replace("{count}", &roots.len().to_string()),
        };
        text.replace("{prefab}", prefab)
    }

    pub(super) fn show_prefab_change(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.prefab_change.take() else {
            return;
        };
        // An edit since the question was asked: ask again from the Inspector.
        if draft.planned.plan.revision() != self.session.revision() {
            return;
        }
        let screen = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::unique("change_prefab"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 48.0).clamp(260.0, 520.0));
                kit::dialog_heading(ui, Text::PrefabChangeTitle.plain());
                ui.label(&draft.effect);
                let kept = draft.planned.plan.kept;
                if kept > 0 {
                    ui.label(
                        Text::PrefabChangeKept
                            .plain()
                            .replace("{count}", &kept.to_string()),
                    );
                }
                ui.label(Text::PrefabChangeLost.plain());
                let height = (screen.height() - 240.0).clamp(48.0, 320.0);
                kit::dialog_body(ui, "change_prefab_lost", height, |ui| {
                    for line in &draft.planned.lost {
                        ui.add(egui::Label::new(line).wrap());
                    }
                });
                let cancel = Text::ComponentCancel.plain();
                let change = Text::PrefabChangeTitle.plain();
                kit::dialog_footer(ui, &[cancel, change], |ui| {
                    let cancel = kit::button(ui, cancel);
                    if std::mem::take(&mut draft.focus_cancel) {
                        cancel.request_focus();
                    }
                    let change = kit::primary_button(ui, change);
                    (cancel.clicked(), change.clicked())
                })
            });
        let (cancel, change) = modal.inner;
        let escape = modal.is_top_modal
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if cancel || escape {
            return;
        }
        if change {
            let result = self.commit_prefab_change(draft.planned);
            self.report_prefab_result(Text::PrefabChangeError, result);
            return;
        }
        self.prefab_change = Some(draft);
    }

    /// The inspected objects when each is an instance that can take another
    /// prefab.
    fn changeable_roots(&self) -> Option<Vec<String>> {
        let roots = self.inspected();
        let scene = self.session.scene();
        let open = self.session.prefab_root();
        (!roots.is_empty()
            && roots
                .iter()
                .all(|id| scene.prefabs.contains_key(id) && open != Some(id.as_str())))
        .then(|| {
            // Scene order, so messages name objects as the Hierarchy does.
            scene
                .objects
                .iter()
                .filter(|object| roots.contains(&object.id))
                .map(|object| object.id.clone())
                .collect()
        })
    }

    /// The Prefab row. Draws nothing unless every inspected object is an
    /// instance.
    pub(super) fn prefab_change_row(&mut self, ui: &mut egui::Ui, blocked: bool) -> bool {
        let Some(roots) = self.changeable_roots() else {
            return false;
        };
        let assets: std::collections::BTreeSet<&str> = roots
            .iter()
            .map(|root| self.session.scene().prefabs[root].asset.as_str())
            .collect();
        let shared = (assets.len() == 1)
            .then(|| assets.first().copied())
            .flatten();
        let can_edit = !blocked
            && !self.runtime.in_play_mode()
            && !self.authored_edit_pending()
            && self.inspector_scrub.is_none();
        let references = References {
            revision: self.session.revision(),
            audio: &self.audio_settings,
            objects: &self.session.scene().objects,
            assets: self.assets.as_ref(),
            prefabs: &self.prefab_files,
            materials: &self.material_files,
            scenes: self.scene_files.files(),
        };
        let name = Text::Prefab.plain();
        let (chosen, reveal) = kit::with_row_tip(ui, Some(Text::PrefabChangeTip.plain()), |ui| {
            kit::property_row_with_label(ui, name, |ui, label| {
                ui.add_enabled_ui(can_edit, |ui| {
                    ui.push_id("change_prefab", |ui| {
                        let kind = ReferenceKind::Prefab;
                        required_reference_field(ui, (name, label), kind, shared, &references)
                    })
                    .inner
                })
                .inner
            })
        });
        let chosen = chosen.filter(|asset| shared != Some(asset.as_str()));
        if let Some(reveal) = reveal {
            self.reveal_script_reference(reveal);
        }
        if let Some(asset) = chosen {
            self.begin_prefab_change(&roots, &asset);
        }
        true
    }
}
