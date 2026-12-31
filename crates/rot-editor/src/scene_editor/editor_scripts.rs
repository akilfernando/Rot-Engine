//! Editor scripts: `<project>/Editor/*.lua` files listed in the Tools menu
//! and the command palette. A run edits the open scene through the
//! operations AI apps use, without being recorded as an AI edit, and becomes
//! one Undo step named after the script. A failed run is undone and leaves
//! no history: a Redo pending before it is still there afterwards.
//!
//! A run may write text files under Assets (`editor_script_files.rs`). They
//! are not part of Undo: they take their names when the run succeeds, the
//! Console lists them, and a run that fails puts Assets back as it was.
//!
//! What a file declares (its name, `arguments` and `inspector` buttons) is
//! read once per file text. Menus, the arguments dialog and the Inspector
//! draw from that data; Lua runs only when the creator chooses a command,
//! at the start of the next frame.
use super::{project_directory, ComponentWorkspace, HistoryStepError};
use crate::console::Level;
use crate::strings::Text;
use eframe::egui;
use rot_behavior::{EditorScriptContext, EditorScriptDeclaration};
use rot_scene::component_scene::HistoryOrigin;
use rot_scene::PropertyValue;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[path = "editor_script_buttons.rs"]
pub(in crate::scene_editor) mod buttons;
#[path = "editor_script_canvas.rs"]
pub(in crate::scene_editor) mod canvas;
#[path = "editor_script_dialog.rs"]
mod dialog;
#[path = "editor_script_files.rs"]
mod files;
#[path = "editor_script_gizmos.rs"]
mod gizmos;
#[path = "editor_script_headless.rs"]
pub(in crate::scene_editor) mod headless;
#[path = "editor_script_panel.rs"]
mod panel;
#[path = "editor_script_permission.rs"]
mod permission;
#[path = "editor_script_reload.rs"]
mod reload;
#[path = "editor_script_shortcuts.rs"]
mod shortcuts;

pub(in crate::scene_editor) use files::{plain_names, shown as shown_path};
#[cfg(any(target_os = "linux", windows))]
pub(in crate::scene_editor) use permission::ProjectScripts;

const FOLDER: &str = "Editor";
const MAX_FILES: usize = 64;
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// The guard value scripts' calls carry. Only this runner checks it.
const SESSION_TOKEN: &str = "editor-script";

type Arguments = Vec<(String, PropertyValue)>;

struct Entry {
    file: String,
    length: u64,
    text: String,
    declaration: Result<EditorScriptDeclaration, String>,
    /// The text on disk that did not load. `text` and `declaration` are
    /// the last version that did, which keeps working until the file loads.
    broken: Option<String>,
    /// The import and build functions of the text that did not load.
    unloaded: Option<permission::Unloaded>,
}

/// A chosen command, run at the start of the next frame.
struct Run {
    file: String,
    arguments: Arguments,
    context: EditorScriptContext,
    /// A Script Panels button: `context.button` is its label.
    panel: bool,
    /// A released Scene view handle: run `gizmos.on_handle` instead.
    handle: Option<HandleRun>,
}

/// What a script's Lua left to keep or take back, before its files take
/// their names and its steps are joined.
struct Ran {
    /// The history position and the selection before the run.
    start: usize,
    selection: (HashSet<String>, Option<String>),
    result: Result<(), String>,
    report: Vec<rot_behavior::EditorScriptReportLine>,
    files: files::RunFiles,
    /// The prefab files saved or applied to, as `Assets/...` paths.
    prefabs: Vec<String>,
    /// What a run with no window printed.
    log: Vec<String>,
}

/// The handle a creator released, and its new value.
struct HandleRun {
    object: String,
    id: String,
    value: rot_behavior::EditorHandleValue,
}

#[derive(Default)]
pub(in crate::scene_editor) struct EditorScripts {
    entries: Vec<Entry>,
    /// The last frame the Tools menu or the palette was drawn. A gap means
    /// it has just opened, which rereads the folder.
    shown_frame: Option<u64>,
    /// The arguments last entered for each file, for this session.
    remembered: HashMap<String, Arguments>,
    dialog: Option<dialog::Draft>,
    queued: Option<Run>,
    panel: panel::Panel,
    shortcuts: shortcuts::Shortcuts,
    /// Reload on save: what the Assets watcher saw change in `Editor/`.
    save_reload: reload::SaveReload,
    /// Scene view gizmos from scripts that declare them.
    gizmos: gizmos::Gizmos,
    /// Panel and Inspector drawings, with what each was drawn from.
    drawings: canvas::Drawings,
    /// The question whether import and build scripts may run, while open.
    question: Option<permission::Question>,
    /// The same question from the Build dialog.
    build_question: Option<permission::Question>,
    /// The scene is being replaced and has handed its preferences on, with
    /// the answer: the worker keeps the scripts it has.
    pub(in crate::scene_editor) answer_away: bool,
}

impl EditorScripts {
    /// Reread `<project>/Editor/`. Unchanged files keep their evaluated name;
    /// new or changed ones are evaluated again; `force` evaluates every
    /// file again. A file that no longer loads keeps its last version that
    /// did, and its error is reported once. Returns Console messages for
    /// files that could not be listed.
    fn scan(&mut self, project: &Path, force: bool) -> Vec<String> {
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
                let unloaded = permission::Unloaded::unread(&folder.join(&file), &message);
                self.entries.push(Entry {
                    file,
                    length,
                    text: String::new(),
                    declaration: Err(message),
                    broken: None,
                    unloaded: Some(unloaded),
                });
                continue;
            }
            // The last version of this file that loaded, if any.
            let working = previous
                .iter()
                .position(|entry| entry.file == file && entry.declaration.is_ok());
            let text = match std::fs::read_to_string(folder.join(&file)) {
                Ok(text) => text,
                Err(error) => {
                    // Taken away since the folder was listed.
                    if error.kind() == std::io::ErrorKind::NotFound {
                        continue;
                    }
                    let message = named(Text::EditorScriptNotLoaded.plain())
                        .replace("{error}", &error.to_string());
                    messages.push(message.clone());
                    // Half-written text that is not UTF-8 yet: keep using
                    // the last version that loaded.
                    if let Some(index) = working {
                        self.entries.push(previous.swap_remove(index));
                    } else {
                        let unloaded = permission::Unloaded::unread(&folder.join(&file), &message);
                        self.entries.push(Entry {
                            file,
                            length,
                            text: String::new(),
                            declaration: Err(message),
                            broken: None,
                            unloaded: Some(unloaded),
                        });
                    }
                    continue;
                }
            };
            let known = previous.iter().position(|entry| {
                entry.file == file
                    && !entry.unknown()
                    && match &entry.broken {
                        Some(broken) => *broken == text,
                        None => entry.length == length && entry.text == text,
                    }
            });
            let entry = match known.filter(|_| !force) {
                Some(index) => previous.swap_remove(index),
                None => {
                    let declaration =
                        rot_behavior::inspect_editor_script(&format!("{FOLDER}/{file}"), &text);
                    match &declaration {
                        Err(error) if working.is_some() => messages.push(
                            named(Text::EditorScriptKeptPrevious.plain()).replace("{error}", error),
                        ),
                        Err(error) => messages.push(
                            named(Text::EditorScriptNotLoaded.plain()).replace("{error}", error),
                        ),
                        Ok(declaration) => {
                            messages.extend(declaration.warnings.iter().map(|warning| {
                                named(Text::EditorScriptShortcutIgnored.plain())
                                    .replace("{error}", warning)
                            }))
                        }
                    }
                    match (declaration, working) {
                        (Err(_), Some(index)) => {
                            let mut kept = previous.swap_remove(index);
                            kept.unloaded = Some(permission::Unloaded::read(&text));
                            kept.broken = Some(text);
                            kept
                        }
                        (declaration, _) => Entry {
                            unloaded: declaration
                                .is_err()
                                .then(|| permission::Unloaded::read(&text)),
                            file,
                            length,
                            text,
                            declaration,
                            broken: None,
                        },
                    }
                }
            };
            self.entries.push(entry);
        }
        self.shortcuts.stale = true;
        self.gizmos.refresh(&self.entries);
        messages
    }

    fn listed(&self) -> impl Iterator<Item = (&Entry, &EditorScriptDeclaration)> {
        self.entries
            .iter()
            .filter_map(|entry| Some((entry, entry.declaration.as_ref().ok()?)))
    }

    /// What Tools and the palette list: a panel script only with `menu = true`.
    fn tools(&self) -> impl Iterator<Item = (&Entry, &EditorScriptDeclaration)> {
        self.listed()
            .filter(|(_, declaration)| declaration.in_tools())
    }

    /// Menu labels. A command that asks for arguments ends in an ellipsis.
    fn names(&self) -> Vec<String> {
        self.tools()
            .map(|(_, declaration)| {
                if declaration.arguments.is_empty() {
                    declaration.name.clone()
                } else {
                    Text::EditorScriptAsks
                        .plain()
                        .replace("{name}", &declaration.name)
                }
            })
            .collect()
    }

    fn by_file(&self, file: &str) -> Option<(&Entry, &EditorScriptDeclaration)> {
        self.listed().find(|(entry, _)| entry.file == file)
    }

    /// The declared defaults with the values last entered this session.
    fn arguments(&self, file: &str, declaration: &EditorScriptDeclaration) -> Arguments {
        let remembered = self.remembered.get(file);
        declaration
            .arguments
            .iter()
            .map(|(name, default)| {
                let value = remembered
                    .and_then(|values| values.iter().find(|(field, _)| field == name))
                    .map(|(_, value)| value);
                let hint = declaration.argument_hints.get(name);
                let value = rot_behavior::fitted_property(value, default, hint)
                    .map_or_else(|| default.clone(), std::borrow::Cow::into_owned);
                (name.clone(), value)
            })
            .collect()
    }
}

impl ComponentWorkspace {
    /// Read the project's editor scripts, as the project opens.
    pub(super) fn load_editor_scripts(&mut self) {
        self.scan_editor_scripts(false);
    }

    /// Read `Editor/` again; `force` evaluates every file again.
    fn scan_editor_scripts(&mut self, force: bool) {
        let messages = self
            .editor_scripts
            .scan(project_directory(&self.path), force);
        self.editor_scripts.forget_missing_panels();
        for message in messages {
            self.console
                .push(Level::Warning, Text::EditorScriptSource.plain(), message);
        }
    }

    /// Tools → Reload Editor Scripts: evaluate every file again.
    pub(super) fn reload_editor_scripts(&mut self) {
        self.editor_scripts.shortcuts.forget_warnings();
        self.scan_editor_scripts(true);
        let count = self.editor_scripts.listed().count();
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
        let shortcuts = self.editor_scripts.tool_shortcuts();
        for (index, name) in names.iter().enumerate() {
            let shortcut = shortcuts.get(index).cloned().unwrap_or_default();
            if ui
                .add_enabled(enabled, egui::Button::new(name).shortcut_text(shortcut))
                .on_disabled_hover_text(
                    self.editor_script_block()
                        .unwrap_or(Text::EditorScriptUnavailable.plain()),
                )
                .clicked()
            {
                ui.close();
                self.choose_editor_script(index, ui.ctx());
            }
        }
    }

    /// Why scripts cannot run now, or None when they can.
    pub(super) fn editor_script_block(&self) -> Option<&'static str> {
        if self.runtime.in_play_mode() {
            Some(Text::EditorScriptStopPlay.plain())
        } else if !self.editor_scripts_runnable() {
            Some(Text::EditorScriptUnavailable.plain())
        } else {
            None
        }
    }

    /// The Tools menu or the palette chose the `index`th listed script: ask
    /// for its arguments, or run it.
    pub(super) fn choose_editor_script(&mut self, index: usize, ctx: &egui::Context) {
        let Some((entry, declaration)) = self.editor_scripts.tools().nth(index) else {
            return;
        };
        let file = entry.file.clone();
        let arguments = self.editor_scripts.arguments(&file, declaration);
        if arguments.is_empty() {
            self.queue_editor_script(file, arguments, EditorScriptContext::default(), ctx);
        } else {
            let title = declaration.name.clone();
            let hints = declaration.argument_hints.clone();
            self.editor_scripts.dialog = Some(dialog::Draft::new(file, title, arguments, hints));
            ctx.request_repaint();
        }
    }

    /// An Inspector button: run with the declared defaults and this object.
    pub(super) fn press_editor_script_button(
        &mut self,
        click: buttons::Click,
        ctx: &egui::Context,
    ) {
        let Some((_, declaration)) = self.editor_scripts.by_file(&click.file) else {
            return;
        };
        let arguments = declaration.arguments.clone();
        let context = EditorScriptContext {
            object: Some(click.object),
            button: Some(click.button),
        };
        self.queue_editor_script(click.file, arguments, context, ctx);
    }

    fn queue_editor_script(
        &mut self,
        file: String,
        arguments: Arguments,
        context: EditorScriptContext,
        ctx: &egui::Context,
    ) {
        self.editor_scripts.queued = Some(Run {
            file,
            arguments,
            context,
            panel: false,
            handle: None,
        });
        ctx.request_repaint();
    }

    /// The creator released handle `id` of `object`, drawn by `file`, at
    /// `value`: run its `gizmos.on_handle` at the start of the next frame.
    pub(in crate::scene_editor) fn queue_editor_handle(
        &mut self,
        file: String,
        object: String,
        id: String,
        value: rot_behavior::EditorHandleValue,
        ctx: &egui::Context,
    ) {
        self.editor_scripts.queued = Some(Run {
            file,
            arguments: Vec::new(),
            context: EditorScriptContext::default(),
            panel: false,
            handle: Some(HandleRun { object, id, value }),
        });
        ctx.request_repaint();
    }

    /// At the start of a frame, before anything is drawn, run the command
    /// the creator chose in the last one.
    pub(super) fn run_queued_editor_script(&mut self) {
        self.flush_drawing_messages();
        if let Some(run) = self.editor_scripts.queued.take() {
            self.run_editor_script(run);
        }
    }

    /// Run a script as one Undo step named after it.
    fn run_editor_script(&mut self, run: Run) {
        let Some((entry, declaration)) = self.editor_scripts.by_file(&run.file) else {
            return;
        };
        let (text, name) = (entry.text.clone(), declaration.name.clone());
        let broken = entry.broken.clone();
        // A value outside an argument's range or options does not run.
        let checked = declaration.check_arguments(&run.arguments);
        if !self.editor_scripts_runnable() {
            let reason = self
                .editor_script_block()
                .unwrap_or(Text::EditorScriptUnavailable.plain());
            self.console
                .push(Level::Warning, Text::EditorScriptSource.plain(), reason);
            if run.panel {
                self.editor_scripts.panel.failed(&run.file, reason.into());
            }
            return;
        }
        // Run exactly the text whose declaration was shown. While the file
        // on disk does not load, that is the last version that did.
        let disk = read_script(project_directory(&self.path), &run.file);
        if disk.as_deref() != Some(text.as_str()) && (broken.is_none() || disk != broken) {
            let message = Text::EditorScriptChanged.plain().replace("{name}", &name);
            if run.panel {
                self.editor_scripts.panel.failed(&run.file, message.clone());
            }
            self.load_editor_scripts();
            self.console
                .push(Level::Warning, Text::EditorScriptSource.plain(), message);
            return;
        }
        let mut ran = self.execute_editor_script(&run, &text, checked, None);
        // Files take their names only when the script has finished, and
        // before its scene steps are joined: a file that cannot be written
        // fails the run, and a run that fails after this puts them back.
        let result = ran.result.and_then(|()| ran.files.commit());
        let outcome = self.finish_editor_script(ran.start, &name, ran.selection, result);
        self.finish_editor_script_files(&name, &mut ran.files, outcome.is_none());
        if run.panel {
            match outcome {
                None => self.editor_scripts.panel.succeeded(&run.file, ran.report),
                Some(message) => self.editor_scripts.panel.failed(&run.file, message),
            }
        }
    }

    /// Run a script's Lua, whether a person chose it in a window or named it
    /// on a command line. The caller ends the run with
    /// `finish_editor_script` or `roll_back_editor_script`.
    fn execute_editor_script(
        &mut self,
        run: &Run,
        text: &str,
        checked: Result<(), String>,
        headless: Option<headless::Headless>,
    ) -> Ran {
        self.error = None;
        let (start, _) = self.session.history_position();
        // Redo waits aside while the run commits, so the run can still be
        // joined into one step, and comes back if the run is undone.
        self.session.hold_redo();
        let selection = (self.selection.clone(), self.selection_anchor.clone());
        let chunk = format!("{FOLDER}/{}", run.file);
        // The object as the handle's pass saw it, read again now.
        let handle_object = run.handle.as_ref().map(|handle| {
            self.gizmo_object(&run.file, &handle.object).ok_or_else(|| {
                Text::EditorScriptNoObject
                    .plain()
                    .replace("{id}", &handle.object)
            })
        });
        let mut host = Host {
            editor: self,
            report: Vec::new(),
            files: files::RunFiles::default(),
            prefabs: Vec::new(),
            prefab_files: Vec::new(),
            headless,
        };
        let result = match (run.panel, &run.context.button) {
            _ if checked.is_err() => checked,
            _ if run.handle.is_some() => match (&run.handle, handle_object) {
                (Some(handle), Some(Ok(object))) => rot_behavior::run_editor_handle(
                    &chunk,
                    text,
                    &object,
                    &handle.id,
                    &handle.value,
                    &mut host,
                ),
                (_, Some(Err(error))) => Err(error),
                _ => unreachable!("a handle run has a handle"),
            },
            (true, Some(button)) => rot_behavior::run_editor_panel_script(
                &chunk,
                text,
                &run.arguments,
                button,
                &mut host,
            ),
            _ => rot_behavior::run_editor_script(
                &chunk,
                text,
                &run.arguments,
                &run.context,
                &mut host,
            ),
        };
        Ran {
            start,
            selection,
            result,
            report: host.report,
            files: host.files,
            prefabs: host.prefab_files,
            log: host.headless.map(|run| run.log).unwrap_or_default(),
        }
    }

    /// Join what a run committed into one Undo step. A run whose steps cannot
    /// be joined (one edited a file) is undone like a failed run. A failure
    /// returns the message it put in the Console. Ends the session's Redo
    /// hold: a joined step drops the held Redo, as any new edit does, and a
    /// run that changed nothing or was undone gets it back.
    fn finish_editor_script(
        &mut self,
        start: usize,
        name: &str,
        selection: (HashSet<String>, Option<String>),
        result: Result<(), String>,
    ) -> Option<String> {
        let error = match result {
            Err(error) => error,
            // Nothing was committed: nothing to join.
            Ok(()) if self.session.history_position().0 <= start => {
                self.session.release_redo();
                return None;
            }
            Ok(()) => {
                if self
                    .session
                    .squash_history_since(start, name, HistoryOrigin::Script)
                {
                    self.session.release_redo();
                    return None;
                }
                Text::EditorScriptNotOneStep.plain().to_owned()
            }
        };
        // A step that could not be undone leaves the run's changes applied:
        // say so rather than that nothing changed.
        let message = match self.roll_back_editor_script(start, selection) {
            None => Text::EditorScriptFailed.plain().to_owned(),
            Some(undo) => Text::EditorScriptNotUndone.plain().replace("{undo}", &undo),
        }
        .replace("{name}", name)
        .replace("{error}", &error);
        self.console.push(
            Level::Error,
            Text::EditorScriptSource.plain(),
            message.clone(),
        );
        Some(message)
    }

    /// Say which files a successful run wrote, or put back the files of a
    /// run that failed and say which could not be put back.
    fn finish_editor_script_files(
        &mut self,
        name: &str,
        files: &mut files::RunFiles,
        succeeded: bool,
    ) {
        if succeeded {
            let changes = files.changes();
            let lists = [
                (Text::ScriptFileWrote, files.written()),
                (Text::ScriptFileCreated, as_str(&changes.created)),
                (Text::ScriptFileCopied, as_str(&changes.copied)),
                (Text::ScriptFileMoved, as_str(&changes.moved)),
                (Text::ScriptFileDeleted, as_str(&changes.deleted)),
            ];
            for (text, list) in lists {
                if !list.is_empty() {
                    let line = text
                        .plain()
                        .replace("{name}", name)
                        .replace("{files}", &files::file_list(&list));
                    self.console
                        .push(Level::Info, Text::EditorScriptSource.plain(), line);
                }
            }
            return;
        }
        let left = files.roll_back();
        if !left.is_empty() {
            self.console.push(
                Level::Error,
                Text::EditorScriptSource.plain(),
                files::left_message(&left),
            );
        }
    }

    /// Undo what a failed run committed, forget those steps, bring back the
    /// Redo held before the run, and restore the selection, then refresh as
    /// the Undo command does. If a step could not be undone, the run's
    /// remaining steps stay applied and the held Redo no longer fits them, so
    /// it is dropped. Returns why a step could not be undone, if one could not.
    fn roll_back_editor_script(
        &mut self,
        start: usize,
        (selection, anchor): (HashSet<String>, Option<String>),
    ) -> Option<String> {
        let mut undone = 0;
        let mut failure = None;
        while self.session.history_position().0 > start {
            match self.history_step(self.session.revision(), true) {
                Ok(_) => undone += 1,
                Err(error) => {
                    failure = Some(match error {
                        HistoryStepError::PlayActive => {
                            Text::EditorScriptStopPlay.plain().to_owned()
                        }
                        HistoryStepError::Scene(error) => error.to_string(),
                    });
                    break;
                }
            }
        }
        self.session.discard_redo(undone);
        self.session.release_redo();
        self.current_folder = None;
        self.asset_browser.selected = None;
        self.selection = selection;
        self.selection_anchor = anchor;
        self.refresh();
        failure
    }
}

fn as_str(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

/// A script file's text as the scan would read it, or None.
fn read_script(project: &Path, file: &str) -> Option<String> {
    let path = project.join(FOLDER).join(file);
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// What a running script reaches: the selection and the allowed operations.
struct Host<'a> {
    editor: &'a mut ComponentWorkspace,
    /// A panel run's report, kept only if the run succeeds.
    report: Vec<rot_behavior::EditorScriptReportLine>,
    /// What the run wrote and read under Assets.
    files: files::RunFiles,
    /// Prefab assets this run saved: applying to them needs no overwrite.
    prefabs: Vec<String>,
    /// The prefab files this run saved or applied to.
    prefab_files: Vec<String>,
    /// Set when `--run` started the script, with no window.
    headless: Option<headless::Headless>,
}

impl Host<'_> {
    /// Remember the file of a prefab this run changed.
    #[cfg(any(unix, windows))]
    fn note_prefab(&mut self, asset: &str) {
        let source = match self.editor.prefab_files.get(asset) {
            Some(file) => file.source.clone(),
            None => asset.to_owned(),
        };
        if !self.prefab_files.contains(&source) {
            self.prefab_files.push(source);
        }
    }

    /// Refuse to move or delete a file whose asset the open scene uses
    /// while it has unsaved changes. On Linux and Windows a move is also
    /// refused when a saved project file names the file by its path, as
    /// the Assets pane's Move does.
    fn check_unsaved_use(&self, path: &str, to: Option<&str>) -> Result<(), String> {
        let source = format!("Assets/{path}");
        let Some(store) = self.editor.assets.as_ref() else {
            return Ok(());
        };
        if self.editor.any_unsaved_scene() {
            let ids: Vec<&str> = store
                .infos()
                .filter(|info| info.source == source)
                .map(|info| info.id.as_str())
                .chain(
                    store
                        .models()
                        .filter(|model| model.source == source)
                        .map(|model| model.id.as_str()),
                )
                .collect();
            let used = |scene: &rot_scene::component_scene::ComponentScene| {
                let scene = serde_json::to_string(scene).unwrap_or_default();
                ids.iter()
                    .any(|id| scene.contains(&serde_json::to_string(id).unwrap_or_default()))
            };
            let active = self.editor.session.is_dirty() && used(self.editor.session.scene());
            if active
                || self
                    .editor
                    .other_unsaved_scenes()
                    .iter()
                    .any(|(_, scene)| used(scene))
            {
                return Err(Text::ScriptFileUnsavedUse
                    .plain()
                    .replace("{path}", &files::shown(path)));
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        if let Some(to) = to {
            let root = store.root().to_path_buf();
            let project = crate::scene_editor::project_startup::ProjectDirectory::capture(&root)?;
            super::project_uses_scan::check_move_except(
                &project,
                store,
                &source,
                &format!("Assets/{to}"),
                &|| false,
                &|file| file.starts_with("Editor/"),
            )?;
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = to;
        Ok(())
    }

    /// `scene_prefab` from a script saves a new prefab or applies an
    /// override to one, under the rules for files: the source path is
    /// checked as `editor.write_asset` checks one, missing folders are made
    /// (and removed if the run fails), each counts as a written file, and
    /// applying to a prefab the run did not save needs `overwrite = true`.
    /// The prefab file itself is part of the run's Undo step. Returns the
    /// prefab an apply changes.
    fn check_prefab_call(
        &mut self,
        map: &mut serde_json::Map<String, Value>,
    ) -> Result<Option<String>, String> {
        let overwrite = match map.remove("overwrite") {
            None => false,
            Some(Value::Bool(overwrite)) => overwrite,
            Some(_) => return Err(Text::ScriptPrefabOverwriteValue.plain().into()),
        };
        let project = project_directory(&self.editor.path).to_path_buf();
        match map.get("action").and_then(Value::as_str) {
            Some("save") => {
                if let Some(source) = map.get("source") {
                    let source = source.as_str().unwrap_or_default();
                    self.files.prefab_folder(&project, source)?;
                }
                self.files.count_write().map(|()| None)
            }
            Some("apply") => {
                let object = map.get("object_id").and_then(Value::as_str);
                let asset = self
                    .editor
                    .session
                    .scene()
                    .prefabs
                    .values()
                    .find(|link| {
                        link.parts
                            .values()
                            .any(|part| Some(part.object.as_str()) == object)
                    })
                    .map(|link| link.asset.clone());
                if let Some(asset) = &asset {
                    if !overwrite && !self.prefabs.contains(asset) {
                        let source = self
                            .editor
                            .prefab_files
                            .get(asset)
                            .map_or(asset.as_str(), |file| file.source.as_str());
                        return Err(Text::ScriptPrefabOverwrite
                            .plain()
                            .replace("{source}", source));
                    }
                }
                self.files.count_write().map(|()| asset)
            }
            _ => Err(Text::ScriptPrefabAction.plain().into()),
        }
    }
}

impl rot_behavior::EditorScriptHost for Host<'_> {
    fn selection(&mut self) -> Result<Vec<String>, String> {
        if self.headless.as_ref().is_some_and(|run| !run.selected) {
            return Err(Text::EditorScriptNoSelection.plain().into());
        }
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
        Ok(ids)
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
        if let Some(run) = &mut self.headless {
            run.selected = true;
        }
        Ok(())
    }

    fn call(&mut self, operation: &str, mut args: Value) -> Result<Value, String> {
        if !rot_behavior::EDITOR_SCRIPT_OPERATIONS.contains(&operation) {
            return Err(Text::EditorScriptRefused.plain().into());
        }
        if let Some(run) = &self.headless {
            run.check(operation)?;
        }
        let inspect = matches!(
            operation,
            "scene_inspect" | "scene_components_inspect" | "asset_inspect"
        );
        let map = args
            .as_object_mut()
            .ok_or(Text::EditorScriptRefused.plain())?;
        #[cfg_attr(not(any(unix, windows)), allow(unused_variables))]
        let applied = match operation {
            "scene_prefab" => self.check_prefab_call(map)?,
            _ => None,
        };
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
            if operation == "scene_prefab" && args["action"] == "save" {
                if let Some(asset) = result["asset_id"].as_str() {
                    self.prefabs.push(asset.to_owned());
                    self.note_prefab(asset);
                }
            }
            if let Some(asset) = &applied {
                self.note_prefab(asset);
            }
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
        if let Some(run) = &mut self.headless {
            run.log.push(line);
            return;
        }
        self.editor
            .console
            .push(Level::Info, Text::EditorScriptSource.plain(), line);
    }

    fn report(&mut self, line: rot_behavior::EditorScriptReportLine) {
        self.report.push(line);
    }

    fn write_asset(&mut self, path: &str, text: &[u8], overwrite: bool) -> Result<(), String> {
        let project = project_directory(&self.editor.path).to_path_buf();
        self.files.write(&project, path, text, overwrite)
    }

    fn read_asset(&mut self, path: &str) -> Result<String, String> {
        let project = project_directory(&self.editor.path).to_path_buf();
        self.files.read(&project, path)
    }

    fn copy_asset(&mut self, from: &str, to: &str) -> Result<(), String> {
        let project = project_directory(&self.editor.path).to_path_buf();
        let store = self.editor.assets.as_ref();
        let taken = |id: &str| {
            store.is_some_and(|store| store.asset_info(id).is_some() || store.model(id).is_some())
        };
        self.files.copy(&project, from, to, &taken)
    }

    fn move_asset(&mut self, from: &str, to: &str) -> Result<(), String> {
        // The paths first: a refused path never reaches the project scan.
        // A later refusal fails the run, which drops the staged move.
        let project = project_directory(&self.editor.path).to_path_buf();
        self.files.move_file(&project, from, to)?;
        self.check_unsaved_use(from, Some(to))
    }

    fn delete_asset(&mut self, path: &str) -> Result<(), String> {
        let project = project_directory(&self.editor.path).to_path_buf();
        self.files.delete(&project, path)?;
        self.check_unsaved_use(path, None)
    }

    fn create_material(&mut self, path: &str) -> Result<(), String> {
        let project = project_directory(&self.editor.path).to_path_buf();
        self.files.create_material(&project, path)
    }
}

#[cfg(test)]
#[path = "editor_script_asset_files_tests.rs"]
mod asset_file_tests;
#[cfg(test)]
#[path = "editor_script_prefab_tests.rs"]
mod prefab_tests;
#[cfg(test)]
#[path = "editor_scripts_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "editor_script_write_tests.rs"]
mod write_tests;
