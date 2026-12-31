//! Asks once per project folder whether its import and build scripts may
//! run (`import` and `build` in `Editor/*.lua`). The answer is a person's:
//! it lives in the editor's preferences (`workspace/project_scripts.rs`),
//! is never read from the project, and no AI operation reaches it. Nothing
//! waits for it: until there is one, those functions do not run.
//! See `docs/decisions/2026-12-31-import-and-build-scripts.md`.
use super::super::version_control_pane::{ask, names, Answer};
use super::{ComponentWorkspace, EditorScripts, FOLDER};
use crate::console::Level;
use crate::{strings::Text, ui_kit};
use eframe::egui;

/// The open question.
pub(super) struct Question {
    /// Frames until the first button keeps the focus it was given. The
    /// question must first be the top modal layer.
    focus: u8,
    #[cfg(test)]
    pub(super) drawn: Vec<(String, egui::Id)>,
}

impl EditorScripts {
    /// Each file with import or build functions, and which ones it has.
    pub(super) fn project_scripts(&self) -> Vec<String> {
        self.listed()
            .filter(|(_, declaration)| declaration.hooks.any())
            .map(|(entry, declaration)| {
                let hooks = declaration.hooks;
                let when: Vec<_> = [
                    (hooks.import, Text::ProjectScriptsImport),
                    (hooks.before_build, Text::ProjectScriptsBefore),
                    (hooks.after_build, Text::ProjectScriptsAfter),
                ]
                .into_iter()
                .filter_map(|(declared, text)| declared.then_some(text.plain()))
                .collect();
                format!("{FOLDER}/{}: {}", entry.file, when.join(", "))
            })
            .collect()
    }

    /// The files in `Editor/` with an `import` function, and their text.
    fn import_scripts(&self) -> Vec<(&str, &str)> {
        self.listed()
            .filter(|(_, declaration)| declaration.hooks.import)
            .map(|(entry, _)| (entry.file.as_str(), entry.text.as_str()))
            .collect()
    }

    fn has_project_scripts(&self) -> bool {
        self.listed()
            .any(|(_, declaration)| declaration.hooks.any())
    }
}

impl ComponentWorkspace {
    /// The person's answer for the open project; None before there is one.
    pub(in crate::scene_editor) fn project_scripts_answer(&self) -> Option<bool> {
        let project = self.startup_project.as_ref().ok()?;
        self.workspace.project_scripts(project.root())
    }

    /// The import scripts that may run: none before the person allows them.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn allowed_import_scripts(&self) -> Vec<(&str, &str)> {
        let scripts = self.editor_scripts.import_scripts();
        if scripts.is_empty() || self.project_scripts_answer() != Some(true) {
            return Vec::new();
        }
        scripts
    }

    /// Whether the project has import scripts, allowed or not.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn has_import_scripts(&self) -> bool {
        !self.editor_scripts.import_scripts().is_empty()
    }

    /// Give the asset worker the scripts and the answer as they are now,
    /// show what the scripts printed, and say once when new files were
    /// imported while the project's import scripts were off.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn update_import_scripts(&mut self) {
        let Some(mut worker) = self.asset_watcher.take() else {
            return;
        };
        let scripts = self.allowed_import_scripts();
        let off = scripts.is_empty() && self.has_import_scripts();
        worker.set_import_scripts(&scripts);
        let source = Text::EditorScriptSource.plain();
        for line in worker.take_import_log() {
            self.console.push(Level::Info, source, line);
        }
        let count = worker.imported_without_scripts();
        if off && !worker.import_scripts_off_told && count > worker.imported_before_scripts {
            worker.import_scripts_off_told = true;
            self.console
                .push(Level::Info, source, Text::ImportScriptsOff.plain());
        }
        if !off {
            worker.imported_before_scripts = count;
        }
        self.asset_watcher = Some(worker);
    }

    pub(in crate::scene_editor) fn project_scripts_question_open(&self) -> bool {
        self.editor_scripts.question.is_some()
    }

    /// At each frame's start: ask when a project has such scripts and no
    /// answer, once nothing else is being asked, edited or played.
    pub(in crate::scene_editor) fn ask_about_project_scripts(&mut self, ctx: &egui::Context) {
        let needed = self.editor_scripts.has_project_scripts()
            && self.startup_project.is_ok()
            && self.project_scripts_answer().is_none();
        if !needed {
            self.editor_scripts.question = None;
            return;
        }
        let choosing_style = self.workspace.first_launch && self.workspace.prefs.style.is_none();
        if self.project_scripts_question_open()
            || choosing_style
            || self.runtime.in_play_mode()
            || self.authored_edit_pending()
            || self.project_switch.is_some()
            || ctx.memory(|memory| memory.top_modal_layer()).is_some()
        {
            return;
        }
        self.editor_scripts.question = Some(Question {
            focus: 2,
            #[cfg(test)]
            drawn: Vec::new(),
        });
    }

    pub(in crate::scene_editor) fn show_project_scripts_question(&mut self, ctx: &egui::Context) {
        let Some(mut question) = self.editor_scripts.question.take() else {
            return;
        };
        let files = self.editor_scripts.project_scripts();
        let labels = [
            Text::NotNow,
            Text::ProjectScriptsAllow,
            Text::ProjectScriptsAllow,
        ];
        let shown = ask(
            ctx,
            "project_scripts_question",
            labels,
            question.focus > 0,
            |ui| {
                ui_kit::dialog_heading(ui, Text::ProjectScriptsTitle.plain());
                ui.label(Text::ProjectScriptsBody.plain());
                names(ui, "project_scripts_files", &files);
                ui.label(Text::ProjectScriptsEffect.plain());
                ui.weak(Text::ProjectScriptsLasts.plain());
            },
        );
        question.focus = question.focus.saturating_sub(1);
        #[cfg(test)]
        {
            question.drawn = shown.drawn;
        }
        match shown.answer {
            None => self.editor_scripts.question = Some(question),
            Some(answer) => self.answer_project_scripts(answer == Answer::Primary),
        }
    }

    /// The person answered. One that cannot be saved holds for this session.
    fn answer_project_scripts(&mut self, allowed: bool) {
        let Ok(project) = &self.startup_project else {
            return;
        };
        let kept = self
            .workspace
            .answer_project_scripts(project.root(), allowed);
        let source = Text::EditorScriptSource.plain();
        if !allowed {
            self.console
                .push(Level::Info, source, Text::ProjectScriptsOff.plain());
        }
        if let Err(error) = kept {
            let message = Text::ProjectScriptsNotKept
                .plain()
                .replace("{error}", &error);
            self.console.push(Level::Warning, source, message);
        }
    }
}

#[cfg(test)]
#[path = "editor_script_permission_tests.rs"]
mod tests;
