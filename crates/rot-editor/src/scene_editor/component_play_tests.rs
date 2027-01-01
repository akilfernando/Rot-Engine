//! Play test files in the editor: Assets → Create → Play Test writes a
//! starter into the project's `Tests` folder, and a failed test opens its
//! file at the line. `play_checks/suite/play_tests.rs` runs them.
use super::{project_directory, ComponentWorkspace};
use crate::console::{Entry, Level, Location};
use crate::strings::Text;
use std::io::Write;
use std::path::Path;

const FOLDER: &str = "Tests";
/// Names tried before giving up: `play-test.lua`, `play-test-2.lua` and on.
const MAX_STARTERS: usize = 1_000;

/// Whether a Console location is a play test file rather than a game script.
pub(super) fn is_play_test(location: &Location) -> bool {
    location.asset.is_none()
        && location
            .path
            .strip_prefix("Tests/")
            .is_some_and(|file| file.ends_with(".lua") && !file.contains(['/', '\\']))
}

fn starter(scene: &str) -> String {
    // A scene file's name may hold quotes, which `{:?}` writes as Lua does.
    format!(
        r#"-- Run it with Window > Run All Play Checks.
return {{
    scene = {scene:?},

    tests = {{
        ["The scene plays for a second"] = function(t)
            t:wait(1)
            t:expect_equal(t:tick(), 60, "ticks")
        end,
    }},
}}
"#
    )
}

/// Write the starter under the first free name and return its path in the
/// project. No file is ever replaced.
fn create(project: &Path, scene: &str) -> Result<String, String> {
    let folder = project.join(FOLDER);
    match std::fs::create_dir(&folder) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
            return Err(error.to_string())
        }
        _ => {}
    }
    if !std::fs::symlink_metadata(&folder).is_ok_and(|meta| meta.is_dir()) {
        return Err(Text::PlayTestFolderBlocked.plain().into());
    }
    for number in 1..=MAX_STARTERS {
        let file = match number {
            1 => "play-test.lua".to_owned(),
            number => format!("play-test-{number}.lua"),
        };
        let path = folder.join(&file);
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match created {
            Ok(mut out) => {
                if let Err(error) = out.write_all(starter(scene).as_bytes()) {
                    drop(out);
                    let _ = std::fs::remove_file(&path);
                    return Err(error.to_string());
                }
                return Ok(format!("{FOLDER}/{file}"));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Err(Text::PlayTestNoFreeName.plain().into())
}

impl ComponentWorkspace {
    /// Assets → Create → Play Test: a starter for the open scene. The Console
    /// row it leaves opens the file.
    pub(super) fn create_play_test(&mut self) {
        let scene = self.path.file_name().and_then(|name| name.to_str());
        let created = match scene {
            Some(scene) => create(project_directory(&self.path), scene),
            None => Err(Text::PlayTestNeedsScene.plain().into()),
        };
        let source = Text::PlayTest.plain();
        match created {
            Ok(file) => self.console.push_entry(Entry {
                level: Level::Info,
                source,
                text: Text::PlayTestCreated.plain().replace("{file}", &file),
                location: Some(Location {
                    path: file,
                    line: 1,
                    asset: None,
                }),
                fault: None,
                show_in_status: true,
                repeats: 1,
            }),
            Err(error) => {
                let text = Text::PlayTestNotCreated.plain();
                self.console
                    .push(Level::Warning, source, text.replace("{error}", &error));
            }
        }
    }

    /// Open a test file in the External Editor of Preferences.
    pub(super) fn open_play_test(&mut self, location: &Location) {
        if let Err(error) = self.launch_play_test(location) {
            let text = Text::PlayTestNotOpened.plain();
            let text = text
                .replace("{file}", &format!("{}:{}", location.path, location.line))
                .replace("{error}", &error);
            self.console
                .push(Level::Warning, Text::PlayTest.plain(), text);
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    fn launch_play_test(&self, location: &Location) -> Result<(), String> {
        let mut command = self.play_test_command(location)?;
        #[cfg(windows)]
        {
            // An editor's own launcher may be a `.cmd` file.
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        // The editor may stay open; only its end is waited for.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    /// The External Editor with the test file and line.
    #[cfg(any(target_os = "linux", windows))]
    fn play_test_command(&self, location: &Location) -> Result<std::process::Command, String> {
        // Not `canonicalize`: its `\\?\` paths on Windows open in few editors.
        let project = std::path::absolute(project_directory(&self.path))
            .map_err(|error| error.to_string())?;
        let mut file = project.clone();
        file.extend(location.path.split('/'));
        let meta = std::fs::symlink_metadata(&file).map_err(|error| error.to_string())?;
        if !meta.is_file() {
            return Err(Text::PlayTestNotAFile.plain().into());
        }
        let editor = &self.workspace.prefs.external_editor;
        editor
            .project_command(&project, &file, Some(location.line))
            .map_err(|error| error.to_string())
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    fn launch_play_test(&self, _: &Location) -> Result<(), String> {
        Err(Text::PlayTestOpenByHand.plain().into())
    }
}

#[cfg(test)]
#[path = "component_play_tests_tests.rs"]
mod tests;
