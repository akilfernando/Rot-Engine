//! What a file holds in a commit and in the folder, read without starting
//! a program: `git cat-file blob` applies no filter and no text conversion.
use super::changes::Object;
use super::{run::Call, Failure, Git, Repository};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// One side of a difference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// The file is not there.
    None,
    Bytes(Vec<u8>),
    /// The file has this many bytes, more than the limit.
    TooLong(u64),
    /// A link, with the name it leads to.
    Link(String),
    /// A folder or something else without text of its own.
    Other,
    /// The repository knows the file, but this computer does not have it.
    NotHere,
}

/// What Git LFS keeps in a commit in a file's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LargeFile {
    pub sha256: String,
    pub size: u64,
}

impl LargeFile {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 1024 || !bytes.starts_with(b"version https://git-lfs.github.com/spec/v1\n")
        {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        // An extension changes the file once more: its text is not the file.
        if text.lines().any(|line| line.starts_with("ext-")) {
            return None;
        }
        let field = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
        let sha256 = field("oid sha256:")?;
        let valid = sha256.len() == 64 && sha256.bytes().all(|byte| byte.is_ascii_hexdigit());
        valid.then_some(Self {
            sha256: sha256.to_ascii_lowercase(),
            size: field("size ")?.parse().ok()?,
        })
    }

    /// Where Git LFS keeps the file on this computer.
    pub(super) fn store(&self, repository: &Repository) -> PathBuf {
        repository
            .common_dir
            .join("lfs/objects")
            .join(&self.sha256[..2])
            .join(&self.sha256[2..4])
            .join(&self.sha256)
    }

    /// The stored file, when this computer has it.
    pub fn open(&self, repository: &Repository) -> Option<std::fs::File> {
        let file = self.store(repository);
        file.symlink_metadata().ok().filter(|file| file.is_file())?;
        std::fs::File::open(file).ok()
    }
}

/// `path` below `project`, when it is a plain name inside it: no `..`, not
/// absolute, nothing of Git's own, and no folder on the way is a link that
/// leads elsewhere.
pub(super) fn inside(project: &Path, path: &str) -> Option<PathBuf> {
    inside_past(project, path, |_| false)
}

/// The same, where `goes` names files on the way that make room first.
pub(super) fn inside_past(
    project: &Path,
    path: &str,
    goes: impl Fn(&str) -> bool,
) -> Option<PathBuf> {
    let relative = Path::new(path);
    if path.is_empty() || cfg!(windows) && path.contains(['\\', ':']) {
        return None;
    }
    let mut folder = project.to_path_buf();
    let mut components = relative.components().peekable();
    let mut length = 0;
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            return None;
        };
        if name.to_str().is_some_and(|name| {
            name.trim_end_matches(['.', ' '])
                .eq_ignore_ascii_case(".git")
        }) {
            return None;
        }
        folder.push(name);
        length += name.len();
        let last = components.peek().is_none();
        let found = folder.symlink_metadata().ok().filter(|_| !last);
        if found.is_some_and(|found| {
            let makes_room = found.is_file() && path.get(..length).is_some_and(&goes);
            !found.is_dir() && !makes_room
        }) {
            return None;
        }
        length += 1;
    }
    Some(folder)
}

/// Names below a folder as they are written there. Where case does not
/// matter, `Gate.lua` also opens `gate.lua`, which is another name to Git.
pub(super) struct Names {
    root: PathBuf,
    folders: HashMap<PathBuf, HashSet<OsString>>,
}

impl Names {
    pub fn of(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            folders: HashMap::new(),
        }
    }

    /// Whether there is something under exactly this name.
    pub fn hold(&mut self, path: &str) -> bool {
        if self.root.join(path).symlink_metadata().is_err() {
            return false;
        }
        let mut folder = self.root.clone();
        Path::new(path).components().all(|name| {
            let known = self.folders.entry(folder.clone()).or_insert_with(|| {
                let entries = std::fs::read_dir(&folder).into_iter().flatten().flatten();
                entries.map(|entry| entry.file_name()).collect()
            });
            folder.push(name);
            known.contains(name.as_os_str())
        })
    }

    /// Whether a file, not a folder, has exactly this name.
    pub fn hold_file(&mut self, path: &str) -> bool {
        let found = self.root.join(path).symlink_metadata();
        found.is_ok_and(|found| !found.is_dir()) && self.hold(path)
    }
}

/// Reads at most `limit` bytes of the project's file as it is now.
pub(crate) fn present(project: &Path, path: &str, limit: u64) -> Side {
    let Some(file) = inside(project, path) else {
        return Side::Other;
    };
    let Ok(found) = file.symlink_metadata() else {
        return Side::None;
    };
    if found.is_symlink() {
        return std::fs::read_link(&file).map_or(Side::Other, |target| {
            Side::Link(target.to_string_lossy().into_owned())
        });
    }
    if !found.is_file() {
        return Side::Other;
    }
    if found.len() > limit {
        return Side::TooLong(found.len());
    }
    let mut bytes = Vec::with_capacity(found.len() as usize);
    match std::fs::File::open(&file).and_then(|file| file.take(limit + 1).read_to_end(&mut bytes)) {
        Ok(read) if read as u64 > limit => Side::TooLong(read as u64),
        Ok(_) => Side::Bytes(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Side::None,
        Err(_) => Side::Other,
    }
}

impl Git {
    /// Reads at most `limit` bytes of a file as a commit holds it.
    pub(super) fn content(
        &self,
        project: &Path,
        repository: &Repository,
        object: Option<&Object>,
        limit: u64,
        cancelled: &AtomicBool,
    ) -> Result<Side, Failure> {
        let Some(object) = object else {
            return Ok(Side::None);
        };
        if !object.is_file() && object.mode != 0o120_000 {
            return Ok(Side::Other);
        }
        let output = self.call(
            project,
            Call {
                args: &["cat-file", "-s", &object.id],
                ..Call::default()
            },
            cancelled,
        )?;
        let size = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>();
        let Some(size) = size.ok().filter(|_| output.ok) else {
            return Ok(Side::NotHere);
        };
        if size > limit {
            return Ok(Side::TooLong(size));
        }
        let bytes = self.read(project, &["cat-file", "blob", &object.id], cancelled)?;
        if !object.is_file() {
            return Ok(Side::Link(String::from_utf8_lossy(&bytes).into_owned()));
        }
        let Some(large) = LargeFile::read(&bytes) else {
            return Ok(Side::Bytes(bytes));
        };
        if large.size > limit {
            return Ok(Side::TooLong(large.size));
        }
        let mut bytes = Vec::new();
        Ok(large
            .open(repository)
            .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes).ok())
            .map(|_| bytes)
            .filter(|bytes| format!("{:x}", Sha256::digest(bytes)) == large.sha256)
            .map_or(Side::NotHere, Side::Bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_stays_inside_the_project() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path();
        std::fs::create_dir(project.join("Assets")).unwrap();
        for path in [
            "a.lua",
            "Assets/a.lua",
            "Assets/new/deep/a.lua",
            ".gitignore",
        ] {
            assert_eq!(inside(project, path), Some(project.join(path)), "{path}");
        }
        for path in [
            "",
            "../a.lua",
            "Assets/../../a.lua",
            "/etc/passwd",
            ".git/config",
            "Assets/.GIT/hooks/pre-commit",
        ] {
            assert_eq!(inside(project, path), None, "{path}");
        }
        #[cfg(unix)]
        {
            let elsewhere = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(elsewhere.path(), project.join("Assets/out")).unwrap();
            assert_eq!(inside(project, "Assets/out/a.lua"), None);
            // The link itself is in the project.
            assert!(inside(project, "Assets/out").is_some());
            assert!(matches!(present(project, "Assets/out", 10), Side::Link(_)));
        }
    }

    #[test]
    fn a_long_file_is_not_read() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a"), "12345").unwrap();
        assert_eq!(present(root.path(), "a", 5), Side::Bytes(b"12345".into()));
        assert_eq!(present(root.path(), "a", 4), Side::TooLong(5));
        assert_eq!(present(root.path(), "b", 4), Side::None);
    }

    #[test]
    fn a_large_file_note_is_told_from_text() {
        let oid = "ab".repeat(32);
        let note =
            format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 12345\n");
        assert_eq!(
            LargeFile::read(note.as_bytes()),
            Some(LargeFile {
                sha256: oid.clone(),
                size: 12345
            })
        );
        assert_eq!(LargeFile::read(b"return {}\n"), None);
        let escape = note.replace(&oid, &format!("../{}", &oid[3..]));
        assert_eq!(LargeFile::read(escape.as_bytes()), None);
        let changed = note.replace("oid ", "ext-0-foo sha256:00\noid ");
        assert_eq!(LargeFile::read(changed.as_bytes()), None);
    }
}
