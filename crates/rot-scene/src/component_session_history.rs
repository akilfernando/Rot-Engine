//! Join or drop a run of history entries, for commands made of several edits.
use super::{ComponentSession, HistoryEntry, HistoryOrigin};

impl ComponentSession {
    /// Join every entry pushed after the first `len` into one Undo step with
    /// `label` and `origin`. Undo applies the newest changes first, so the
    /// joined entry keeps that order and the oldest entry's saved state.
    /// Returns false, leaving the entries separate, when there is nothing to
    /// join, the redo stack is not empty, or an entry also edits a prefab or
    /// project file (those publish one file per step).
    pub fn squash_history_since(
        &mut self,
        len: usize,
        label: impl Into<String>,
        origin: HistoryOrigin,
    ) -> bool {
        if self.undo.len() <= len
            || !self.redo.is_empty()
            || self.undo[len..]
                .iter()
                .any(|entry| entry.prefab_file.is_some() || entry.project_file.is_some())
        {
            return false;
        }
        let run = self.undo.split_off(len);
        let state = run[0].state;
        let creation_revision = run[run.len() - 1].creation_revision;
        let changes = run
            .into_iter()
            .rev()
            .flat_map(|entry| entry.changes)
            .collect();
        self.undo.push(HistoryEntry {
            label: Some(label.into()),
            origin,
            creation_revision,
            changes,
            state,
            prefab_file: None,
            project_file: None,
        });
        true
    }

    /// Forget the newest `count` Redo entries, after a failed command was
    /// undone step by step, so it leaves no trace in the history.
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
}
