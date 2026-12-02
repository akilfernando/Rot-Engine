//! Recent approved AI edits belong to the open document and its shared Undo history.
use super::{ComponentWorkspace, DeferredSelection};
use crate::strings::Text;
use eframe::egui;
use rot_scene::component_scene::{CommittedAiEdit, ComponentSession};
use std::collections::{HashMap, HashSet, VecDeque};

const MAX_RECENT_EDITS: usize = 64;

struct Entry {
    app: String,
    edit: CommittedAiEdit,
}

impl Entry {
    fn applied(&self, session: &ComponentSession) -> bool {
        let (cursor, _) = session.history_position();
        self.edit.history_index < cursor
            && session
                .history_action(self.edit.history_index)
                .is_some_and(|action| action.creation_revision == self.edit.creation_revision)
    }
}

#[derive(Default)]
pub(super) struct RecentActivity {
    entries: VecDeque<Entry>,
    target_names: HashMap<String, String>,
    target_revision: Option<u64>,
}

impl RecentActivity {
    pub(super) fn note(
        &mut self,
        session: &mut ComponentSession,
        previous: u64,
        label: Text,
        app: Option<String>,
    ) {
        if let Some(edit) = session.mark_ai_edit(previous, label.plain()) {
            self.push(Entry {
                app: app.unwrap_or_else(|| Text::AiActivityApp.plain().to_owned()),
                edit,
            });
        }
    }

    fn push(&mut self, entry: Entry) {
        if self.entries.len() == MAX_RECENT_EDITS {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
        self.target_revision = None;
    }

    fn update_targets(&mut self, session: &ComponentSession) {
        let revision = session.revision();
        if self.target_revision == Some(revision) {
            return;
        }
        let targets: HashSet<_> = self
            .entries
            .iter()
            .flat_map(|entry| entry.edit.object_ids.iter().map(String::as_str))
            .collect();
        self.target_names.clear();
        self.target_names.extend(
            session
                .scene()
                .objects
                .iter()
                .filter(|object| targets.contains(object.id.as_str()))
                .map(|object| (object.id.clone(), object.name.clone())),
        );
        self.target_revision = Some(revision);
    }
}

impl ComponentWorkspace {
    pub(super) fn note_ai_edit(&mut self, previous: u64, label: Text, app: Option<String>) {
        self.ai_activity
            .note(&mut self.session, previous, label, app);
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn recent_ai_asset_edit(&self) -> Option<(&str, u64, &[String])> {
        let entry = self.ai_activity.entries.back()?;
        Some((
            &entry.app,
            entry.edit.creation_revision,
            &entry.edit.object_ids,
        ))
    }

    pub(in crate::scene_editor) fn show_ai_activity(&mut self, ui: &mut egui::Ui) {
        if self.ai_activity.entries.is_empty() {
            ui.weak(Text::AiActivityEmpty.plain());
            return;
        }
        self.ai_activity.update_targets(&self.session);

        let mut selected = None;
        for (index, entry) in self.ai_activity.entries.iter().rev().enumerate() {
            if index != 0 {
                ui.separator();
            }
            ui.push_id(entry.edit.creation_revision, |ui| {
                ui.label(egui::RichText::new(&entry.edit.label).strong());
                ui.horizontal_wrapped(|ui| {
                    ui.weak(&entry.app);
                    ui.weak(
                        Text::AiActivityRevision
                            .plain()
                            .replace("{number}", &entry.edit.creation_revision.to_string()),
                    );
                    ui.weak(if entry.applied(&self.session) {
                        Text::AiActivityApplied.plain()
                    } else {
                        Text::AiActivityUndone.plain()
                    });
                });

                for id in &entry.edit.object_ids {
                    if let Some(name) = self.ai_activity.target_names.get(id) {
                        let target = ui.button(name).on_hover_text(id);
                        crate::editor_theme::paint_focus_ring(ui, &target);
                        if target.clicked() {
                            selected = Some(id.clone());
                        }
                    } else {
                        ui.weak(
                            Text::AiActivityTargetUnavailable
                                .plain()
                                .replace("{id}", id),
                        );
                    }
                }
                if entry.edit.additional_objects > 0 {
                    ui.weak(
                        Text::AiActivityMoreTargets
                            .plain()
                            .replace("{count}", &entry.edit.additional_objects.to_string()),
                    );
                }
            });
        }
        if let Some(id) = selected {
            self.select_from_panel(ui.ctx(), DeferredSelection::Objects(vec![id]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Action;
    use rot_scene::{component_scene::ComponentScene, Scene, Session};
    use serde_json::json;

    #[test]
    fn activity_tracks_changed_targets_and_shared_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let first = &scene.objects[0];
        let second = &scene.objects[1];
        let mut moved = first.transform.clone();
        moved.translation[1] += 1.0;
        let mut args = json!({
            "expected_session_token": "test",
            "expected_revision": "0",
            "transforms": [
                {"object_id": first.id, "transform": moved},
                {"object_id": second.id, "transform": second.transform},
            ]
        });
        let edit = |editor: &mut ComponentWorkspace, args: &serde_json::Value| {
            editor.ai_command_from_app("test", "scene_transform_many", args, Some("Codex".into()))
        };
        args["transforms"][1]["object_id"] = json!("missing");
        assert_eq!(
            edit(&mut editor, &args)["error"]["code"],
            "object_not_found"
        );
        assert!(editor.ai_activity.entries.is_empty());
        args["transforms"][1]["object_id"] = json!(second.id);
        assert_eq!(edit(&mut editor, &args)["result"]["revision"], "1");
        assert_eq!(edit(&mut editor, &args)["error"]["code"], "stale_revision");
        args["expected_revision"] = json!("1");
        assert_eq!(edit(&mut editor, &args)["result"]["diff_count"], 0);
        assert_eq!(editor.ai_activity.entries.len(), 1);
        let entry = &editor.ai_activity.entries[0];
        assert_eq!(entry.app, "Codex");
        assert_eq!(entry.edit.creation_revision, 1);
        assert_eq!(entry.edit.object_ids, [first.id.as_str()]);
        assert!(entry.applied(&editor.session));

        let removed = editor.ai_command_from_app(
            "test",
            "scene_delete",
            &json!({
                "expected_session_token": "test",
                "expected_revision": "1",
                "object_id": first.id,
            }),
            Some("Cursor".into()),
        );
        assert_eq!(removed["ok"], true, "{removed}");
        let entry = &editor.ai_activity.entries[1];
        assert_eq!(entry.app, "Cursor");
        assert!(entry.edit.object_ids.contains(&first.id));
        assert!(entry.applied(&editor.session));
        editor.ai_activity.update_targets(&editor.session);
        assert!(!editor.ai_activity.target_names.contains_key(&first.id));

        editor.command(Action::Undo);
        assert!(!editor.ai_activity.entries[1].applied(&editor.session));
        editor.ai_activity.update_targets(&editor.session);
        assert_eq!(editor.ai_activity.target_names[&first.id], first.name);
        editor.command(Action::Redo);
        assert!(editor.ai_activity.entries[1].applied(&editor.session));
        editor.command(Action::Undo);
        editor.command(Action::CreateEmpty);
        assert_eq!(editor.ai_activity.entries.len(), 2);
        assert!(!editor.ai_activity.entries[1].applied(&editor.session));
        assert!(editor.ai_activity.entries[0].applied(&editor.session));

        editor.session.save(&path).unwrap();
        assert_eq!(editor.ai_activity.entries.len(), 2);
        let replacement = ComponentWorkspace::open_in_project(
            path.clone(),
            ComponentSession::open(&path).unwrap(),
            Some(&mut editor),
        );
        assert!(replacement.ai_activity.entries.is_empty());
    }

    #[test]
    fn recent_activity_retains_only_the_latest_entries() {
        let mut activity = RecentActivity::default();
        for revision in 1..=100 {
            activity.push(Entry {
                app: Text::AiActivityApp.plain().into(),
                edit: CommittedAiEdit {
                    label: Text::HistoryEdit.plain().into(),
                    creation_revision: revision,
                    history_index: 0,
                    object_ids: Vec::new(),
                    additional_objects: 0,
                },
            });
        }
        assert_eq!(activity.entries.len(), MAX_RECENT_EDITS);
        assert_eq!(activity.entries.front().unwrap().edit.creation_revision, 37);
        assert_eq!(activity.entries.back().unwrap().edit.creation_revision, 100);
    }
}
