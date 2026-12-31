//! `rot-editor --run`: one editor script on one saved scene, with no window.
//! The scene, the assets, the operations, the limits and the one-step result
//! are the ones Tools uses; what differs is the end. Without `--save` the run
//! is described and taken back. With it, files under Assets take their names
//! and the scene goes through the editor's guarded save, or neither does.
//!
//! Only a person's command line reaches this (`cli_run.rs`). Opening,
//! building, importing and testing a project never do, and no AI app can.
use super::super::super::project_startup::ProjectDirectory;
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

const EXIT_FAILED: u8 = 1;
const EXIT_ARGUMENTS: u8 = 2;
const EXIT_PROJECT: u8 = 3;
const EXIT_SAVE: u8 = 4;
const EXIT_INTERRUPTED: u8 = 130;

/// What a command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScriptRequest {
    pub(crate) project: PathBuf,
    pub(crate) script: String,
    pub(crate) scene: Option<String>,
    pub(crate) arguments: Vec<(String, String)>,
    pub(crate) save: bool,
}

/// Objects by id, before and after the run.
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct SceneChanges {
    pub(crate) added: usize,
    pub(crate) removed: usize,
    pub(crate) changed: usize,
}

/// Files under Assets, as `Assets/...` paths.
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(crate) struct FileChanges {
    pub(crate) written: Vec<String>,
    pub(crate) created: Vec<String>,
    pub(crate) copied: Vec<String>,
    pub(crate) moved: Vec<String>,
    pub(crate) deleted: Vec<String>,
    pub(crate) prefabs: Vec<String>,
}

impl FileChanges {
    /// Each kind of change with its verb, for the text report.
    pub(crate) fn lists(&self) -> [(&'static str, &[String]); 6] {
        [
            ("Wrote", &self.written),
            ("Created", &self.created),
            ("Prefab", &self.prefabs),
            ("Copied", &self.copied),
            ("Moved", &self.moved),
            ("Deleted", &self.deleted),
        ]
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lists().iter().all(|(_, list)| list.is_empty())
    }
}

#[derive(Debug)]
pub(crate) struct ScriptReport {
    /// The script's name in Tools.
    pub(crate) name: String,
    pub(crate) script: String,
    pub(crate) scene: String,
    pub(crate) saved: bool,
    pub(crate) scene_changed: bool,
    pub(crate) objects: SceneChanges,
    pub(crate) files: FileChanges,
}

#[derive(Debug)]
pub(crate) struct ScriptError {
    pub(crate) code: &'static str,
    pub(crate) exit: u8,
    pub(crate) message: String,
}

fn failed(code: &'static str, exit: u8, message: impl Into<String>) -> ScriptError {
    ScriptError {
        code,
        exit,
        message: message.into(),
    }
}

fn arguments(message: impl Into<String>) -> ScriptError {
    failed("invalid_arguments", EXIT_ARGUMENTS, message)
}

fn unreadable(message: impl Into<String>) -> ScriptError {
    failed("project_unavailable", EXIT_PROJECT, message)
}

fn interrupted() -> ScriptError {
    failed(
        "cancelled",
        EXIT_INTERRUPTED,
        Text::EditorScriptInterrupted.plain(),
    )
}

/// What a run with no window has besides the editor.
pub(super) struct Headless {
    cancel: Arc<AtomicBool>,
    /// The script chose objects itself, so `editor.selection` has an answer.
    pub(super) selected: bool,
    /// Another editor has the project open and nothing will be kept: prefab
    /// files, which appear while a script runs, must not reach that editor.
    keep_out: bool,
    pub(super) log: Vec<String>,
}

impl Headless {
    pub(super) fn check(&self, operation: &str) -> Result<(), String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(Text::EditorScriptInterrupted.plain().into());
        }
        if self.keep_out && operation == "scene_prefab" {
            return Err(Text::EditorScriptPrefabOpen.plain().into());
        }
        Ok(())
    }
}

/// An editor that has `root` open, from the records editors keep while AI
/// apps may find them. One that keeps no record is not seen here; the save
/// itself still refuses a scene that changed on disk.
fn open_elsewhere(root: &Path, records: &Path) -> Option<u32> {
    rot_support::discovery::list(records)
        .into_iter()
        .find(|running| {
            running
                .project
                .as_ref()
                .and_then(|project| project.canonicalize().ok())
                .is_some_and(|project| project == root)
        })
        .map(|running| running.pid)
}

/// The project's script files by name. Nothing in them is read.
fn script_files(project: &Path) -> Vec<String> {
    let mut files: Vec<String> = std::fs::read_dir(project.join(FOLDER))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|file| file.ends_with(".lua"))
        .collect();
    files.sort();
    files
}

fn find_script(project: &Path, name: &str) -> Result<String, ScriptError> {
    let files = script_files(project);
    let wanted = [name.to_owned(), format!("{name}.lua")];
    if let Some(file) = files.iter().find(|file| wanted.contains(file)) {
        return Ok(file.clone());
    }
    let message = if files.is_empty() {
        format!("There is no script {name}. The project has none in {FOLDER}/.")
    } else {
        format!(
            "There is no script {name}. {FOLDER}/ has: {}.",
            files.join(", ")
        )
    };
    Err(failed("unknown_script", EXIT_ARGUMENTS, message))
}

/// A project, scene and script that are loaded and ready to run.
pub(crate) struct LoadedScript {
    editor: ComponentWorkspace,
    file: String,
    name: String,
    scene: String,
    arguments: Arguments,
    save: bool,
    headless: Headless,
}

/// Run the request. `log` gets each line the script prints and each warning
/// of the load, as `(level, line)`.
pub(crate) fn run_project_script(
    request: &ScriptRequest,
    records: &Path,
    cancel: &Arc<AtomicBool>,
    mut log: impl FnMut(Level, &str),
) -> Result<ScriptReport, ScriptError> {
    let loaded = LoadedScript::open(request, records, cancel, &mut log)?;
    loaded.run(&mut log)
}

impl LoadedScript {
    pub(crate) fn open(
        request: &ScriptRequest,
        records: &Path,
        cancel: &Arc<AtomicBool>,
        log: &mut impl FnMut(Level, &str),
    ) -> Result<Self, ScriptError> {
        let shown = request.project.display();
        let project = ProjectDirectory::capture(&request.project)
            .map_err(|error| unreadable(format!("{shown}: {error}")))?;
        let root = project.root().to_owned();
        let other = open_elsewhere(&root, records);
        if let Some(pid) = other.filter(|_| request.save) {
            return Err(failed(
                "project_open",
                EXIT_SAVE,
                Text::EditorScriptProjectOpen
                    .plain()
                    .replace("{pid}", &pid.to_string()),
            ));
        }
        let file = find_script(&root, &request.script)?;
        let chunk = format!("{FOLDER}/{file}");
        let text = read_script(&root, &file)
            .ok_or_else(|| unreadable(format!("{chunk} can't be read as a script.")))?;
        let declaration = rot_behavior::inspect_editor_script(&chunk, &text)
            .map_err(|error| failed("script_unreadable", EXIT_PROJECT, error))?;
        if !declaration.in_tools() {
            return Err(arguments(
                Text::EditorScriptNoCommand
                    .plain()
                    .replace("{file}", &chunk),
            ));
        }
        let scene = match &request.scene {
            Some(scene) => scene.clone(),
            None => {
                let observed = project
                    .observe()
                    .map_err(|error| unreadable(format!("{shown}: {error}")))?;
                let choice = observed.choice().map_err(unreadable)?;
                choice.map_or("scene.json", |(file, _)| file).to_owned()
            }
        };
        let path = root.join(&scene);
        let session = ComponentSession::open(&path)
            .map_err(|error| unreadable(format!("{scene}: {error}")))?;
        let mut editor = ComponentWorkspace::assemble(path, session, None);
        editor.wait_for_assets(cancel)?;
        // Tools runs with what a person selected; here nobody did.
        editor.select(None);
        for entry in editor.console.entries() {
            if entry.level != Level::Info {
                log(entry.level, &entry.text);
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        if editor.imported_new_files() && !ProjectScripts::read(&root).import.is_empty() {
            log(Level::Warning, Text::ImportScriptsNotRun.plain());
        }
        let arguments = editor.typed_arguments(&declaration, &request.arguments)?;
        let name = declaration.name.clone();
        editor.editor_scripts.entries.push(Entry {
            file: file.clone(),
            length: text.len() as u64,
            text,
            declaration: Ok(declaration),
            broken: None,
            unloaded: None,
        });
        Ok(Self {
            editor,
            file,
            name,
            scene,
            arguments,
            save: request.save,
            headless: Headless {
                cancel: cancel.clone(),
                selected: false,
                keep_out: other.is_some(),
                log: Vec::new(),
            },
        })
    }

    pub(crate) fn run(
        self,
        log: &mut impl FnMut(Level, &str),
    ) -> Result<ScriptReport, ScriptError> {
        let Self {
            mut editor,
            file,
            name,
            scene,
            arguments,
            save,
            headless,
        } = self;
        let cancel = headless.cancel.clone();
        editor.console.clear();
        let run = Run {
            file: file.clone(),
            arguments,
            context: EditorScriptContext::default(),
            panel: false,
            handle: None,
        };
        let before = editor.session.scene().clone();
        let finished = editor.run_script_without_window(&run, headless, save);
        for line in &finished.log {
            log(Level::Info, line);
        }
        let error = finished.error;
        for entry in editor.console.entries() {
            let told = error.as_ref().is_some_and(|told| told.0 == entry.text);
            if entry.level != Level::Info && !told {
                log(entry.level, &entry.text);
            }
        }
        if let Some((message, unsaved)) = error {
            return Err(if cancel.load(Ordering::Relaxed) {
                interrupted()
            } else if unsaved {
                failed("not_saved", EXIT_SAVE, message)
            } else {
                failed("script_failed", EXIT_FAILED, message)
            });
        }
        let after = finished.scene.as_ref().unwrap_or(&before);
        let objects = compare(&before, after);
        Ok(ScriptReport {
            name,
            script: format!("{FOLDER}/{file}"),
            scene,
            saved: save,
            scene_changed: before != *after,
            objects,
            files: finished.files,
        })
    }
}

fn compare(before: &ComponentScene, after: &ComponentScene) -> SceneChanges {
    let old: HashMap<&str, _> = before
        .objects
        .iter()
        .map(|object| (object.id.as_str(), object))
        .collect();
    let mut changes = SceneChanges::default();
    let mut kept = 0;
    for object in &after.objects {
        match old.get(object.id.as_str()) {
            Some(previous) => {
                kept += 1;
                changes.changed += usize::from(*previous != object);
            }
            None => changes.added += 1,
        }
    }
    changes.removed = before.objects.len() - kept;
    changes
}

#[derive(Default)]
struct Finished {
    /// Why nothing was kept, and whether it was the save that refused.
    error: Option<(String, bool)>,
    log: Vec<String>,
    files: FileChanges,
    /// The scene as the script left it, when the script changed it.
    scene: Option<ComponentScene>,
}

impl ComponentWorkspace {
    /// Load the project's assets as the window does, and wait for them.
    fn wait_for_assets(&mut self, cancel: &AtomicBool) -> Result<(), ScriptError> {
        let ctx = egui::Context::default();
        while self.assets_loading() {
            if cancel.load(Ordering::Relaxed) {
                return Err(interrupted());
            }
            self.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        if self.assets.is_none() {
            let error = self.asset_error.take().unwrap_or_default();
            return Err(unreadable(format!("Assets: {error}")));
        }
        Ok(())
    }

    /// Whether loading the project gave files their first settings.
    #[cfg(any(target_os = "linux", windows))]
    fn imported_new_files(&self) -> bool {
        self.asset_watcher
            .as_ref()
            .is_some_and(|worker| worker.imported_without_scripts() > 0)
    }

    /// The declared defaults with the values given on the command line.
    fn typed_arguments(
        &self,
        declaration: &EditorScriptDeclaration,
        given: &[(String, String)],
    ) -> Result<Arguments, ScriptError> {
        let mut values = declaration.arguments.clone();
        for (name, text) in given {
            let Some((_, value)) = values.iter_mut().find(|(known, _)| known == name) else {
                let known: Vec<&str> = values.iter().map(|(name, _)| name.as_str()).collect();
                return Err(arguments(if known.is_empty() {
                    format!("--arg {name}: the script takes no arguments.")
                } else {
                    format!("--arg {name}: the script takes {}.", known.join(", "))
                }));
            };
            *value = self
                .typed_argument(value, text)
                .map_err(|expected| arguments(format!("--arg {name} needs {expected}.")))?;
        }
        declaration.check_arguments(&values).map_err(arguments)?;
        Ok(values)
    }

    /// `text` as the type the script declares, or what that type needs.
    fn typed_argument(&self, default: &PropertyValue, text: &str) -> Result<PropertyValue, String> {
        let number = |text: &str| {
            let number: Option<f64> = text.trim().parse().ok();
            number.filter(|number| number.is_finite())
        };
        let id = |find: &dyn Fn() -> Option<String>, what: &str| {
            if text.is_empty() {
                return Ok(None);
            }
            find().map(Some).ok_or_else(|| what.to_owned())
        };
        let value = match default {
            PropertyValue::Number(_) => PropertyValue::Number(number(text).ok_or("a number")?),
            PropertyValue::Bool(_) => PropertyValue::Bool(match text {
                "true" => true,
                "false" => false,
                _ => return Err("true or false".into()),
            }),
            PropertyValue::Text(_) => PropertyValue::Text(text.to_owned()),
            PropertyValue::Vec3(_) => {
                let parts: Option<Vec<f64>> = text.split(',').map(number).collect();
                let parts = parts.and_then(|parts| parts.try_into().ok());
                PropertyValue::Vec3(parts.ok_or("three numbers such as 1,0,2.5")?)
            }
            PropertyValue::TextList(_) => PropertyValue::TextList(
                serde_json::from_str(text).map_err(|_| r#"a JSON list such as ["a","b"]"#)?,
            ),
            PropertyValue::NumberList(_) => PropertyValue::NumberList(
                serde_json::from_str(text).map_err(|_| "a JSON list such as [1,2]")?,
            ),
            PropertyValue::ObjectRef(_) => PropertyValue::ObjectRef(id(
                &|| {
                    let objects = &self.session.scene().objects;
                    let object = objects.iter().find(|object| object.id == text)?;
                    Some(object.id.clone())
                },
                "the id of an object in the scene",
            )?),
            PropertyValue::PrefabRef(_) => PropertyValue::PrefabRef(id(
                &|| self.prefab_named(text),
                "a prefab's id or its Assets/ path",
            )?),
            PropertyValue::AssetRef(_) => PropertyValue::AssetRef(id(
                &|| self.asset_named(text),
                "an asset's id or its Assets/ path",
            )?),
            PropertyValue::SoundRef(sound) => {
                let mut sound = sound.clone();
                sound.asset_id = id(
                    &|| self.asset_named(text),
                    "a sound's id or its Assets/ path",
                )?;
                PropertyValue::SoundRef(sound)
            }
            PropertyValue::SceneRef(_)
            | PropertyValue::SensorRef(_)
            | PropertyValue::ObjectList(_)
            | PropertyValue::AssetList(_)
            | PropertyValue::PrefabList(_)
            | PropertyValue::SceneList(_)
            | PropertyValue::Curve(_)
            | PropertyValue::Group(_) => {
                return Err("a type --arg can't give. Leave it to its default".into())
            }
        };
        value.validate().map_err(|error| error.to_string())?;
        Ok(value)
    }

    fn prefab_named(&self, text: &str) -> Option<String> {
        self.prefab_files
            .iter()
            .find(|(id, file)| *id == text || file.source == text)
            .map(|(id, _)| id.clone())
    }

    fn asset_named(&self, text: &str) -> Option<String> {
        let store = self.assets.as_ref()?;
        store
            .infos()
            .find(|info| info.id == text || info.source == text)
            .map(|info| info.id.clone())
            .or_else(|| {
                self.material_files
                    .iter()
                    .find(|(id, file)| *id == text || file.source == text)
                    .map(|(id, _)| id.clone())
            })
    }

    fn run_script_without_window(&mut self, run: &Run, headless: Headless, save: bool) -> Finished {
        let cancel = headless.cancel.clone();
        let Some((entry, declaration)) = self.editor_scripts.by_file(&run.file) else {
            unreachable!("the script was loaded");
        };
        let (text, name) = (entry.text.clone(), declaration.name.clone());
        let checked = declaration.check_arguments(&run.arguments);
        let mut ran = self.execute_editor_script(run, &text, checked, Some(headless));
        let mut finished = Finished {
            log: ran.log,
            files: planned(&ran.files, ran.prefabs),
            ..Default::default()
        };
        if ran.result.is_ok() && cancel.load(Ordering::Relaxed) {
            ran.result = Err(Text::EditorScriptInterrupted.plain().into());
        }
        if ran.result.is_ok() && self.session.history_position().0 > ran.start {
            finished.scene = Some(self.session.scene().clone());
        }
        let mut result = ran.result;
        if save {
            result = result.and_then(|()| ran.files.commit());
        }
        let keep = result.is_ok() && save;
        let selection = ran.selection.clone();
        let mut error = if result.is_ok() && !save {
            // Taken back like a failed run, which is what restores the
            // scene, its prefab files and the folders the script made.
            self.roll_back_editor_script(ran.start, ran.selection)
                .map(|undo| (undo, false))
        } else {
            self.finish_editor_script(ran.start, &name, ran.selection, result)
                .map(|message| (message, false))
        };
        if keep && error.is_none() && finished.scene.is_some() && !self.save() {
            let why = self.error.take().unwrap_or_default();
            let undone = self.roll_back_editor_script(ran.start, selection);
            let text = match undone {
                None => Text::EditorScriptNotSaved.plain().to_owned(),
                Some(undo) => Text::EditorScriptNotUndone.plain().replace("{undo}", &undo),
            };
            error = Some((text.replace("{name}", &name).replace("{error}", &why), true));
        }
        if !(keep && error.is_none()) {
            let left = ran.files.roll_back();
            if !left.is_empty() {
                let message = files::left_message(&left);
                error = Some(match error {
                    Some((earlier, unsaved)) => (format!("{earlier} {message}"), unsaved),
                    None => (message, false),
                });
            }
        }
        finished.error = error;
        finished
    }
}

fn planned(files: &files::RunFiles, prefabs: Vec<String>) -> FileChanges {
    let (written, changes) = files.planned();
    FileChanges {
        written,
        created: changes.created,
        copied: changes.copied,
        moved: changes.moved,
        deleted: changes.deleted,
        prefabs,
    }
}

#[cfg(test)]
#[path = "editor_script_headless_tests.rs"]
mod tests;
