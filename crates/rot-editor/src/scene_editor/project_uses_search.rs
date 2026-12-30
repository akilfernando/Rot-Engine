//! Read a reference list without changing the scene, imports or selection.
use super::{
    count, walk, FileKind, FileUse, Instances, Nesting, ProjectUses, Query, MAX_FILE_BYTES,
    MAX_ROWS,
};
use crate::scene_editor::project_startup::{regular_scene_name, ProjectDirectory};
use rot_scene::localization::assets::{LanguageAssets, ASSETS_FILE};
use serde_json::Value;
use std::{collections::BTreeMap, fs::File, sync::Arc};

/// Leave room for many ordinary project files without admitting 4096
/// separate 32 MiB reads. Only prefab dependency data persists across files.
const READ_BUDGET: u64 = MAX_FILE_BYTES * 8;
const NESTING_BUDGET: u64 = MAX_FILE_BYTES;
pub(super) const SETTINGS: &str = ".rot-project.json";

fn kind(name: &str, root: bool) -> Option<FileKind> {
    if root {
        if same_name(name, SETTINGS) {
            Some(FileKind::ProjectSettings)
        } else if same_name(name, ASSETS_FILE) {
            Some(FileKind::LocalizedAssets)
        } else if regular_scene_name(name) {
            Some(FileKind::Scene)
        } else {
            None
        }
    } else {
        super::kind_of(name, false)
    }
}

pub(super) fn same_name(left: &str, right: &str) -> bool {
    left == right || (cfg!(windows) && left.eq_ignore_ascii_case(right))
}

impl ProjectUses {
    pub(in crate::scene_editor) fn failure(reason: String) -> Self {
        Self {
            unreadable: vec![("Project".into(), reason)],
            ..Self::default()
        }
    }

    pub(in crate::scene_editor) fn gap(&mut self, file: impl Into<String>, why: impl ToString) {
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
        // The text matcher deliberately preserves authored strings and map
        // keys. A malformed document cannot establish a negative result.
        let validation = match kind {
            FileKind::Scene => {
                rot_scene::component_scene::ComponentScene::read_json(bytes).map(drop)
            }
            FileKind::Prefab => {
                rot_scene::component_scene::PrefabSource::read_json(bytes).map(drop)
            }
            FileKind::Material => rot_scene::MaterialDocument::read_json(bytes).map(drop),
            FileKind::Atlas => rot_assets::SpriteAtlas::read_json(bytes)
                .map(drop)
                .map_err(|error| rot_scene::SceneError::Invalid(error.to_string())),
            FileKind::ProjectSettings => Ok(()), // parsed before selecting root files
            FileKind::LocalizedAssets => return self.check_table(result, file, bytes),
        };
        if let Err(error) = validation {
            result.gap(file, error);
            return false;
        }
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

impl Matches<'_> {
    /// The rows and cells of `localized-assets.csv` that name the asset.
    fn check_table(&self, result: &mut ProjectUses, file: String, bytes: &[u8]) -> bool {
        let table = match LanguageAssets::parse_bytes(bytes) {
            Ok(table) => table,
            Err(error) => {
                result.gap(file, error);
                return false;
            }
        };
        let count = table
            .rows
            .iter()
            .flat_map(|(asset, cells)| std::iter::once(asset).chain(cells))
            .filter(|id| *id == self.query.id)
            .count();
        if count == 0 {
            return false;
        }
        if result.uses.len() >= MAX_ROWS {
            result.truncated = true;
            return false;
        }
        result.uses.push(FileUse {
            kind: FileKind::LocalizedAssets,
            file,
            count,
            instances: Vec::new(),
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
        // Prefab sidecars also consume a file and their full byte count.
        if report.files_read >= super::MAX_FILES {
            report.truncated = true;
            return None;
        }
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
    let mut result = ProjectUses::default();
    let mut reader = Reader {
        project,
        cancelled,
        remaining: READ_BUDGET,
    };
    let mut settings = None;
    let mut names = Vec::new();
    let list = walk::list_project(project, &kind, cancelled, &mut |file| {
        if file.size() > rot_app::creation::MAX_DESCRIPTOR_BYTES as u64 {
            result.gap(SETTINGS, "The project settings file is too large.");
        } else if let Some((_, bytes)) = reader.read(file, &mut result) {
            match ProjectDirectory::search_scene_names(&bytes) {
                Ok(declared) => {
                    names = declared;
                    settings = Some(bytes);
                }
                Err(reason) => result.gap(SETTINGS, reason),
            }
        }
        names.clone()
    });
    result.truncated |= list.truncated;
    for (name, reason) in list.unreadable {
        result.gap(name, reason);
    }
    for name in &names {
        if !open_scene.is_some_and(|file| same_name(name, file))
            && !list
                .files
                .iter()
                .any(|file| file.kind == FileKind::Scene && same_name(name, &file.relative))
        {
            result.gap(name, "A declared scene could not be found.");
        }
    }
    let mut settings_file = None;
    let mut accepted = BTreeMap::new();
    if let Some(links) = instances {
        for (id, path, bytes) in &links.prefabs {
            accepted.insert(path.as_str(), (id, bytes));
        }
    }
    let mut checked = Instances::default();
    let mut prefabs = BTreeMap::new();
    let mut budget = NESTING_BUDGET;
    let mut pending = Vec::new();
    for candidate in list.files {
        if cancelled() {
            result.truncated = true;
            return result;
        }
        let file = &candidate.relative;
        if candidate.kind == FileKind::ProjectSettings {
            settings_file = Some(candidate);
            continue;
        }
        let source = same_name(file, query.source);
        if (source && (instances.is_none() || candidate.kind != FileKind::Prefab))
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
        let known = accepted.remove(file.as_str());
        let Some((_, bytes)) = reader.read(&candidate, &mut result) else {
            continue;
        };
        // A broken file cannot teach the graph a relationship.
        if let Err(reason) = rot_scene::component_scene::PrefabSource::read_json(&bytes) {
            result.gap(file, reason);
            continue;
        }
        let bytes = Arc::<[u8]>::from(bytes);
        // The sidecar, not just the prefab text, determines which asset
        // a placement references. Never infer an edge from stale cache data.
        if let Some((id, _)) = known.filter(|(_, old)| **old == bytes) {
            let verified = candidate
                .prefab_sidecar(project, cancelled)
                .and_then(|sidecar| {
                    let (_, metadata) = reader
                        .read(&sidecar, &mut result)
                        .ok_or_else(|| "Couldn't check the prefab ID.".to_string())?;
                    rot_assets::verify_project_prefab_sidecar(id, &metadata)
                        .map_err(|e| e.to_string())?;
                    candidate.verify_current(project, cancelled)
                });
            match verified {
                Ok(()) if !source => {
                    checked
                        .prefabs
                        .push((id.clone(), file.clone(), Arc::clone(&bytes)))
                }
                Ok(()) => (),
                Err(reason) => result.gap(file, reason),
            }
        } else {
            result.gap(
                file,
                "This prefab is new or changed. Refresh Assets and search again.",
            );
        }
        if !source {
            prefabs.insert(candidate.relative, bytes);
        }
    }
    for path in accepted.keys() {
        result.gap(
            *path,
            "This prefab could not be checked. Refresh Assets and search again.",
        );
    }
    let mut matches = Matches {
        query,
        nesting: instances.map(|_| Nesting::new(&checked, query.id, cancelled)),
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
        let file = candidate.relative.clone();
        let matched = matches.check(&mut result, candidate.kind, file.clone(), &bytes);
        if matched && candidate.kind == FileKind::Scene {
            match project
                .pin_search_match(&file, &handle, &bytes)
                .and_then(|pin| {
                    candidate.verify_current(project, cancelled)?;
                    Ok(pin)
                }) {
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
    if settings_file.is_none() {
        if let Err(reason) = walk::verify_no_settings(project) {
            result.gap(SETTINGS, reason);
        }
    }
    if let Some((candidate, bytes)) = settings_file.zip(settings) {
        match candidate.verify_current(project, cancelled) {
            Ok(()) => {
                matches.check(
                    &mut result,
                    FileKind::ProjectSettings,
                    candidate.relative,
                    &bytes,
                );
            }
            Err(reason) => result.gap(SETTINGS, reason),
        }
    }
    result.uses.sort();
    result
        .unreadable
        .sort_by(|(a, _), (b, _)| (a.contains('/'), a).cmp(&(b.contains('/'), b)));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_uses_detects_settings_created_after_the_listing() {
        let folder = tempfile::tempdir().unwrap();
        let project = ProjectDirectory::capture(folder.path()).unwrap();
        walk::verify_no_settings(&project).unwrap();
        std::fs::write(folder.path().join(SETTINGS), b"{}").unwrap();
        assert!(walk::verify_no_settings(&project).is_err());
    }

    #[test]
    fn project_uses_counts_sidecars_in_the_same_file_budget() {
        let folder = tempfile::tempdir().unwrap();
        let project = ProjectDirectory::capture(folder.path()).unwrap();
        std::fs::create_dir(folder.path().join("Assets")).unwrap();
        std::fs::write(folder.path().join("Assets/test.prefab"), b"{}").unwrap();
        std::fs::write(folder.path().join("Assets/test.prefab.rotmeta"), b"{}").unwrap();
        let source = walk::list_project(&project, &kind, &|| false, &mut |_| Vec::new())
            .files
            .pop()
            .unwrap();
        let sidecar = source.prefab_sidecar(&project, &|| false).unwrap();
        let mut result = ProjectUses {
            files_read: super::super::MAX_FILES - 1,
            ..Default::default()
        };
        let mut reader = Reader {
            project: &project,
            cancelled: &|| false,
            remaining: READ_BUDGET,
        };
        assert!(reader.read(&source, &mut result).is_some());
        assert!(reader.read(&sidecar, &mut result).is_none());
        assert!(result.truncated);
        assert_eq!(result.files_read, super::super::MAX_FILES);
    }
}
