//! Whether a person allows a project's import and build scripts to run, in
//! the editor's own preferences. Never in the project: a project from
//! somebody else must not be able to answer for the person. Only
//! `answer_project_scripts` and the switches on the General page write it.
use super::Workspace;
use crate::strings::Text;
use eframe::egui;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Projects whose answer is remembered. The oldest one is forgotten first,
/// which asks again there.
const MAX_PROJECTS: usize = 64;

/// None without an answer, so older editors read a file that has none.
pub(super) fn json(answers: &[(PathBuf, bool)]) -> Option<Value> {
    (!answers.is_empty()).then(|| {
        answers
            .iter()
            .map(|(project, allowed)| json!({"project": project, "allowed": allowed}))
            .collect()
    })
}

/// `[{"project": PATH, "allowed": true}]`, each folder once.
pub(super) fn parse(value: &Value) -> Result<Vec<(PathBuf, bool)>, String> {
    let invalid = || "Invalid project_scripts preference.".to_string();
    let entries = value
        .as_array()
        .filter(|entries| entries.len() <= MAX_PROJECTS)
        .ok_or_else(invalid)?;
    let mut answers: Vec<(PathBuf, bool)> = Vec::with_capacity(entries.len());
    for entry in entries {
        let project = entry["project"]
            .as_str()
            .filter(|path| path.len() <= 4096)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(invalid)?;
        let allowed = entry["allowed"].as_bool().ok_or_else(invalid)?;
        if entry.as_object().is_none_or(|object| object.len() != 2)
            || answers.iter().any(|(old, _)| old == &project)
        {
            return Err(invalid());
        }
        answers.push((project, allowed));
    }
    Ok(answers)
}

impl Workspace {
    /// The person's answer for the project in `root`: None before there is one.
    pub(crate) fn project_scripts(&self, root: &Path) -> Option<bool> {
        self.prefs
            .project_scripts
            .iter()
            .find(|(project, _)| project == root)
            .map(|(_, allowed)| *allowed)
    }

    /// Keep the person's answer for the project in `root`. An error says why
    /// it holds only until the editor closes.
    pub(crate) fn answer_project_scripts(
        &mut self,
        root: &Path,
        allowed: bool,
    ) -> Result<(), String> {
        let answers = &mut self.prefs.project_scripts;
        answers.retain(|(project, _)| project != root);
        answers.insert(0, (root.to_path_buf(), allowed));
        answers.truncate(MAX_PROJECTS);
        self.changed();
        self.persist()
    }

    /// Preferences, General: a switch for each project answered for.
    pub(super) fn project_scripts_group(&mut self, ui: &mut egui::Ui) {
        if self.prefs.project_scripts.is_empty() {
            return;
        }
        ui.add_space(crate::ui_kit::tokens::SPACE_S);
        ui.strong(Text::ProjectScripts.plain());
        for (project, allowed) in &mut self.prefs.project_scripts {
            let path = project.display().to_string();
            let name = project
                .file_name()
                .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
            ui.push_id(&path, |ui| ui.checkbox(allowed, name))
                .inner
                .on_hover_text(Text::ProjectScriptsHint.plain().replace("{project}", &path));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Preferences, SettingsPage};
    use super::*;

    #[test]
    fn answers_are_kept_per_project_and_checked() {
        assert!(Preferences::default()
            .json()
            .get("project_scripts")
            .is_none());
        let folder = tempfile::tempdir().unwrap();
        let (a, b) = (folder.path().join("a"), folder.path().join("b"));
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        assert_eq!(workspace.project_scripts(&a), None);
        workspace.answer_project_scripts(&a, true).unwrap();
        workspace.answer_project_scripts(&b, false).unwrap();
        let loaded = Workspace::at_for_test(file.clone());
        assert_eq!(loaded.project_scripts(&a), Some(true));
        assert_eq!(loaded.project_scripts(&b), Some(false));
        workspace.answer_project_scripts(&a, false).unwrap();
        let mut loaded = Workspace::at_for_test(file.clone());
        assert_eq!(loaded.project_scripts(&a), Some(false));
        // Reset on the page that shows the switches asks everywhere again.
        loaded.reset_page(SettingsPage::General);
        assert_eq!(loaded.project_scripts(&a), None);

        let saved: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let with = |answers: Value| {
            let mut value = saved.clone();
            value["project_scripts"] = answers;
            Preferences::parse(&serde_json::to_vec(&value).unwrap())
        };
        assert!(with(json!([{"project": b, "allowed": true}])).is_ok());
        for bad in [
            json!(true),
            json!([{"project": b}]),
            json!([{"project": b, "allowed": 1}]),
            json!([{"project": "relative", "allowed": true}]),
            json!([{"project": b, "allowed": true}, {"project": b, "allowed": false}]),
            json!([{"project": b, "allowed": true, "extra": 1}]),
        ] {
            assert!(with(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn past_the_limit_the_oldest_project_is_asked_again() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("editor.json");
        let mut workspace = Workspace::at_for_test(file.clone());
        let project = |index: usize| folder.path().join(format!("project-{index}"));
        for index in 0..=MAX_PROJECTS {
            workspace
                .answer_project_scripts(&project(index), true)
                .unwrap();
        }
        let loaded = Workspace::at_for_test(file);
        assert_eq!(loaded.project_scripts(&project(0)), None);
        assert_eq!(loaded.project_scripts(&project(1)), Some(true));
        assert_eq!(loaded.project_scripts(&project(MAX_PROJECTS)), Some(true));
    }

    #[test]
    fn an_answer_that_cannot_be_saved_still_holds_now() {
        let folder = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::detached();
        assert!(workspace
            .answer_project_scripts(folder.path(), false)
            .is_err());
        assert_eq!(workspace.project_scripts(folder.path()), Some(false));
    }
}
