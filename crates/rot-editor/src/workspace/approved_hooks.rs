//! Which hooks a person agreed to run when committing in a project, in
//! `approved-hooks/<hash>.json` beside the preferences, as `open_scenes`
//! keeps its files. It is not in the project: a repository must not be able
//! to agree for the person.
use super::{PreferenceLock, Workspace};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    /// Of the hooks' names and contents: another one asks again.
    fingerprint: String,
}

impl Workspace {
    fn approved_hooks_path(&self, project: &Path) -> Result<Option<PathBuf>, String> {
        let Some(state) = &self.storage.path else {
            return Ok(None);
        };
        let project = project.canonicalize().map_err(|error| error.to_string())?;
        let id = Sha256::digest(project.as_os_str().as_encoded_bytes());
        Ok(Some(
            state
                .with_file_name("approved-hooks")
                .join(format!("{id:x}.json")),
        ))
    }

    /// A file that cannot be read counts as none, which asks again.
    pub(crate) fn approved_hooks(&self, project: &Path) -> Option<String> {
        let path = self.approved_hooks_path(project).ok()??;
        let bytes = rot_assets::read_regular_file(&path, 4096).ok()?;
        let stored: Stored = serde_json::from_slice(&bytes).ok()?;
        Some(stored.fingerprint)
    }

    pub(crate) fn approve_hooks(&self, project: &Path, fingerprint: &str) -> Result<(), String> {
        let text = |error: std::io::Error| error.to_string();
        let Some(path) = self.approved_hooks_path(project)? else {
            return Err(crate::strings::Text::VersionControlNoState.plain().into());
        };
        let parent = path.parent().expect("a folder");
        std::fs::create_dir_all(parent).map_err(text)?;
        let lock = PreferenceLock::acquire(&path)?;
        let mut output = tempfile::NamedTempFile::new_in(parent).map_err(text)?;
        let stored = Stored {
            fingerprint: fingerprint.to_owned(),
        };
        serde_json::to_writer(&mut output, &stored).map_err(|error| error.to_string())?;
        output.as_file().sync_all().map_err(text)?;
        output
            .persist(&lock.path)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_holds_for_one_project_and_one_set_of_hooks() {
        let folder = tempfile::tempdir().unwrap();
        let (village, city) = (folder.path().join("village"), folder.path().join("city"));
        std::fs::create_dir(&village).unwrap();
        std::fs::create_dir(&city).unwrap();
        let workspace = Workspace::at_for_test(folder.path().join("editor.json"));
        assert_eq!(workspace.approved_hooks(&village), None);
        workspace.approve_hooks(&village, "abc").unwrap();
        assert_eq!(workspace.approved_hooks(&village).as_deref(), Some("abc"));
        assert_eq!(workspace.approved_hooks(&city), None);
        workspace.approve_hooks(&village, "def").unwrap();
        assert_eq!(workspace.approved_hooks(&village).as_deref(), Some("def"));
        // Nothing is written into the project.
        assert_eq!(std::fs::read_dir(&village).unwrap().count(), 0);
        let stored = workspace.approved_hooks_path(&village).unwrap().unwrap();
        std::fs::write(stored, "{").unwrap();
        assert_eq!(workspace.approved_hooks(&village), None);
    }
}
