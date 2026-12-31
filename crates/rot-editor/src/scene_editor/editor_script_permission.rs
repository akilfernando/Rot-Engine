//! Asks once per project folder whether its import and build scripts may
//! run (`import` and `build` in `Editor/*.lua`). The answer is a person's:
//! it lives in the editor's preferences (`workspace/project_scripts.rs`),
//! is never read from the project, and no AI operation reaches it. Nothing
//! waits for it: until there is one, those functions do not run.
//! See `docs/decisions/2026-12-31-import-and-build-scripts.md`.
use super::super::version_control_pane::{ask_with_tips, names, Answer};
use super::{ComponentWorkspace, EditorScripts, Entry, FOLDER};
use crate::console::Level;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_behavior::EditorScriptHooks;
use std::io::Read;
use std::path::Path;

/// The open question.
pub(super) struct Question {
    /// Frames until the first button keeps the focus it was given. The
    /// question must first be the top modal layer.
    focus: u8,
    #[cfg(test)]
    pub(super) drawn: Vec<(String, egui::Id)>,
}

impl Question {
    fn new() -> Self {
        Self {
            focus: 2,
            #[cfg(test)]
            drawn: Vec::new(),
        }
    }

    fn show(
        &mut self,
        ctx: &egui::Context,
        id: &str,
        labels: [Text; 3],
        files: &[String],
        note: Option<Text>,
    ) -> Option<Answer> {
        let tips = labels.map(|label| match label {
            Text::ComponentCancel => Some(Text::BuildCancelShortcut),
            Text::NotNow => Some(Text::ProjectScriptsNotNowHint),
            Text::ProjectScriptsAllow => Some(Text::ProjectScriptsAllowHint),
            _ => None,
        });
        let shown = ask_with_tips(ctx, id, labels, tips, self.focus > 0, |ui| {
            ui_kit::dialog_heading(ui, Text::ProjectScriptsTitle.plain());
            ui.label(Text::ProjectScriptsBody.plain());
            names(ui, "project_scripts_files", files);
            ui.label(Text::ProjectScriptsEffect.plain());
            if let Some(note) = note {
                ui.label(note.plain());
            }
            ui.weak(Text::ProjectScriptsLasts.plain());
        });
        self.focus = self.focus.saturating_sub(1);
        #[cfg(test)]
        {
            self.drawn = shown.drawn;
        }
        shown.answer
    }
}

/// A project's `Editor/` files that run by themselves, each with its text,
/// in name order, as they are on disk now.
#[cfg(any(target_os = "linux", windows))]
#[derive(Default)]
pub(in crate::scene_editor) struct ProjectScripts {
    pub(in crate::scene_editor) import: Vec<(String, String)>,
    pub(in crate::scene_editor) build: Vec<(String, String)>,
    /// Files the system refused to read. Allowed scripts include them: they
    /// keep new files out with that error. Nothing is asked about them.
    pub(in crate::scene_editor) unknown: Vec<(String, String)>,
    /// Why files were left out unread, which may hold such functions too.
    pub(in crate::scene_editor) unread: Vec<String>,
}

#[cfg(any(target_os = "linux", windows))]
impl ProjectScripts {
    /// A file that does not load but assigns `build` or `import` counts:
    /// running it gives its error, where leaving it out would pass for a
    /// check that found nothing.
    pub(in crate::scene_editor) fn read(project: &Path) -> Self {
        let mut scripts = EditorScripts::default();
        let messages = scripts.scan(project, false);
        let mut found = Self::default();
        for entry in &scripts.entries {
            let file = |source: &str| (entry.file.clone(), source.to_owned());
            found.unknown.extend(entry.unknown_source().map(file));
            found
                .import
                .extend(entry.source(|hooks| hooks.import).map(file));
            found.build.extend(
                entry
                    .source(|hooks| hooks.before_build || hooks.after_build)
                    .map(file),
            );
        }
        // A file that was read has its text; what is wrong with it is not
        // this project's build's concern.
        found.unread = messages
            .into_iter()
            .filter(|message| {
                !scripts.entries.iter().any(|entry| {
                    let read = !entry.text.is_empty() || (entry.length == 0 && !entry.unknown());
                    read && message.contains(&format!("{FOLDER}/{}", entry.file))
                })
            })
            .collect();
        found
    }

    /// The files' names, each once.
    pub(in crate::scene_editor) fn files(&self) -> Vec<String> {
        let files: std::collections::BTreeSet<_> = self
            .import
            .iter()
            .chain(&self.build)
            .map(|(file, _)| format!("{FOLDER}/{file}"))
            .collect();
        files.into_iter().collect()
    }
}

/// The import and build functions a file that did not load seems to have,
/// found in its text. They count: without them its files would be imported,
/// or its build made, as if the project had no such rule.
pub(super) struct Unloaded {
    hooks: EditorScriptHooks,
    /// What to run for them, which gives the file's error.
    source: String,
    /// The system refused to read the file, so nobody knows what it has.
    unknown: bool,
}

impl Unloaded {
    /// Most of a file that is looked through when it is too large to load.
    const MOST: u64 = 1024 * 1024;

    pub(super) fn read(text: &str) -> Self {
        let build = assigns("build", text);
        Self {
            hooks: EditorScriptHooks {
                import: assigns("import", text),
                before_build: build,
                after_build: build,
            },
            source: text.to_owned(),
            unknown: false,
        }
    }

    /// A file whose text cannot be used: running it only gives `message`.
    pub(super) fn unread(path: &Path, message: &str) -> Self {
        let mut bytes = Vec::new();
        // What was read before an error is still looked through.
        let read = std::fs::File::open(path)
            .and_then(|file| file.take(Self::MOST).read_to_end(&mut bytes));
        Self {
            unknown: read.is_err(),
            source: format!("error({message:?}, 0)"),
            ..Self::read(&String::from_utf8_lossy(&bytes))
        }
    }
}

/// Whether the text gives a table the field `name`: `name =`, `M.name =`,
/// `["name"] =` or `function M.name(`. For a file Lua cannot read, so it
/// goes by the text around the name.
fn assigns(name: &str, text: &str) -> bool {
    let in_word = |c: char| c.is_alphanumeric() || c == '_';
    text.match_indices(name).any(|(at, _)| {
        let (mut before, mut after) = (&text[..at], &text[at + name.len()..]);
        if before.ends_with(in_word) || after.starts_with(in_word) {
            return false;
        }
        let quoted = ['"', '\''].into_iter().find_map(|quote| {
            let before = before.strip_suffix(quote)?.trim_end().strip_suffix('[')?;
            let after = after.strip_prefix(quote)?.trim_start().strip_prefix(']')?;
            Some((before, after))
        });
        let field = quoted.is_some() || before.trim_end().ends_with(['.', ':']);
        (before, after) = quoted.unwrap_or((before, after));
        let after = after.trim_start();
        if after.starts_with('=') && !after.starts_with("==") {
            let word = before.trim_end().rsplit(|c| !in_word(c)).next();
            return field || !matches!(word, Some("local" | "for"));
        }
        // `function M.name(`: the word before the table's name.
        let owner = before.trim_end_matches(|c| in_word(c) || matches!(c, '.' | ':'));
        field && after.starts_with('(') && owner.trim_end().ends_with("function")
    })
}

impl Entry {
    /// The text to run for the functions `wanted` picks, if it has them.
    fn source(&self, wanted: impl Fn(&EditorScriptHooks) -> bool) -> Option<&str> {
        match (&self.declaration, &self.unloaded) {
            (Ok(declaration), _) if wanted(&declaration.hooks) => Some(&self.text),
            (_, Some(unloaded)) if wanted(&unloaded.hooks) => Some(&unloaded.source),
            _ => None,
        }
    }

    /// What to run for a file the system refused to read.
    fn unknown_source(&self) -> Option<&str> {
        let unloaded = self.unloaded.as_ref()?;
        unloaded.unknown.then_some(&unloaded.source)
    }

    pub(super) fn unknown(&self) -> bool {
        self.unknown_source().is_some()
    }
}

impl EditorScripts {
    /// Each file with import or build functions, and which ones it has.
    pub(super) fn project_scripts(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| entry.source(|hooks| hooks.any()).is_some())
            .map(|entry| {
                let has = |wanted: fn(&EditorScriptHooks) -> bool| entry.source(wanted).is_some();
                let when: Vec<_> = [
                    (has(|hooks| hooks.import), Text::ProjectScriptsImport),
                    (has(|hooks| hooks.before_build), Text::ProjectScriptsBefore),
                    (has(|hooks| hooks.after_build), Text::ProjectScriptsAfter),
                ]
                .into_iter()
                .filter_map(|(declared, text)| declared.then_some(text.plain()))
                .collect();
                format!("{FOLDER}/{}: {}", entry.file, when.join(", "))
            })
            .collect()
    }

    /// The files in `Editor/` with an `import` function, and what to run.
    fn import_scripts(&self) -> Vec<(&str, &str)> {
        self.entries
            .iter()
            .filter_map(|entry| Some((entry.file.as_str(), entry.source(|hooks| hooks.import)?)))
            .collect()
    }

    fn has_project_scripts(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.source(|hooks| hooks.any()).is_some())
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
        if self.project_scripts_answer() != Some(true) {
            return Vec::new();
        }
        let entries = self.editor_scripts.entries.iter();
        entries
            .filter_map(|entry| {
                let source = entry.source(|hooks| hooks.import);
                Some((entry.file.as_str(), source.or(entry.unknown_source())?))
            })
            .collect()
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
        if self.editor_scripts.answer_away {
            return;
        }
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
        self.editor_scripts.question = Some(Question::new());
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
        match question.show(ctx, "project_scripts_question", labels, &files, None) {
            None => self.editor_scripts.question = Some(question),
            Some(answer) => self.answer_project_scripts(answer == Answer::Primary),
        }
    }

    /// The Build dialog's question, drawn in its place: a build was asked
    /// for whose scripts nobody has allowed. Allow and Not Now build; Cancel
    /// goes back to the dialog.
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn show_build_scripts_question(&mut self, ctx: &egui::Context) {
        let answer = self.project_scripts_answer();
        self.build.allow_scripts(answer == Some(true));
        let Some(asked) = self.build.scripts_question() else {
            self.editor_scripts.build_question = None;
            return;
        };
        // Allow covers imports too, so the question names every such file.
        let mut files = self.editor_scripts.project_scripts();
        for file in asked.iter().map(|file| format!("{FOLDER}/{file}")) {
            if !files.iter().any(|named| named.starts_with(&file)) {
                files.push(file);
            }
        }
        let question = self
            .editor_scripts
            .build_question
            .get_or_insert_with(Question::new);
        let labels = [
            Text::ComponentCancel,
            Text::NotNow,
            Text::ProjectScriptsAllow,
        ];
        let answered = question.show(
            ctx,
            "build_scripts_question",
            labels,
            &files,
            Some(Text::BuildScriptsNotNow),
        );
        let Some(chosen) = answered else {
            return;
        };
        self.editor_scripts.build_question = None;
        let build = match chosen {
            Answer::Close => None,
            Answer::Second => Some(false),
            Answer::Primary => Some(true),
        };
        if let Some(allowed) = build {
            if answer != Some(allowed) {
                self.answer_project_scripts(allowed);
            }
        }
        self.build.answer_scripts_question(build);
        ctx.request_repaint();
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
