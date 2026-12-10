//! The project's Input Actions map: Project Settings → Input Actions and the
//! `behavior_action*` tools.
//!
//! The map lives in `.rot-project.json` and every scene in the project uses
//! it. Each edit replaces the whole map after checking the file still holds
//! the map it started from, and is one step in the shared Undo history
//! holding the map before and after. The open scene is not changed.
use super::super::project_startup::ProjectDirectory;
use super::ComponentWorkspace;
use crate::strings::Text;
use rot_scene::{
    component_scene::{ProjectFileEdit, ProjectPlayerEdit},
    input::{ActionDefinition, ActionMap},
    SceneError,
};
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "component_input_actions_tests.rs"]
mod tests;

/// The Undo history's record of the map.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputActionsProfile {
    pub actions: ActionMap,
}

impl InputActionsProfile {
    /// Whether a history step writes the project's Input Actions.
    pub(super) fn written_by(edit: Option<&ProjectFileEdit>) -> bool {
        matches!(edit, Some(ProjectFileEdit::Player(edit))
            if serde_json::from_slice::<Self>(&edit.before).is_ok())
    }
}

/// The page's and the tools' view of the project map. Drafts are tied to
/// the open scene and the shared history revision.
pub(crate) struct ProjectActions<'a> {
    pub(crate) scene_id: &'a str,
    pub(crate) revision: u64,
    pub(crate) map: &'a ActionMap,
}

impl crate::input_ui::ActionDocument for ProjectActions<'_> {
    fn supports_mouse(&self) -> bool {
        true
    }
    fn action_scene_id(&self) -> &str {
        self.scene_id
    }
    fn action_revision(&self) -> u64 {
        self.revision
    }
    fn action_map(&self) -> &ActionMap {
        self.map
    }
    fn contains_action_id(&self, id: &str) -> bool {
        self.map.contains_key(id)
    }
    fn allocate_action_ids(&self, count: usize) -> Result<Vec<String>, SceneError> {
        if count > rot_scene::input::MAX_ACTIONS {
            return Err(SceneError::Invalid("Too many action IDs requested.".into()));
        }
        Ok((1..)
            .map(|number| format!("action-{number}"))
            .filter(|id| !self.map.contains_key(id))
            .take(count)
            .collect())
    }
}

impl ComponentWorkspace {
    /// Whether this scene belongs to a project that can hold actions. A
    /// scene that has never been saved has no project.
    pub(super) fn input_actions_available(&self) -> bool {
        self.startup_project.is_ok() && self.session.path().is_some()
    }

    /// Read the map from the project again, as after Undo or when the page
    /// opens. A file that cannot be read keeps the last map.
    pub(super) fn refresh_input_actions(&mut self) {
        if let Ok(actions) = self
            .startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
            .and_then(|observed| observed.input_actions())
        {
            self.input_action_map = actions;
        }
    }

    /// Set or remove one action in one shared Undo step. The scene is not
    /// changed.
    pub(super) fn set_input_action(
        &mut self,
        expected: u64,
        id: &str,
        value: Option<ActionDefinition>,
    ) -> Result<u64, SceneError> {
        rot_scene::validate_id(id)?;
        if !self.input_actions_available() {
            return Err(SceneError::Invalid(
                Text::InputActionsNeedProject.plain().into(),
            ));
        }
        let observed = self
            .startup_project
            .as_ref()
            .map_err(Clone::clone)
            .and_then(ProjectDirectory::observe)
            .map_err(SceneError::Invalid)?;
        let before = observed.input_actions().map_err(SceneError::Invalid)?;
        let mut after = before.clone();
        match value {
            Some(definition) => {
                after.insert(id.to_owned(), definition);
            }
            None => {
                after.remove(id);
            }
        }
        let actual = self.session.revision();
        if expected != actual {
            return Err(SceneError::StaleRevision { expected, actual });
        }
        if before == after {
            self.input_action_map = after;
            return Ok(actual);
        }
        rot_scene::input::validate_action_map(&after)?;
        let encode = |actions: &ActionMap| {
            serde_json::to_vec(&InputActionsProfile {
                actions: actions.clone(),
            })
            .map(Into::into)
            .map_err(|failure| SceneError::Invalid(failure.to_string()))
        };
        let history = ProjectPlayerEdit {
            before: encode(&before)?,
            after: encode(&after)?,
        };
        let revision = self.session.edit_project_player(
            expected,
            Text::InputUiInputActions.plain(),
            history,
            || {
                observed
                    .replace_input_actions(&before, after.clone())
                    .map_err(SceneError::Invalid)
            },
        )?;
        self.input_action_map = after;
        Ok(revision)
    }
}
