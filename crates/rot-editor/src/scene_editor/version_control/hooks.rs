//! The programs a commit would start because the repository or the user's
//! Git settings name them as hooks. They are named to the person before the
//! first run, and again when one of them changed.
use super::{run::Call, Failure, Git, Repository};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The hooks `git commit` runs (`git help hooks`), the last two for the
/// staged files and the branch it writes.
const COMMIT: [&str; 6] = [
    "pre-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-index-change",
    "reference-transaction",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hooks {
    /// Each hook with the file or command it runs.
    pub names: Vec<(String, String)>,
    /// Changes when a hook is added, removed or edited.
    pub fingerprint: String,
}

/// What Git's settings say about hooks, from the repository's own and the
/// user's configuration together.
#[derive(Debug, Default)]
struct Settings {
    folder: Option<String>,
    named: BTreeMap<String, Named>,
}

#[derive(Debug, Default)]
struct Named {
    command: Option<String>,
    events: Vec<String>,
    disabled: bool,
}

fn settings(entries: &[u8]) -> Settings {
    let mut settings = Settings::default();
    for entry in entries.split(|byte| *byte == 0) {
        let entry = String::from_utf8_lossy(entry);
        let (key, value) = match entry.split_once('\n') {
            Some((key, value)) => (key, Some(value)),
            None => (entry.as_ref(), None),
        };
        let Some((section, rest)) = key.split_once('.') else {
            continue;
        };
        if section.eq_ignore_ascii_case("core") && rest.eq_ignore_ascii_case("hookspath") {
            settings.folder = value.map(str::to_owned);
        }
        if !section.eq_ignore_ascii_case("hook") {
            continue;
        }
        let Some((name, variable)) = rest.rsplit_once('.') else {
            continue;
        };
        let named = settings.named.entry(name.to_owned()).or_default();
        match variable.to_ascii_lowercase().as_str() {
            "command" => named.command = value.map(str::to_owned),
            // An empty value forgets the ones before it.
            "event" => match value.unwrap_or_default() {
                "" => named.events.clear(),
                event => named.events.push(event.to_owned()),
            },
            "enabled" => {
                let value = value.unwrap_or("true").to_ascii_lowercase();
                named.disabled = matches!(value.as_str(), "false" | "no" | "off" | "0" | "");
            }
            _ => {}
        }
    }
    settings
}

/// Whether Git would run this file as a hook.
fn runs(file: &Path) -> bool {
    let Ok(found) = file.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        found.is_file() && found.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    found.is_file()
}

fn hook_file(folder: &Path, event: &str) -> Option<PathBuf> {
    let file = folder.join(event);
    if runs(&file) {
        return Some(file);
    }
    let program = folder.join(format!("{event}.exe"));
    (cfg!(windows) && runs(&program)).then_some(program)
}

fn hash_file(hash: &mut Sha256, file: &Path) -> std::io::Result<()> {
    let mut file = std::fs::File::open(file)?;
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            return Ok(());
        }
        hash.update(&chunk[..read]);
    }
}

/// A text with its length before it, so that two texts never run together.
fn hash_text(hash: &mut Sha256, text: &str) {
    hash.update((text.len() as u64).to_le_bytes());
    hash.update(text.as_bytes());
}

impl Git {
    /// The configuration of every level as Git uses it.
    fn all_settings(&self, project: &Path, cancelled: &AtomicBool) -> Result<Settings, Failure> {
        let output = self.call(
            project,
            Call {
                // `--type=path` is per key: `~` is expanded below.
                args: &["config", "--list", "-z"],
                // As it is, without the editor's own `core.hooksPath`.
                hooks: true,
                ..Call::default()
            },
            cancelled,
        )?;
        if !output.ok {
            return Err(output.failure());
        }
        Ok(settings(&output.stdout))
    }

    /// The hooks a commit in this repository would run; `None` for none.
    /// Nothing is run to find out.
    pub(super) fn hooks(
        &self,
        project: &Path,
        repository: &Repository,
        cancelled: &AtomicBool,
    ) -> Result<Option<Hooks>, Failure> {
        let settings = self.all_settings(project, cancelled)?;
        let folder = match settings.folder {
            None => repository.common_dir.join("hooks"),
            Some(_) => {
                let output = self.call(
                    project,
                    Call {
                        args: &["config", "-z", "--type=path", "--get", "core.hooksPath"],
                        hooks: true,
                        ..Call::default()
                    },
                    cancelled,
                )?;
                if !output.ok {
                    return Err(output.failure());
                }
                let path = String::from_utf8_lossy(&output.stdout);
                // Hooks run at the repository's top folder.
                repository.top.join(path.trim_end_matches('\0'))
            }
        };
        let mut names = Vec::new();
        let mut hash = Sha256::new();
        for event in COMMIT {
            if let Some(file) = hook_file(&folder, event) {
                let top = repository.top.canonicalize().unwrap_or_default();
                let shown = file
                    .strip_prefix(&repository.top)
                    .or_else(|_| file.strip_prefix(&top))
                    .unwrap_or(&file);
                let shown = shown.display().to_string();
                hash_text(&mut hash, event);
                hash_text(&mut hash, &shown);
                hash_file(&mut hash, &file).map_err(|error| Failure::Failed(error.to_string()))?;
                names.push((event.to_owned(), shown));
            }
            for (name, named) in &settings.named {
                let Some(command) = named.command.as_ref().filter(|_| !named.disabled) else {
                    continue;
                };
                if named.events.iter().any(|own| own == event) {
                    hash_text(&mut hash, event);
                    hash_text(&mut hash, name);
                    hash_text(&mut hash, command);
                    names.push((event.to_owned(), command.clone()));
                }
            }
        }
        Ok((!names.is_empty()).then(|| Hooks {
            names,
            fingerprint: format!("{:x}", hash.finalize()),
        }))
    }

    /// Settings that turn off the hooks named in the configuration, for the
    /// commands the editor runs for itself. `core.hooksPath` turns off those
    /// in the hooks folder.
    pub(super) fn no_named_hooks(
        &self,
        project: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Vec<(String, String)>, Failure> {
        let settings = self.all_settings(project, cancelled)?;
        Ok(settings
            .named
            .into_keys()
            .map(|name| (format!("hook.{name}.enabled"), "false".to_owned()))
            .collect())
    }
}
