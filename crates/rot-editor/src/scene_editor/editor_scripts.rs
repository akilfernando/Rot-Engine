//! Editor scripts: `<project>/Editor/*.lua` files listed in the Tools menu
//! and the command palette. A run edits the open scene through the
//! operations AI apps use, without being recorded as an AI edit, and becomes
//! one Undo step named after the script. A failed run is undone and leaves
//! no history.
use super::{project_directory, ComponentWorkspace};
use crate::console::Level;
use crate::strings::Text;
use eframe::egui;
use rot_scene::component_scene::HistoryOrigin;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;

const FOLDER: &str = "Editor";
const MAX_FILES: usize = 64;
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// The guard value scripts' calls carry. Only this runner checks it.
const SESSION_TOKEN: &str = "editor-script";

struct Entry {
    file: String,
    length: u64,
    text: String,
    name: Result<String, String>,
}

#[derive(Default)]
pub(super) struct EditorScripts {
    entries: Vec<Entry>,
    /// The last frame the Tools menu or the palette was drawn. A gap means
    /// it has just opened, which rereads the folder.
    shown_frame: Option<u64>,
}

impl EditorScripts {
    /// Reread `<project>/Editor/`. Unchanged files keep their evaluated name;
    /// new or changed ones are evaluated again. Returns Console messages for
    /// files that could not be listed.
    fn scan(&mut self, project: &Path) -> Vec<String> {
        let mut messages = Vec::new();
        let folder = project.join(FOLDER);
        let mut files: Vec<_> = match std::fs::read_dir(&folder) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let file = entry.file_name().into_string().ok()?;
                    let metadata = entry.path().symlink_metadata().ok()?;
                    (file.ends_with(".lua") && metadata.is_file()).then_some((file, metadata.len()))
                })
                .collect(),
            Err(_) => Vec::new(),
        };
        files.sort();
        if files.len() > MAX_FILES {
            messages.push(Text::EditorScriptTooMany.plain().to_owned());
            files.truncate(MAX_FILES);
        }
        let mut previous = std::mem::take(&mut self.entries);
        for (file, length) in files {
            let named = |text: &str| text.replace("{file}", &format!("{FOLDER}/{file}"));
            if length > MAX_FILE_BYTES {
                // Report a large file once, not at every rescan.
                let message = named(Text::EditorScriptTooLarge.plain());
                if !previous
                    .iter()
                    .any(|entry| entry.file == file && entry.length == length)
                {
                    messages.push(message.clone());
                }
                self.entries.push(Entry {
                    file,
                    length,
                    text: String::new(),
                    name: Err(message),
                });
                continue;
            }
            let text = match std::fs::read_to_string(folder.join(&file)) {
                Ok(text) => text,
                Err(error) => {
                    messages.push(
                        named(Text::EditorScriptNotLoaded.plain())
                            .replace("{error}", &error.to_string()),
                    );
                    continue;
                }
            };
            let known = previous.iter().position(|entry| {
                entry.file == file && entry.length == length && entry.text == text
            });
            let entry = match known {
                Some(index) => previous.swap_remove(index),
                None => {
                    let name = rot_behavior::editor_script_name(&format!("{FOLDER}/{file}"), &text);
                    if let Err(error) = &name {
                        messages.push(
                            named(Text::EditorScriptNotLoaded.plain()).replace("{error}", error),
                        );
                    }
                    Entry {
                        file,
                        length,
                        text,
                        name,
                    }
                }
            };
            self.entries.push(entry);
        }
        messages
    }

    fn names(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter_map(|entry| entry.name.as_ref().ok().cloned())
            .collect()
    }

    /// The file, source and name of the `index`th listed script.
    fn script(&self, index: usize) -> Option<(String, String, String)> {
        self.entries
            .iter()
            .filter_map(|entry| Some((entry, entry.name.as_ref().ok()?)))
            .nth(index)
            .map(|(entry, name)| (entry.file.clone(), entry.text.clone(), name.clone()))
    }
}

impl ComponentWorkspace {
    /// Read the project's editor scripts, as the project opens.
    pub(super) fn load_editor_scripts(&mut self) {
        let messages = self.editor_scripts.scan(project_directory(&self.path));
        for message in messages {
            self.console
                .push(Level::Warning, Text::EditorScriptSource.plain(), message);
        }
    }

    /// Tools → Reload Editor Scripts: evaluate every file again.
    pub(super) fn reload_editor_scripts(&mut self) {
        self.editor_scripts.entries.clear();
        self.load_editor_scripts();
        let count = self.editor_scripts.names().len();
        self.console.push(
            Level::Info,
            Text::EditorScriptSource.plain(),
            Text::EditorScriptsReloaded
                .plain()
                .replace("{count}", &count.to_string()),
        );
    }

    /// Script names for the Tools menu and the palette, reread when either opens.
    pub(super) fn editor_script_names(&mut self, ctx: &egui::Context) -> Vec<String> {
        let frame = ctx.cumulative_frame_nr();
        let opened = self
            .editor_scripts
            .shown_frame
            .is_none_or(|shown| frame > shown + 1);
        self.editor_scripts.shown_frame = Some(frame);
        if opened {
            self.load_editor_scripts();
        }
        self.editor_scripts.names()
    }

    /// Scripts edit the authored scene, so they wait for Play to stop and
    /// for any pending edit or transition to finish.
    pub(super) fn editor_scripts_runnable(&self) -> bool {
        !self.runtime.in_play_mode()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending()
    }

    pub(super) fn editor_scripts_menu(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let names = self.editor_script_names(ui.ctx());
        if names.is_empty() {
            ui.add_enabled(false, egui::Button::new(Text::NoEditorScripts.plain()));
            return;
        }
        let enabled = !blocked && self.editor_scripts_runnable();
        for (index, name) in names.iter().enumerate() {
            if ui
                .add_enabled(enabled, egui::Button::new(name))
                .on_disabled_hover_text(Text::EditorScriptUnavailable.plain())
                .clicked()
            {
                ui.close();
                self.run_editor_script(index);
            }
        }
    }

    /// Run the `index`th listed script as one Undo step named after it.
    pub(super) fn run_editor_script(&mut self, index: usize) {
        let Some((file, text, name)) = self.editor_scripts.script(index) else {
            return;
        };
        if !self.editor_scripts_runnable() {
            self.console.push(
                Level::Warning,
                Text::EditorScriptSource.plain(),
                Text::EditorScriptUnavailable.plain(),
            );
            return;
        }
        self.error = None;
        let (start, _) = self.session.history_position();
        let selection = (self.selection.clone(), self.selection_anchor.clone());
        let result = rot_behavior::run_editor_script(
            &format!("{FOLDER}/{file}"),
            &text,
            &mut Host { editor: self },
        );
        match result {
            Ok(()) => {
                self.session
                    .squash_history_since(start, name, HistoryOrigin::Script);
            }
            Err(error) => {
                self.roll_back_editor_script(start, selection);
                self.console.push(
                    Level::Error,
                    Text::EditorScriptSource.plain(),
                    Text::EditorScriptFailed
                        .plain()
                        .replace("{name}", &name)
                        .replace("{error}", &error),
                );
            }
        }
    }

    /// Undo what a failed run committed, forget those steps, and restore the
    /// selection, then refresh as the Undo command does.
    fn roll_back_editor_script(
        &mut self,
        start: usize,
        (selection, anchor): (HashSet<String>, Option<String>),
    ) {
        let mut undone = 0;
        while self.session.history_position().0 > start {
            if self.history_step(self.session.revision(), true).is_err() {
                break;
            }
            undone += 1;
        }
        self.session.discard_redo(undone);
        self.asset_browser.selected = None;
        self.selection = selection;
        self.selection_anchor = anchor;
        self.refresh();
    }
}

/// What a running script reaches: the selection and the allowed operations.
struct Host<'a> {
    editor: &'a mut ComponentWorkspace,
}

impl rot_behavior::EditorScriptHost for Host<'_> {
    fn selection(&mut self) -> Vec<String> {
        let editor = &*self.editor;
        let objects = &editor.session.scene().objects;
        let active = editor
            .selected_index
            .and_then(|index| objects.get(index))
            .map(|object| object.id.clone())
            .or_else(|| {
                editor
                    .selection_anchor
                    .clone()
                    .filter(|id| editor.selection.contains(id))
            });
        let mut ids: Vec<String> = active.iter().cloned().collect();
        ids.extend(
            objects
                .iter()
                .filter(|object| {
                    editor.selection.contains(&object.id) && Some(&object.id) != active.as_ref()
                })
                .map(|object| object.id.clone()),
        );
        ids
    }

    fn select(&mut self, ids: Vec<String>) -> Result<(), String> {
        let editor = &mut *self.editor;
        let present: HashSet<_> = editor
            .session
            .scene()
            .objects
            .iter()
            .map(|object| object.id.as_str())
            .collect();
        if let Some(missing) = ids.iter().find(|id| !present.contains(id.as_str())) {
            return Err(Text::EditorScriptNoObject.plain().replace("{id}", missing));
        }
        editor.asset_browser.selected = None;
        editor.selection_anchor = ids.first().cloned();
        editor.selection = ids.into_iter().collect();
        editor.rebuild_draft();
        Ok(())
    }

    fn call(&mut self, operation: &str, mut args: Value) -> Result<Value, String> {
        if !rot_behavior::EDITOR_SCRIPT_OPERATIONS.contains(&operation) {
            return Err(Text::EditorScriptRefused.plain().into());
        }
        let inspect = matches!(
            operation,
            "scene_inspect" | "scene_components_inspect" | "asset_inspect"
        );
        let map = args
            .as_object_mut()
            .ok_or(Text::EditorScriptRefused.plain())?;
        if !inspect || map.contains_key("expected_revision") {
            map.insert("expected_session_token".into(), json!(SESSION_TOKEN));
        }
        if !inspect {
            map.insert(
                "expected_revision".into(),
                json!(self.editor.session.revision().to_string()),
            );
        }
        #[cfg(any(unix, windows))]
        {
            let mut result = self
                .editor
                .route_ai_command(SESSION_TOKEN, operation, &args)
                .map_err(|(code, message)| format!("{message} ({code})"))?;
            // Continuation pages pin the revision, as they do for AI apps.
            if let Some(result) = result.as_object_mut() {
                result.insert(
                    "revision".into(),
                    json!(self.editor.session.revision().to_string()),
                );
            }
            Ok(result)
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = args;
            Err(Text::EditorScriptRefused.plain().into())
        }
    }

    fn print(&mut self, line: String) {
        self.editor
            .console
            .push(Level::Info, Text::EditorScriptSource.plain(), line);
    }
}

#[cfg(test)]
#[path = "editor_scripts_tests.rs"]
mod tests;
