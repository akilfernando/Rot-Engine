//! Join or drop a run of history entries, for commands made of several edits.
use super::{ComponentSession, HistoryEntry, HistoryOrigin};

/// The Redo entries a guarded command set aside, and how many Undo entries
/// were applied when it started.
#[derive(Clone)]
pub(super) struct HeldRedo {
    undo_len: usize,
    entries: Vec<HistoryEntry>,
}

impl ComponentSession {
    /// Undo, Redo and any Redo held aside by a running guarded command.
    pub(super) fn history_entries(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.undo
            .iter()
            .chain(&self.redo)
            .chain(self.held_redo.iter().flat_map(|held| &held.entries))
    }

    /// Set the pending Redo aside before a command made of several edits,
    /// such as an editor script. While it runs, Redo is empty and each edit
    /// commits as usual. `release_redo` brings the entries back if the
    /// command leaves no step applied. A second hold before release keeps
    /// the first.
    pub fn hold_redo(&mut self) {
        if self.held_redo.is_none() {
            self.held_redo = Some(HeldRedo {
                undo_len: self.undo.len(),
                entries: std::mem::take(&mut self.redo),
            });
        }
    }

    /// End a hold. When Undo is back where it started (the command changed
    /// nothing, or its steps were all undone), the held entries replace
    /// whatever Redo holds, which can only be the command's own undone
    /// steps. When the command left a step applied, it diverged from the
    /// held entries, so they are dropped as an ordinary edit drops Redo.
    /// Returns whether the held entries came back.
    pub fn release_redo(&mut self) -> bool {
        let Some(held) = self.held_redo.take() else {
            return false;
        };
        if self.undo.len() != held.undo_len {
            return false;
        }
        self.redo = held.entries;
        true
    }

    /// Join every entry pushed after the first `len` into one Undo step with
    /// `label` and `origin`. Undo applies the newest changes first, so the
    /// joined entry keeps that order and the oldest entry's saved state.
    /// Returns false, leaving the entries separate, when there is nothing to
    /// join, the redo stack is not empty, or an entry also edits a project
    /// file (those publish one file per step). Prefab files join: Undo of
    /// the joined step writes each back, newest first.
    pub fn squash_history_since(
        &mut self,
        len: usize,
        label: impl Into<String>,
        origin: HistoryOrigin,
    ) -> bool {
        self.squash_history(len, Some(label.into()), origin)
    }

    /// Join every entry pushed after the first `len` into one Undo step that
    /// keeps the oldest entry's label and origin, so a command that adjusts
    /// what it has just made shows the same step as the plain command.
    pub fn join_history_since(&mut self, len: usize) -> bool {
        let Some((label, origin)) = self
            .undo
            .get(len)
            .map(|entry| (entry.label.clone(), entry.origin))
        else {
            return false;
        };
        self.squash_history(len, label, origin)
    }

    fn squash_history(&mut self, len: usize, label: Option<String>, origin: HistoryOrigin) -> bool {
        if self.undo.len() <= len
            || !self.redo.is_empty()
            || self.undo[len..]
                .iter()
                .any(|entry| entry.project_file.is_some())
        {
            return false;
        }
        let run = self.undo.split_off(len);
        let state = run[0].state;
        let creation_revision = run[run.len() - 1].creation_revision;
        // Undo walks the run backwards: newest step's changes and files first.
        let mut changes = Vec::new();
        let mut prefab_files = Vec::new();
        for entry in run.into_iter().rev() {
            changes.extend(entry.changes);
            prefab_files.extend(entry.prefab_files);
        }
        self.undo.push(HistoryEntry {
            label,
            origin,
            creation_revision,
            changes,
            state,
            prefab_files,
            project_file: None,
        });
        true
    }

    /// Forget the newest `count` Redo entries, after a failed command was
    /// undone step by step, so it leaves no trace in the history. A held
    /// Redo is not affected.
    pub fn discard_redo(&mut self, count: usize) {
        let keep = self.redo.len().saturating_sub(count);
        self.redo.truncate(keep);
    }
}

#[cfg(test)]
mod tests {
    use crate::component_scene::{ComponentScene, ComponentSession, HistoryOrigin};
    use crate::{Scene, Session};

    fn session() -> ComponentSession {
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        ComponentSession::new(scene).unwrap()
    }

    fn bytes(session: &ComponentSession) -> Vec<u8> {
        serde_json::to_vec(session.scene()).unwrap()
    }

    #[test]
    fn three_edits_become_one_step_and_undo_redo_restore_each_state_exactly() {
        let mut session = session();
        let mut object = session.scene().objects[0].clone();
        object.name = "Before".into();
        session.put_object(0, object.clone()).unwrap();
        session.label_edit(0, "Rename");
        let before = bytes(&session);
        let before_dirty = session.is_dirty();
        let len = session.history_position().0;

        object.name = "First".into();
        session.put_object(1, object.clone()).unwrap();
        let copied = session
            .duplicate_selection(2, &[object.id.as_str()])
            .unwrap();
        let mut moved = object.clone();
        moved.transform.translation[0] += 4.0;
        session.put_object(3, moved).unwrap();
        session
            .remove_subtrees(4, &[copied.root_ids[0].as_str()])
            .unwrap();
        assert_eq!(session.history_position(), (len + 4, len + 4));
        let after = bytes(&session);
        assert_ne!(before, after);

        assert!(session.squash_history_since(len, "Scatter Copies", HistoryOrigin::Script));
        assert_eq!(session.history_position(), (len + 1, len + 1));
        let action = session.history_action(len).unwrap();
        assert_eq!(action.label, Some("Scatter Copies"));
        assert_eq!(action.origin, HistoryOrigin::Script);
        assert_eq!(action.creation_revision, 5);
        assert_eq!(session.history_label(true), Some("Scatter Copies"));
        // Earlier entries keep their own step.
        assert_eq!(session.history_action(0).unwrap().label, Some("Rename"));

        session.undo(5).unwrap();
        assert_eq!(bytes(&session), before);
        assert_eq!(session.is_dirty(), before_dirty);
        assert_eq!(session.history_position(), (len, len + 1));
        session.redo(6).unwrap();
        assert_eq!(bytes(&session), after);
        session.undo(7).unwrap();
        assert_eq!(bytes(&session), before);
        session.undo(8).unwrap();
        assert_eq!(session.history_position(), (0, 2));
    }

    #[test]
    fn squash_refuses_empty_runs_and_pending_redo() {
        let mut session = session();
        assert!(!session.squash_history_since(0, "Nothing", HistoryOrigin::Script));
        let mut object = session.scene().objects[0].clone();
        object.name = "One".into();
        session.put_object(0, object.clone()).unwrap();
        object.name = "Two".into();
        session.put_object(1, object).unwrap();
        session.undo(2).unwrap();
        assert!(!session.squash_history_since(0, "Partial", HistoryOrigin::Script));
        assert_eq!(session.history_position(), (1, 2));
        session.discard_redo(1);
        assert_eq!(session.history_position(), (1, 1));
        assert!(session.squash_history_since(0, "One", HistoryOrigin::Script));
        assert_eq!(session.history_action(0).unwrap().label, Some("One"));
    }

    #[test]
    fn held_redo_returns_after_an_undone_command_and_keeps_its_label_and_author() {
        let mut session = session();
        let mut object = session.scene().objects[0].clone();
        object.name = "Mine".into();
        session.put_object(0, object.clone()).unwrap();
        session.label_edit(0, "Rename");
        session.mark_ai_edit(0, "AI edit");
        let edited = bytes(&session);
        session.undo(1).unwrap();
        let before = bytes(&session);

        session.hold_redo();
        assert_eq!(session.history_position(), (0, 0));
        object.name = "Run".into();
        session.put_object(2, object.clone()).unwrap();
        session.undo(3).unwrap();
        session.discard_redo(1);
        assert!(session.release_redo());
        assert_eq!(bytes(&session), before);
        assert_eq!(session.history_position(), (0, 1));
        let action = session.history_action(0).unwrap();
        assert_eq!(action.label, Some("Rename"));
        assert_eq!(action.origin, HistoryOrigin::Ai);
        assert_eq!(action.creation_revision, 1);
        session.redo(4).unwrap();
        assert_eq!(bytes(&session), edited);

        // A command that commits nothing gets Redo back too.
        session.undo(5).unwrap();
        session.hold_redo();
        assert!(session.release_redo());
        assert_eq!(session.history_position(), (0, 1));
        // Without a hold there is nothing to release.
        assert!(!session.release_redo());
        assert_eq!(session.history_position(), (0, 1));
    }

    #[test]
    fn a_command_that_leaves_a_step_applied_drops_the_held_redo() {
        let mut session = session();
        let mut object = session.scene().objects[0].clone();
        object.name = "Mine".into();
        session.put_object(0, object.clone()).unwrap();
        session.undo(1).unwrap();
        session.hold_redo();
        object.name = "First".into();
        session.put_object(2, object.clone()).unwrap();
        object.name = "Second".into();
        session.put_object(3, object).unwrap();
        assert!(session.squash_history_since(0, "Script", HistoryOrigin::Script));
        assert!(!session.release_redo());
        assert_eq!(session.history_position(), (1, 1));
        assert_eq!(session.history_label(false), None);
    }

    #[test]
    fn held_redo_still_reserves_its_action_ids() {
        let mut session = session();
        let id = session.allocate_action_ids(1).unwrap().remove(0);
        session
            .set_action(0, &id, Some(crate::input::ActionDefinition::default()))
            .unwrap();
        session.undo(1).unwrap();
        assert!(session.contains_action_id(&id));
        session.hold_redo();
        assert!(session.contains_action_id(&id));
    }

    #[test]
    fn squash_leaves_project_file_edits_as_separate_steps() {
        use crate::component_scene::ProjectPlayerEdit;
        let mut session = session();
        let mut object = session.scene().objects[0].clone();
        object.name = "Renamed".into();
        session.put_object(0, object).unwrap();
        let edit = ProjectPlayerEdit {
            before: b"{}".as_slice().into(),
            after: br#"{"x":1}"#.as_slice().into(),
        };
        session
            .edit_project_player(1, "Player", edit, || Ok(()))
            .unwrap();
        assert!(!session.squash_history_since(0, "Mixed", HistoryOrigin::Script));
        assert_eq!(session.history_position(), (2, 2));
        assert_eq!(session.history_action(1).unwrap().label, Some("Player"));
        assert_eq!(
            session.history_action(0).unwrap().origin,
            HistoryOrigin::Editor
        );
    }

    #[test]
    fn a_terrain_stroke_between_scene_edits_undoes_and_redoes_in_order() {
        use crate::component_scene::ProjectFileEdit;
        use crate::SceneError;
        let mut session = session();
        let mut object = session.scene().objects[0].clone();
        let named = |session: &ComponentSession| session.scene().objects[0].name.clone();
        object.name = "First".into();
        session.put_object(0, object.clone()).unwrap();
        // The file after the stroke wrote it, held outside the session.
        let mut file: Vec<u8> = b"hill".to_vec();
        let stroke = ProjectFileEdit::Terrain {
            path: "Assets/Terrain.terrain".into(),
            before: b"flat".as_slice().into(),
            after: b"hill".as_slice().into(),
        };
        let state = session.revision();
        session
            .edit_project_file(1, "Sculpt Terrain", stroke, || Ok(()))
            .unwrap();
        assert_eq!(session.revision(), 2);
        object.name = "Second".into();
        session.put_object(2, object).unwrap();
        assert_eq!(session.history_position(), (3, 3));
        assert_eq!(
            session.history_action(1).unwrap().label,
            Some("Sculpt Terrain")
        );

        // Publishing compares the file with the edit's `before` and writes
        // its `after`, the way the editor publishes a `.terrain` file.
        let publish = |file: &mut Vec<u8>, edit: &ProjectFileEdit| {
            let ProjectFileEdit::Terrain {
                path,
                before,
                after,
            } = edit
            else {
                panic!("a terrain edit");
            };
            assert_eq!(path, "Assets/Terrain.terrain");
            if file.as_slice() != &before[..] {
                return Err(SceneError::Invalid("changed on disk".into()));
            }
            *file = after.to_vec();
            Ok(())
        };
        let step = |session: &mut ComponentSession, file: &mut Vec<u8>, undo: bool| {
            let revision = session.revision();
            session.move_history_with_project(
                revision,
                undo,
                |_| unreachable!("no prefab"),
                |edit| publish(file, edit),
            )
        };
        step(&mut session, &mut file, true).unwrap();
        assert_eq!(
            (named(&session).as_str(), file.as_slice()),
            ("First", &b"hill"[..])
        );
        step(&mut session, &mut file, true).unwrap();
        assert_eq!(
            (named(&session).as_str(), file.as_slice()),
            ("First", &b"flat"[..])
        );
        assert!(session.revision() > state);
        step(&mut session, &mut file, true).unwrap();
        assert_ne!(named(&session), "First");
        step(&mut session, &mut file, false).unwrap();
        step(&mut session, &mut file, false).unwrap();
        assert_eq!(file, b"hill");
        step(&mut session, &mut file, false).unwrap();
        assert_eq!(named(&session), "Second");

        // A file changed on disk meanwhile: Undo refuses and history stays.
        step(&mut session, &mut file, true).unwrap();
        file = b"edited elsewhere".to_vec();
        let (position, revision) = (session.history_position(), session.revision());
        assert!(step(&mut session, &mut file, true).is_err());
        assert_eq!(session.history_position(), position);
        assert_eq!(session.revision(), revision);
        assert_eq!(file, b"edited elsewhere");
        assert_eq!(session.history_label(true), Some("Sculpt Terrain"));
    }
}
