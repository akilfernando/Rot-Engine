//! The programs a commit would start because the repository or the user's
//! Git settings name them as hooks. They are named to the person before the
//! first run, and again when one of them changed. What a hook starts in its
//! turn is not looked into.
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
    /// The fingerprint covers the file each hook starts with, so that an
    /// answer holds until it changes. Otherwise each commit asks.
    pub lasting: bool,
}

/// What Git's settings say about hooks, from the repository's own and the
/// user's configuration together.
#[derive(Debug, Default)]
struct Settings {
    folder: bool,
    named: BTreeMap<String, Named>,
}

#[derive(Debug, Default)]
struct Named {
    command: Option<String>,
    events: Vec<String>,
    disabled: bool,
}

fn settings(entries: &[u8]) -> Result<Settings, Failure> {
    let mut settings = Settings::default();
    for entry in entries.split(|byte| *byte == 0) {
        let whole = String::from_utf8_lossy(entry);
        // A name that is not text could not be turned off or told apart.
        let hook = entry
            .get(..5)
            .is_some_and(|start| start.eq_ignore_ascii_case(b"hook."));
        if hook && matches!(whole, std::borrow::Cow::Owned(_)) {
            let key = whole.split('\n').next().unwrap_or_default();
            return Err(Failure::Refused(key.to_owned()));
        }
        let entry = whole;
        let (key, value) = match entry.split_once('\n') {
            Some((key, value)) => (key, Some(value)),
            None => (entry.as_ref(), None),
        };
        let Some((section, rest)) = key.split_once('.') else {
            continue;
        };
        if section.eq_ignore_ascii_case("core") && rest.eq_ignore_ascii_case("hookspath") {
            settings.folder = true;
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
    Ok(settings)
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

/// Whether `command` is plainly one file with plain words after it, none of
/// which could name another file. Then the file's content says what runs, as
/// far as any file does. Everything else is left to the shell, whose rules
/// are not guessed at here.
fn plain(top: &Path, command: &str) -> bool {
    let mut words = command.split(' ');
    let file = words.next().unwrap_or_default();
    // A program from elsewhere can be one that runs what it is told.
    let named = file.contains('/')
        && !file.starts_with('/')
        && file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-./+".contains(&byte))
        && runs(&top.join(file));
    named
        && words.all(|word| {
            word.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-=".contains(&byte))
                && word
                    .split('=')
                    .filter(|part| !part.is_empty())
                    .all(|part| top.join(part).symlink_metadata().is_err())
        })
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
        settings(&output.stdout)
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
        let folder = if settings.folder {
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
                return Err(Failure::Refused("core.hooksPath".into()));
            }
            let path = output.stdout.strip_suffix(b"\0").unwrap_or(&output.stdout);
            // Hooks run at the repository's top folder.
            #[cfg(unix)]
            let path = {
                use std::os::unix::ffi::OsStrExt;
                Path::new(std::ffi::OsStr::from_bytes(path)).to_path_buf()
            };
            #[cfg(not(unix))]
            let path = PathBuf::from(String::from_utf8_lossy(path).into_owned());
            repository.top.join(path)
        } else {
            repository.common_dir.join("hooks")
        };
        let mut names = Vec::new();
        let mut lasting = true;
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
                    lasting &= plain(&repository.top, command);
                    // A script it names is part of it.
                    for word in command.split_whitespace() {
                        let word = word.trim_matches(['"', '\'']);
                        let file = repository.top.join(word);
                        if file.is_file() {
                            hash_text(&mut hash, word);
                            hash_file(&mut hash, &file)
                                .map_err(|error| Failure::Failed(error.to_string()))?;
                        }
                    }
                    names.push((event.to_owned(), command.clone()));
                }
            }
        }
        Ok((!names.is_empty()).then(|| Hooks {
            names,
            fingerprint: format!("{:x}", hash.finalize()),
            lasting,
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
