//! The project's `import` functions as the asset worker runs them: which
//! scripts, in which order, and how they are stopped. The person's answer
//! is checked where these are made (`editor_script_permission.rs`); the
//! worker never asks and never waits for one.
use rot_assets::{ChosenSettings, ImportRefusal, ImportRules, NewSource};
use rot_behavior::{run_import_script, ImportScriptAsset, ImportScriptError};
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, MutexGuard, PoisonError,
};

/// Most printed lines kept until the editor shows them.
const MAX_LINES: usize = 1_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the scripts printed, until the editor takes it for the Console.
#[derive(Default)]
pub(super) struct ImportLog(Mutex<Vec<String>>);

impl ImportLog {
    fn push(&self, line: String) {
        let mut lines = lock(&self.0);
        match lines.len() {
            0..MAX_LINES => lines.push(line),
            MAX_LINES => lines.push(format!(
                "Further output of import scripts dropped after {MAX_LINES} lines."
            )),
            _ => {}
        }
    }

    pub(super) fn take(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.0))
    }

    pub(super) fn is_empty(&self) -> bool {
        lock(&self.0).is_empty()
    }
}

/// The scripts with an `import` function, each with its file and text.
pub(super) struct ImportScripts {
    scripts: Vec<(String, String)>,
    cancel: Arc<AtomicBool>,
    log: Arc<ImportLog>,
    /// Scripts that reached a limit, and what is said of each. One endless
    /// script would otherwise take its whole limit for every file.
    spent: Mutex<BTreeMap<String, String>>,
}

impl ImportScripts {
    /// `scripts` are the files in `Editor/` (`rules.lua`) and their text.
    /// They run in name order.
    pub(super) fn new(
        mut scripts: Vec<(String, String)>,
        cancel: Arc<AtomicBool>,
        log: Arc<ImportLog>,
    ) -> Self {
        scripts.sort();
        Self {
            scripts,
            cancel,
            log,
            spent: Mutex::default(),
        }
    }

    /// The same scripts, stopped by `cancel` instead.
    pub(super) fn with_cancel(&self, cancel: Arc<AtomicBool>) -> Self {
        Self::new(self.scripts.clone(), cancel, self.log.clone())
    }

    /// Whether these are the same files with the same text.
    pub(super) fn same(&self, scripts: &[(&str, &str)]) -> bool {
        self.scripts.len() == scripts.len()
            && self
                .scripts
                .iter()
                .all(|(file, text)| scripts.contains(&(file.as_str(), text.as_str())))
    }

    /// End a running script and answer no more files.
    pub(super) fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl ImportRules for ImportScripts {
    fn choose(&self, source: NewSource) -> Result<Vec<ChosenSettings>, ImportRefusal> {
        let asset = ImportScriptAsset {
            path: source.path,
            kind: source.kind,
        };
        let mut chosen = Vec::new();
        for (file, text) in &self.scripts {
            if self.cancel.load(Ordering::Acquire) {
                return Err(ImportRefusal::Stopped);
            }
            let file = &format!("Editor/{file}");
            if let Some(message) = lock(&self.spent).get(file) {
                return Err(ImportRefusal::Refused(message.clone()));
            }
            let mut print = |line: String| self.log.push(format!("{file}: {line}"));
            match run_import_script(file, text, &asset, self.cancel.clone(), &mut print) {
                Ok(settings) => chosen.push(ChosenSettings {
                    script: file.clone(),
                    settings,
                }),
                Err(ImportScriptError::Cancelled) => return Err(ImportRefusal::Stopped),
                Err(ImportScriptError::Refused(message)) => {
                    return Err(ImportRefusal::Refused(message))
                }
                Err(ImportScriptError::Failed(message)) => {
                    return Err(ImportRefusal::Refused(named(file, message)))
                }
                Err(ImportScriptError::Limit(message)) => {
                    let message = named(file, message);
                    let later = format!(
                        "{file} runs again when it changes. It stopped at {}: {message}",
                        source.path
                    );
                    lock(&self.spent).insert(file.clone(), later);
                    return Err(ImportRefusal::Refused(message));
                }
            }
        }
        Ok(chosen)
    }
}

/// Lua names the file and line in most messages, not in every one.
fn named(file: &str, message: String) -> String {
    if message.contains(file) {
        message
    } else {
        format!("{file}: {message}")
    }
}

#[cfg(test)]
#[path = "import_scripts_tests.rs"]
mod tests;
