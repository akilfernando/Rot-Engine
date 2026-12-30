//! The changed files of a project, from `git status`, and the rows the pane
//! lists them in.
use super::{run::Call, FileStatus, Git, Status};
use super::{Failure, Repository};
use crate::strings::Text;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

pub(super) const SIDECAR: &str = ".rotmeta";
/// The most bytes of a sidecar read to see whether an asset moved.
const MAX_SIDECAR: u64 = 64 * 1024;

/// A file as a commit holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Object {
    pub id: String,
    /// `100644`, `100755` for a program, `120000` for a link, `160000` for
    /// a repository of its own.
    pub mode: u32,
}

impl Object {
    pub(super) fn read(mode: &str, id: &str) -> Option<Self> {
        let mode = u32::from_str_radix(mode, 8).ok().filter(|mode| *mode > 0)?;
        Some(Self {
            id: id.to_owned(),
            mode,
        })
    }

    pub fn is_file(&self) -> bool {
        matches!(self.mode, 0o100_644 | 0o100_755)
    }
}

/// One changed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Change {
    /// Relative to the project root, with `/` separators.
    pub path: String,
    /// The name it had, when Git was told of a move.
    pub from: Option<String>,
    pub kind: FileStatus,
    /// The file in the last commit; for a move, under its earlier name.
    pub old: Option<Object>,
    /// The staged files say something else than the last commit.
    pub staged: bool,
    /// The staged content, when the folder's file is another one by now.
    pub waiting: Option<Object>,
    /// Git does not know the file yet.
    pub untracked: bool,
    /// Another repository's folder, or a name that is not text. It cannot be
    /// committed or discarded from here.
    pub folder: bool,
}

/// What the pane lists and a tick stands for: one file, or an asset with
/// its sidecar, or an asset that moved with all four of its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub path: String,
    pub from: Option<String>,
    pub kind: FileStatus,
    /// Every changed file the row stands for, the earlier names too.
    pub files: Vec<String>,
    pub folder: bool,
}

/// Parses `git status --porcelain=v2 -z --branch` output. `prefix` is the
/// project's path inside the repository (`git rev-parse --show-prefix`).
pub(crate) fn parse(output: &[u8], prefix: &str) -> Status {
    let mut status = Status::default();
    let mut oid = "";
    let mut head = "";
    let owned: Vec<_> = output
        .split(|byte| *byte == 0)
        .map(String::from_utf8_lossy)
        .collect();
    // A name that is not text cannot be handed back to Git: it is listed
    // and left alone.
    let damaged = |index: usize| matches!(owned.get(index), Some(std::borrow::Cow::Owned(_)));
    let mut index = 0;
    let mut at: HashMap<String, usize> = HashMap::new();
    let project_path = |path: &str| path.strip_prefix(prefix).map(str::to_owned);
    while index < owned.len() {
        let entry = owned[index].as_ref();
        let mut unusable = damaged(index);
        index += 1;
        let mut from = None;
        let mut index_has = None;
        let (kind, path, xy, old, module) = if let Some(header) = entry.strip_prefix("# ") {
            if let Some(value) = header.strip_prefix("branch.oid ") {
                oid = value;
            } else if let Some(value) = header.strip_prefix("branch.head ") {
                head = value;
            }
            continue;
        } else if let Some(path) = entry.strip_prefix("? ") {
            (FileStatus::New, path, "??", None, false)
        } else if let Some(rest) = entry.strip_prefix("1 ") {
            let fields: Vec<_> = rest.splitn(8, ' ').collect();
            let [xy, module, mode, staged, _, id, staged_id, path] = fields[..] else {
                continue;
            };
            index_has = Object::read(staged, staged_id);
            let old = Object::read(mode, id);
            (ordinary(xy), path, xy, old, module.starts_with('S'))
        } else if let Some(rest) = entry.strip_prefix("2 ") {
            // The original path follows as its own entry.
            let earlier = owned.get(index).map(AsRef::as_ref);
            unusable |= damaged(index);
            index += 1;
            let fields: Vec<_> = rest.splitn(9, ' ').collect();
            let [xy, module, mode, staged, _, id, staged_id, _, path] = fields[..] else {
                continue;
            };
            index_has = Object::read(staged, staged_id);
            if xy.contains('C') {
                (FileStatus::New, path, xy, None, module.starts_with('S'))
            } else {
                from = earlier.and_then(project_path);
                let old = Object::read(mode, id);
                (FileStatus::Renamed, path, xy, old, module.starts_with('S'))
            }
        } else if let Some(rest) = entry.strip_prefix("u ") {
            let fields: Vec<_> = rest.splitn(10, ' ').collect();
            let [xy, module, _, ours, _, _, _, id, _, path] = fields[..] else {
                continue;
            };
            let old = Object::read(ours, id);
            (FileStatus::Conflict, path, xy, old, module.starts_with('S'))
        } else {
            continue;
        };
        let Some(path) = project_path(path).filter(|path| !path.is_empty()) else {
            continue;
        };
        let untracked = xy == "??";
        if let Some(&known) = at.get(&path) {
            // Taken out of the staged files but still in the folder: Git
            // lists the file twice.
            let change: &mut Change = &mut status.changes[known];
            if untracked && change.kind == FileStatus::Deleted {
                change.kind = FileStatus::Modified;
                change.untracked = true;
            }
            continue;
        }
        at.insert(path.clone(), status.changes.len());
        status.changes.push(Change {
            folder: module || unusable || path.ends_with('/'),
            // `.A` is a new file Git was only told the name of.
            staged: !untracked && (!xy.starts_with('.') || xy.contains(['A', 'R', 'C'])),
            // Staged, and changed or deleted in the folder since.
            waiting: index_has.filter(|_| !xy.contains('.') && !untracked),
            path,
            from,
            kind,
            old,
            untracked,
        });
    }
    status.changes.sort_by(|a, b| a.path.cmp(&b.path));
    status.files = files(&status.changes);
    status.detached = head == "(detached)";
    status.head = (!oid.is_empty() && oid != "(initial)").then(|| oid.to_owned());
    status.branch = if status.detached {
        let short = oid.get(..7).unwrap_or(oid);
        Text::VersionControlDetached.plain().replace("{id}", short)
    } else {
        head.to_owned()
    };
    status.rows = rows(&status.changes, &[]);
    status
}

fn files(changes: &[Change]) -> HashMap<String, FileStatus> {
    changes
        .iter()
        .map(|change| (change.path.clone(), change.kind))
        .collect()
}

fn ordinary(xy: &str) -> FileStatus {
    let mut codes = xy.chars();
    let (x, y) = (codes.next(), codes.next());
    if x == Some('A') && y == Some('D') {
        // Staged and then removed: neither the commit nor the folder has it.
        FileStatus::Deleted
    } else if x == Some('A') || y == Some('A') {
        FileStatus::New
    } else if x == Some('D') || y == Some('D') {
        FileStatus::Deleted
    } else {
        FileStatus::Modified
    }
}

/// The editor's own files in a project, which stay on this computer. A new
/// project's `.gitignore` names them; without one they are left out here.
pub(crate) fn is_local(path: &str) -> bool {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let local_folder = [".rot-cache", ".rot-behaviors", ".rot-trash"];
    path.split('/').any(|part| local_folder.contains(&part))
        || name.starts_with('.') && name.ends_with(".rot-lock")
        || folder.is_empty() && matches!(name, ".rot-assets.lock" | ".rot-editor-debugger.json")
}

/// The rows for `changes`, sorted by path. `moved` names the earlier and
/// the new sidecar of each asset that moved.
fn rows(changes: &[Change], moved: &[(String, String)]) -> Vec<Row> {
    let by_path: HashMap<&str, &Change> = changes
        .iter()
        .map(|change| (change.path.as_str(), change))
        .collect();
    let source = |sidecar: &str| {
        sidecar
            .strip_suffix(SIDECAR)
            .filter(|source| by_path.contains_key(source))
            .map(str::to_owned)
    };
    // The row of a file, by path: itself, its asset, or where it moved to.
    let mut belongs: HashMap<String, String> = HashMap::new();
    for change in changes {
        if let Some(asset) = source(&change.path) {
            belongs.insert(change.path.clone(), asset);
        }
    }
    let mut from: HashMap<String, String> = HashMap::new();
    for (earlier, now) in moved {
        let row = source(now).unwrap_or_else(|| now.clone());
        let old = source(earlier).unwrap_or_else(|| earlier.clone());
        belongs.insert(earlier.clone(), row.clone());
        // Another file can have taken the earlier name since. It is a change
        // of its own.
        let gone = by_path
            .get(old.as_str())
            .is_some_and(|change| change.kind == FileStatus::Deleted);
        if old != *earlier && gone {
            belongs.insert(old.clone(), row.clone());
        }
        // Without its file, a sidecar's move is named after the sidecar.
        from.insert(row, old);
    }
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut rows: Vec<Row> = Vec::new();
    for change in changes {
        if belongs.contains_key(&change.path) || change.untracked && is_local(&change.path) {
            continue;
        }
        at.insert(&change.path, rows.len());
        let mut files = vec![change.path.clone()];
        files.extend(change.from.clone());
        let earlier = from.get(&change.path).cloned();
        rows.push(Row {
            path: change.path.clone(),
            kind: if earlier.is_some() && change.kind == FileStatus::New {
                FileStatus::Renamed
            } else {
                change.kind
            },
            from: earlier.or_else(|| change.from.clone()),
            files,
            folder: change.folder,
        });
    }
    for change in changes {
        let Some(&row) = belongs
            .get(&change.path)
            .and_then(|row| at.get(row.as_str()))
        else {
            continue;
        };
        let row = &mut rows[row];
        row.files.push(change.path.clone());
        row.files.extend(change.from.clone());
        row.folder |= change.folder;
        if change.kind == FileStatus::Conflict {
            row.kind = FileStatus::Conflict;
        }
    }
    rows
}

/// Git was told of a move, and the folder has a file at the earlier name
/// again: that file is a change of its own, and the move a new file.
fn split_moves(project: &Path, changes: &mut Vec<Change>) {
    let mut back = Vec::new();
    for change in changes.iter_mut() {
        let Some(from) = change.from.take_if(|from| {
            // `Gate.lua` to `gate.lua` can be one file under two names.
            from.to_lowercase() != change.path.to_lowercase()
                && project.join(from).symlink_metadata().is_ok()
        }) else {
            continue;
        };
        change.kind = FileStatus::New;
        back.push((from, change.old.take()));
    }
    for (path, old) in back {
        match changes.iter_mut().find(|change| change.path == path) {
            Some(change) => {
                change.old = old;
                change.kind = FileStatus::Modified;
                change.staged = true;
            }
            None => changes.push(Change {
                path,
                from: None,
                kind: FileStatus::Modified,
                old,
                staged: true,
                waiting: None,
                untracked: true,
                folder: false,
            }),
        }
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
}

/// The asset ID a sidecar holds.
fn asset_id(bytes: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    Some(value.get("id")?.as_str()?.to_owned())
}

/// Splits what `git cat-file --batch` prints into the objects it was asked
/// for; `None` for one the repository lacks.
fn batch(mut output: &[u8]) -> Vec<Option<&[u8]>> {
    let mut objects = Vec::new();
    while let Some(end) = output.iter().position(|byte| *byte == b'\n') {
        let header = String::from_utf8_lossy(&output[..end]);
        output = &output[end + 1..];
        let size = header
            .rsplit(' ')
            .next()
            .and_then(|size| size.parse::<usize>().ok());
        match size.and_then(|size| output.split_at_checked(size)) {
            Some((bytes, rest)) => {
                objects.push(Some(bytes));
                output = rest.get(1..).unwrap_or_default();
            }
            None => objects.push(None),
        }
    }
    objects
}

impl Git {
    /// Reads the branch and changed files for `project`. Read-only.
    pub fn status(&self, project: &Path, cancelled: &AtomicBool) -> Result<Status, Failure> {
        let repository = self.repository(project, cancelled)?;
        self.status_of(project, &repository, cancelled)
    }

    pub(super) fn status_of(
        &self,
        project: &Path,
        repository: &Repository,
        cancelled: &AtomicBool,
    ) -> Result<Status, Failure> {
        let output = self.read(
            project,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--branch",
                "--untracked-files=all",
                // A submodule's own config could run a filter.
                "--ignore-submodules=all",
                "--",
                ".",
            ],
            cancelled,
        )?;
        let mut status = parse(&output, &repository.prefix);
        status.busy = repository.busy();
        split_moves(project, &mut status.changes);
        status.files = files(&status.changes);
        let moved = self.moved(project, &status.changes, cancelled)?;
        status.rows = rows(&status.changes, &moved);
        Ok(status)
    }

    /// Assets moved without telling Git, as the Assets pane moves them: a
    /// deleted sidecar and a new one hold the same asset ID.
    fn moved(
        &self,
        project: &Path,
        changes: &[Change],
        cancelled: &AtomicBool,
    ) -> Result<Vec<(String, String)>, Failure> {
        let sidecars = |kind: FileStatus| {
            changes
                .iter()
                .filter(move |change| change.kind == kind && change.path.ends_with(SIDECAR))
        };
        let deleted: Vec<_> = sidecars(FileStatus::Deleted)
            .filter_map(|change| Some((change, change.old.as_ref().filter(|old| old.is_file())?)))
            .collect();
        if deleted.is_empty() {
            return Ok(Vec::new());
        }
        let new: Vec<(String, &Change)> = sidecars(FileStatus::New)
            .filter_map(|change| {
                let path = project.join(&change.path);
                let small = path
                    .symlink_metadata()
                    .is_ok_and(|file| file.is_file() && file.len() <= MAX_SIDECAR);
                let id = asset_id(&small.then(|| std::fs::read(path).ok()).flatten()?)?;
                Some((id, change))
            })
            .collect();
        if new.is_empty() {
            return Ok(Vec::new());
        }
        let mut wanted = String::new();
        for (_, old) in &deleted {
            wanted.push_str(&old.id);
            wanted.push('\n');
        }
        let output = self.call(
            project,
            Call {
                args: &["cat-file", "--batch"],
                input: Some(wanted.into_bytes()),
                ..Call::default()
            },
            cancelled,
        )?;
        if !output.ok {
            return Err(output.failure());
        }
        let mut used = HashSet::new();
        Ok(deleted
            .iter()
            .zip(batch(&output.stdout))
            .filter_map(|((earlier, _), bytes)| {
                let id = asset_id(bytes?)?;
                let (_, now) = new
                    .iter()
                    .find(|(other, now)| *other == id && !used.contains(&now.path))?;
                used.insert(now.path.clone());
                Some((earlier.path.clone(), now.path.clone()))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{isolated_git, setup};
    use super::*;
    use std::fs;

    const ID: &str = "0123456789abcdef0123456789abcdef01234567";
    const NONE: &str = "0000000000000000000000000000000000000000";

    fn row<'a>(status: &'a Status, path: &str) -> &'a Row {
        status
            .rows
            .iter()
            .find(|row| row.path == path)
            .unwrap_or_else(|| panic!("no row for {path}: {:?}", status.rows))
    }

    #[test]
    fn an_asset_and_its_sidecar_are_one_row() {
        let output = format!(
            "# branch.oid {ID}\0# branch.head main\0\
             1 .M N... 100644 100644 100644 {ID} {ID} Assets/a.png\0\
             1 .M N... 100644 100644 100644 {ID} {ID} Assets/a.png.rotmeta\0\
             1 .M N... 100644 100644 100644 {ID} {ID} Assets/b.png.rotmeta\0\
             ? Assets/new.lua\0? Assets/new.lua.rotmeta\0"
        );
        let status = parse(output.as_bytes(), "");
        assert_eq!(status.head.as_deref(), Some(ID));
        let paths: Vec<_> = status.rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(
            paths,
            ["Assets/a.png", "Assets/b.png.rotmeta", "Assets/new.lua"]
        );
        assert_eq!(
            row(&status, "Assets/a.png").files,
            ["Assets/a.png", "Assets/a.png.rotmeta"]
        );
        assert_eq!(row(&status, "Assets/new.lua").files.len(), 2);
    }

    #[test]
    fn staged_moves_unstaged_names_and_other_repositories_are_told_apart() {
        let output = format!(
            "# branch.oid (initial)\0# branch.head main\0\
             1 .A N... 000000 000000 100644 {NONE} {NONE} named.lua\0\
             1 AD N... 000000 100644 000000 {NONE} {ID} gone.lua\0\
             1 D. N... 100644 000000 000000 {ID} {NONE} kept.lua\0\
             2 R. N... 100644 100644 100644 {ID} {ID} R100 new.lua\0old.lua\0\
             1 M. S... 160000 160000 160000 {ID} {ID} module\0\
             ? kept.lua\0? nested/\0"
        );
        let status = parse(output.as_bytes(), "");
        assert_eq!(status.head, None);
        let change = |path: &str| {
            status
                .changes
                .iter()
                .find(|change| change.path == path)
                .unwrap()
        };
        assert_eq!(change("named.lua").kind, FileStatus::New);
        assert!(change("named.lua").staged && !change("named.lua").untracked);
        assert_eq!(change("gone.lua").kind, FileStatus::Deleted);
        assert_eq!(change("gone.lua").old, None);
        // Out of the staged files, still in the folder and in the commit.
        assert_eq!(change("kept.lua").kind, FileStatus::Modified);
        assert!(change("kept.lua").untracked && change("kept.lua").old.is_some());
        assert_eq!(status.file("kept.lua"), Some(FileStatus::Modified));
        assert_eq!(row(&status, "new.lua").files, ["new.lua", "old.lua"]);
        assert!(row(&status, "nested/").folder && row(&status, "module").folder);
    }

    #[test]
    fn the_editors_own_files_are_not_listed_as_changes() {
        for line in super::super::super::project_picker::PROJECT_GITIGNORE.lines() {
            if let Some(path) = line.strip_suffix('/') {
                assert!(is_local(&format!("{path}/a/b.bin")), "{line}");
            } else if !line.starts_with('#') {
                assert!(is_local(&line.replace('*', "yard")), "{line}");
            }
        }
        let output = "? .rot-cache/a\0? Assets/a.lua\0? Assets/rot-cache\0? .gitignore\0";
        let status = parse(output.as_bytes(), "");
        let paths: Vec<_> = status.rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(paths, [".gitignore", "Assets/a.lua", "Assets/rot-cache"]);
    }

    #[test]
    fn an_asset_moved_in_the_folder_is_one_row_with_all_its_files() {
        let root = tempfile::tempdir().unwrap();
        let Some(git) = isolated_git(root.path()) else {
            return;
        };
        let project = root.path().join("game");
        let assets = project.join("Assets");
        fs::create_dir_all(assets.join("Doors")).unwrap();
        for name in ["gate", "wall"] {
            fs::write(assets.join(format!("{name}.lua")), "return {}\n").unwrap();
            fs::write(
                assets.join(format!("{name}.lua.rotmeta")),
                format!("{{ \"id\": \"{name}-script\" }}\n"),
            )
            .unwrap();
        }
        assert!(setup(&git, &project, &["init", "-q", "-b", "main"]));
        assert!(setup(&git, &project, &["add", "."]));
        assert!(setup(&git, &project, &["commit", "-q", "-m", "start"]));
        for file in ["gate.lua", "gate.lua.rotmeta"] {
            fs::rename(assets.join(file), assets.join("Doors").join(file)).unwrap();
        }
        // Equal text is not a move: only the asset ID tells.
        fs::remove_file(assets.join("wall.lua")).unwrap();
        fs::write(assets.join("other.lua"), "return {}\n").unwrap();

        let status = git.status(&project, &AtomicBool::new(false)).unwrap();
        assert_eq!(status.changes.len(), 6, "{status:?}");
        let gate = row(&status, "Assets/Doors/gate.lua");
        assert_eq!(gate.kind, FileStatus::Renamed);
        assert_eq!(gate.from.as_deref(), Some("Assets/gate.lua"));
        let mut files = gate.files.clone();
        files.sort();
        assert_eq!(
            files,
            [
                "Assets/Doors/gate.lua",
                "Assets/Doors/gate.lua.rotmeta",
                "Assets/gate.lua",
                "Assets/gate.lua.rotmeta"
            ]
        );
        assert_eq!(row(&status, "Assets/wall.lua").kind, FileStatus::Deleted);
        assert_eq!(row(&status, "Assets/other.lua").kind, FileStatus::New);
        assert_eq!(status.rows.len(), 3, "{:?}", status.rows);
    }
}
