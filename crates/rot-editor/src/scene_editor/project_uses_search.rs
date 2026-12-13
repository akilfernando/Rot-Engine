//! Read a reference list without changing the scene, imports or selection.
use super::{
    count, walk, FileKind, FileUse, Instances, Nesting, ProjectUses, Query, MAX_FILE_BYTES,
    MAX_ROWS,
};
use crate::scene_editor::project_startup::{regular_scene_name, ProjectDirectory};
use serde_json::Value;
use std::{collections::BTreeMap, fs::File, sync::Arc};

/// Leave room for many ordinary project files without admitting 4096
/// separate 32 MiB reads. Only prefab dependency data persists across files.
const READ_BUDGET: u64 = MAX_FILE_BYTES * 8;
const NESTING_BUDGET: u64 = MAX_FILE_BYTES;
const SETTINGS: &str = ".rot-project.json";

fn kind(name: &str, root: bool, declared: &[String]) -> Option<FileKind> {
    if root {
        if name == SETTINGS {
            Some(FileKind::ProjectSettings)
        } else if regular_scene_name(name) || declared.iter().any(|file| same_name(file, name)) {
            Some(FileKind::Scene)
        } else {
            None
        }
    } else {
        super::kind_of(name, false)
    }
}

fn same_name(left: &str, right: &str) -> bool {
    left == right || (cfg!(windows) && left.eq_ignore_ascii_case(right))
}

impl ProjectUses {
    pub(super) fn failure(reason: String) -> Self {
        Self {
            unreadable: vec![("Project".into(), reason)],
            ..Self::default()
        }
    }

    fn gap(&mut self, file: impl Into<String>, why: impl ToString) {
        if self.unreadable.len() >= MAX_ROWS {
            self.truncated = true;
            return;
        }
        let file = file.into();
        if !self.unreadable.iter().any(|(name, _)| name == &file) {
            self.unreadable.push((file, why.to_string()));
        }
    }
}

/// Only names and current, checked documents reach Nesting. Do not use
/// the watcher's previous bytes to infer a relationship after a disk edit.
fn nested_files(
    instances: &Instances,
    source: &str,
    read: &BTreeMap<String, Arc<[u8]>>,
    report: &mut ProjectUses,
) -> Instances {
    let mut checked = Instances::default();
    for (id, path, accepted) in &instances.prefabs {
        if same_name(path, source) {
            continue;
        }
        match read.get(path) {
            Some(bytes) if bytes == accepted => {
                checked
                    .prefabs
                    .push((id.clone(), path.clone(), Arc::clone(bytes)));
            }
            _ => report.gap(
                path,
                "This prefab changed or could not be checked. Refresh Assets and search again.",
            ),
        }
    }
    checked
}

struct Matches<'a> {
    query: &'a Query<'a>,
    nesting: Option<Nesting<'a>>,
    rows: usize,
}

impl Matches<'_> {
    fn check(
        &mut self,
        result: &mut ProjectUses,
        kind: FileKind,
        file: String,
        bytes: &[u8],
    ) -> bool {
        let value: Value = match serde_json::from_slice(bytes) {
            Ok(Value::Object(object)) => Value::Object(object),
            Ok(_) => {
                result.gap(file, "Expected a JSON object.");
                return false;
            }
            Err(error) => {
                result.gap(file, error);
                return false;
            }
        };
        let count = count(&value, self.query);
        let instances = match (kind, self.nesting.as_mut()) {
            (FileKind::Scene | FileKind::Prefab, Some(nesting)) => {
                nesting.instances(&value, &mut self.rows, &mut result.truncated)
            }
            _ => Vec::new(),
        };
        if count == 0 && instances.is_empty() {
            return false;
        }
        if result.uses.len() >= MAX_ROWS {
            result.truncated = true;
            return false;
        }
        result.uses.push(FileUse {
            kind,
            file,
            count,
            instances,
        });
        true
    }
}

struct Reader<'a> {
    project: &'a ProjectDirectory,
    cancelled: &'a dyn Fn() -> bool,
    remaining: u64,
}

impl Reader<'_> {
    fn read(
        &mut self,
        file: &walk::Candidate,
        report: &mut ProjectUses,
    ) -> Option<(File, Vec<u8>)> {
        let Some(remaining) = self.remaining.checked_sub(file.size()) else {
            report.truncated = true;
            return None;
        };
        self.remaining = remaining;
        report.files_read += 1;
        match file.read(self.project, self.cancelled) {
            Ok(data) => Some(data),
            Err(reason) => {
                report.gap(&file.relative, reason);
                None
            }
        }
    }
}

/// The active saved file is deliberately excluded from Find Uses. Its live
/// contents, including additions and removals, are reported under open_scene.
pub(in crate::scene_editor) fn find_in(
    project: &ProjectDirectory,
    open_scene: Option<&str>,
    query: &Query,
    instances: Option<&Instances>,
    cancelled: &dyn Fn() -> bool,
) -> ProjectUses {
    if cancelled() {
        return ProjectUses {
            truncated: true,
            ..Default::default()
        };
    }
    let names = project.search_scene_names();
    let declared = names.as_deref().unwrap_or_default();
    let list = walk::list(project, &|name, root| kind(name, root, declared), cancelled);
    let mut result = ProjectUses {
        truncated: list.truncated,
        unreadable: list.unreadable,
        ..Default::default()
    };
    if let Err(reason) = &names {
        result.gap(SETTINGS, reason);
    }
    let mut reader = Reader {
        project,
        cancelled,
        remaining: READ_BUDGET,
    };
    let mut prefabs = BTreeMap::new();
    let mut budget = NESTING_BUDGET;
    let mut pending = Vec::new();
    for candidate in list.files {
        if cancelled() {
            result.truncated = true;
            return result;
        }
        let file = &candidate.relative;
        if same_name(file, query.source)
            || (candidate.kind == FileKind::Scene
                && open_scene.is_some_and(|name| same_name(file, name)))
        {
            continue;
        }
        if instances.is_none() || candidate.kind != FileKind::Prefab {
            pending.push(candidate);
            continue;
        }
        let Some(remaining) = budget.checked_sub(candidate.size()) else {
            result.truncated = true;
            result.gap(file, "The prefab data exceeded the search limit.");
            continue;
        };
        budget = remaining;
        if let Some((_, bytes)) = reader.read(&candidate, &mut result) {
            prefabs.insert(candidate.relative, Arc::<[u8]>::from(bytes));
        }
    }
    let checked = instances.map(|links| nested_files(links, query.source, &prefabs, &mut result));
    let mut matches = Matches {
        query,
        nesting: checked
            .as_ref()
            .map(|checked| Nesting::new(checked, query.id)),
        rows: 0,
    };
    if let Some((scene, nesting)) = instances
        .and_then(|links| links.open_scene.as_ref())
        .zip(matches.nesting.as_mut())
    {
        result.open_instances = nesting.instances(scene, &mut matches.rows, &mut result.truncated);
    }
    for (file, bytes) in prefabs {
        if cancelled() {
            result.truncated = true;
            return result;
        }
        matches.check(&mut result, FileKind::Prefab, file, &bytes);
    }
    for candidate in pending {
        if cancelled() {
            result.truncated = true;
            break;
        }
        let Some((handle, bytes)) = reader.read(&candidate, &mut result) else {
            continue;
        };
        let file = candidate.relative;
        let matched = matches.check(&mut result, candidate.kind, file.clone(), &bytes);
        if matched && candidate.kind == FileKind::Scene {
            match project.pin_search_match(&file, &handle, &bytes) {
                Ok(pin) => {
                    result.scene_pins.insert(file, pin);
                }
                Err(reason) => {
                    result.uses.pop();
                    result.gap(file, reason);
                }
            }
        }
    }
    if let Err(reason) = project.verify() {
        return ProjectUses::failure(reason);
    }
    if names.is_ok() && names != project.search_scene_names() {
        result.gap(
            SETTINGS,
            "Scene names changed during the search. Search again.",
        );
    }
    result.uses.sort();
    result
        .unreadable
        .sort_by(|(a, _), (b, _)| (a.contains('/'), a).cmp(&(b.contains('/'), b)));
    result
}
