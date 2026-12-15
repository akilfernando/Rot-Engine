//! Literal dependencies which would change when moving one imported source.
//! Find Uses answers a different question: it also reports stable ID links.
use super::{search, walk, MAX_FILE_BYTES, MAX_ROWS};
use crate::scene_editor::project_startup::{regular_scene_name, ProjectDirectory};
use serde_json::Value;

#[path = "project_move_lua.rs"]
mod lua;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Scene,
    Settings,
    Document,
    Lua,
    Model,
}

impl walk::Document for Kind {
    const SETTINGS: Self = Self::Settings;
    const SCENE: Self = Self::Scene;
    const EDITOR: bool = true;

    fn byte_limit(self) -> u64 {
        match self {
            Self::Model => rot_assets::MAX_GLB_SOURCE_BYTES as u64,
            Self::Settings => rot_app::creation::MAX_DESCRIPTOR_BYTES as u64,
            Self::Scene => 64 * 1024 * 1024,
            Self::Document | Self::Lua => MAX_FILE_BYTES,
        }
    }
}

fn kind(name: &str, at_root: bool) -> Option<Kind> {
    if at_root {
        return if search::same_name(name, search::SETTINGS) {
            Some(Kind::Settings)
        } else {
            regular_scene_name(name).then_some(Kind::Scene)
        };
    }
    match name.rsplit_once('.')?.1 {
        "lua" => Some(Kind::Lua),
        "glb" | "gltf" | "fbx" => Some(Kind::Model),
        "vscript" | "prefab" => Some(Kind::Document),
        _ if name.ends_with(rot_assets::MATERIAL_EXTENSION)
            || name.ends_with(rot_assets::ANIMATION_CLIP_EXTENSION)
            || name.ends_with(rot_assets::TIMELINE_FILE_EXTENSION) =>
        {
            Some(Kind::Document)
        }
        _ => None,
    }
}

fn same_path(value: &str, path: &str) -> bool {
    let normalized;
    let value = if value.contains('\\') {
        normalized = value.replace('\\', "/");
        &normalized
    } else {
        value
    };
    #[cfg(windows)]
    return rot_support::platform::windows_names_equal(value, path);
    #[cfg(not(windows))]
    {
        value == path
    }
}

fn json_names(value: &Value, source: &str) -> bool {
    match value {
        Value::String(text) => same_path(text, source),
        Value::Object(entries) => entries
            .iter()
            .any(|(name, value)| same_path(name, source) || json_names(value, source)),
        Value::Array(items) => items.iter().any(|value| json_names(value, source)),
        _ => false,
    }
}

fn listing(
    project: &ProjectDirectory,
    registered: &[(String, Kind)],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<walk::Candidate<Kind>>, String> {
    let mut declared = Ok(Vec::new());
    let list = walk::list_project(project, &kind, cancelled, &mut |file| {
        declared = file
            .read(project, cancelled)
            .and_then(|(_, bytes)| ProjectDirectory::move_scene_names(&bytes));
        declared.as_ref().cloned().unwrap_or_default()
    });
    if let Some((file, error)) = list.unreadable.first() {
        return Err(format!(
            "Could not check {file} before moving this asset. {error}"
        ));
    }
    if list.truncated || cancelled() {
        return Err(
            "The path check stopped before reading the whole project. The asset stayed in place."
                .into(),
        );
    }
    for name in
        declared.map_err(|e| format!("Check {} before moving this asset. {e}", search::SETTINGS))?
    {
        if !list
            .files
            .iter()
            .any(|entry| entry.kind == Kind::Scene && search::same_name(&entry.relative, &name))
        {
            return Err(format!(
                "Could not check the project scene {name} before moving this asset."
            ));
        }
    }
    let mut files = list.files;
    let listed = files.len();
    for (name, kind) in registered {
        if files[..listed]
            .binary_search_by(|entry| entry.relative.cmp(name))
            .is_err()
        {
            if files.len() >= super::MAX_FILES {
                return Err(format!("Too many files to check {name} before this move."));
            }
            let extra = walk::Candidate::registered(project, name, *kind, cancelled)
                .map_err(|e| format!("Could not check registered source {name}. {e}"))?;
            files.push(extra);
        }
    }
    Ok(files)
}

pub(in crate::scene_editor) struct MoveCheck {
    project: ProjectDirectory,
    files: Vec<walk::Candidate<Kind>>,
    registered: Vec<(String, Kind)>,
}

impl MoveCheck {
    /// Redo the bounded listing under the publication locks. This catches
    /// additions, removals and edits after the negative scan, including a
    /// newly created settings file which could now reference the source.
    pub(in crate::scene_editor) fn verify(
        &self,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        if listing(&self.project, &self.registered, cancelled)? != self.files {
            return Err(
                "A project file changed while checking paths. Try moving the asset again.".into(),
            );
        }
        Ok(())
    }
}

pub(in crate::scene_editor) fn check_move(
    project: &ProjectDirectory,
    store: &rot_assets::AssetStore,
    source: &str,
    destination: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<MoveCheck, String> {
    check_move_except(project, store, source, destination, cancelled, &|_| false)
}

/// As [`check_move`], ignoring the files `ignored` names. An editor
/// script's move ignores `Editor/` scripts, which name the paths they move.
pub(in crate::scene_editor) fn check_move_except(
    project: &ProjectDirectory,
    store: &rot_assets::AssetStore,
    source: &str,
    destination: &str,
    cancelled: &dyn Fn() -> bool,
    ignored: &dyn Fn(&str) -> bool,
) -> Result<MoveCheck, String> {
    // Project imports can name a file outside Assets, including a root
    // glTF whose image URI starts with Assets/. Never walk unrelated trees.
    let mut sources = std::collections::BTreeMap::new();
    for path in store
        .models()
        .map(|m| &m.source)
        .chain(store.infos().map(|i| &i.source))
    {
        if cancelled() {
            return Err("Move cancelled.".into());
        }
        if let Some(file_kind) = kind(path, false) {
            sources.insert(path.clone(), file_kind);
            if sources.len() > super::MAX_FILES {
                return Err("Too many registered project files for a move.".into());
            }
        }
    }
    let (check, named) = scan(
        project,
        source,
        destination,
        sources.into_iter().collect(),
        cancelled,
    )?;
    let named: Vec<_> = named.into_iter().filter(|file| !ignored(file)).collect();
    if !named.is_empty() {
        return Err(format!(
            "{} {} this asset by its path. Update the listed files first.",
            named.join(", "),
            if named.len() == 1 { "uses" } else { "use" }
        ));
    }
    Ok(check)
}

fn scan(
    project: &ProjectDirectory,
    source: &str,
    destination: &str,
    registered: Vec<(String, Kind)>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(MoveCheck, Vec<String>), String> {
    let files = listing(project, &registered, cancelled)?;
    let mut remaining = 512_u64 * 1024 * 1024;
    let mut named = Vec::new();
    for file in &files {
        let path = &file.relative;
        remaining = remaining.checked_sub(file.size()).ok_or_else(|| {
            format!("Checking {path} would exceed the 512 MiB path search limit.")
        })?;
        let (_, bytes) = file
            .read(project, cancelled)
            .map_err(|e| format!("Could not check {path}. {e}"))?;
        let hit = match file.kind {
            Kind::Lua => {
                let text = std::str::from_utf8(&bytes)
                    .map_err(|_| format!("Check the text encoding of {path}."))?;
                let editor = path
                    .split_once('/')
                    .is_some_and(|(folder, _)| search::same_name(folder, "Editor"));
                lua::names(text, source, destination, editor)
                    .map_err(|e| format!("Check {path}. {e}"))?
            }
            Kind::Model => {
                let references = rot_assets::model_resource_paths(path, &bytes)
                    .map_err(|e| format!("Could not check model {path}. {e}"))?;
                if same_path(path, source) && !references.is_empty() {
                    return Err(format!("{path} loads {} relative to its folder. Embed its resources before moving the model.", references[0]));
                }
                references
                    .iter()
                    .any(|resource| same_path(resource, source) || same_path(resource, destination))
            }
            _ => {
                let value: Value = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Could not check {path}. {e}"))?;
                json_names(&value, source)
            }
        };
        if hit {
            named.push(path.clone());
            if named.len() == MAX_ROWS {
                break;
            }
        }
    }
    Ok((
        MoveCheck {
            project: project.clone(),
            files,
            registered,
        },
        named,
    ))
}

#[cfg(test)]
pub(super) fn path_references(root: &std::path::Path, source: &str) -> Result<Vec<String>, String> {
    let project = ProjectDirectory::capture(root)?;
    scan(
        &project,
        source,
        "Assets/Archive/unused",
        Vec::new(),
        &|| false,
    )
    .map(|(_, names)| names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SOURCE: &str = "Assets/Title Card.png";
    const TARGET: &str = "Assets/Archive/Title Card.png";

    fn check_move(
        project: &ProjectDirectory,
        source: &str,
        destination: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<MoveCheck, String> {
        let store = rot_assets::AssetStore::open(project.root()).unwrap();
        super::check_move(project, &store, source, destination, cancelled)
    }

    fn project() -> (tempfile::TempDir, ProjectDirectory) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Assets")).unwrap();
        let project = ProjectDirectory::capture(dir.path()).unwrap();
        (dir, project)
    }

    #[test]
    fn path_references_recheck_new_settings_changed_icon_and_added_script() {
        let (dir, project) = project();
        let settings = dir.path().join(search::SETTINGS);
        let checked = || check_move(&project, SOURCE, TARGET, &|| false).unwrap();
        let missing = checked();
        fs::write(&settings, r#"{"player":{"icon":"Assets/Other Card.png"}}"#).unwrap();
        assert!(missing.verify(&|| false).is_err());
        let old = checked();
        old.verify(&|| false).unwrap();
        fs::write(&settings, r#"{"player":{"icon":"Assets/Title Card.png"}}"#).unwrap();
        assert!(old.verify(&|| false).is_err());
        assert!(check_move(&project, SOURCE, TARGET, &|| false).is_err());
        fs::remove_file(&settings).unwrap();
        let current = checked();
        fs::write(
            dir.path().join("Assets/new.lua"),
            "return 'Assets/Title Card.png'",
        )
        .unwrap();
        assert!(current.verify(&|| false).is_err());
        assert!(check_move(&project, SOURCE, TARGET, &|| true).is_err());
        assert!(current.verify(&|| true).is_err());
    }

    #[test]
    fn path_references_cover_custom_startup_and_build_scenes_and_decoded_keys() {
        let (dir, project) = project();
        fs::write(
            dir.path().join(search::SETTINGS),
            r#"{
            "startup_scene":{"file":"Start.room","scene_id":"start"},
            "scenes_in_build":[{"file":"Island.map","scene_id":"world"}]
        }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("Start.room"),
            r#"{"refs":{"Assets/Title\u0020Card.png":true}}"#,
        )
        .unwrap();
        let missing = check_move(&project, SOURCE, TARGET, &|| false)
            .err()
            .unwrap();
        assert!(missing.contains("Island.map"), "{missing}");
        fs::write(
            dir.path().join("Island.map"),
            r#"{"files":["Assets\/Title Card.png"]}"#,
        )
        .unwrap();
        let error = check_move(&project, SOURCE, TARGET, &|| false)
            .err()
            .unwrap();
        assert!(
            error.contains("Start.room") && error.contains("Island.map"),
            "{error}"
        );
        assert!(check_move(
            &project,
            "Assets/Title Card",
            "Assets/Archive/Title Card",
            &|| false
        )
        .is_ok());
    }

    #[test]
    fn path_references_do_not_run_project_code_or_ignore_incomplete_sources() {
        let (dir, project) = project();
        let root = dir.path();
        let file = root.join("Assets/file.lua");
        fs::write(&file, "error('must not run') -- 'Assets/Title Card.png'").unwrap();
        let checked = check_move(&project, SOURCE, TARGET, &|| false).unwrap();
        fs::remove_file(&file).unwrap();
        assert!(checked.verify(&|| false).is_err());
        for bad in [&[255][..], &b"local value = 'broken"[..]] {
            fs::write(&file, bad).unwrap();
            let error = check_move(&project, SOURCE, TARGET, &|| false)
                .err()
                .unwrap();
            assert!(error.contains("file.lua"), "{error}");
        }
        fs::File::create(&file)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(check_move(&project, SOURCE, TARGET, &|| false).is_err());
        fs::remove_file(&file).unwrap();
        fs::write(root.join("Assets/invalid.gltf"), b"{").unwrap();
        let error = check_move(&project, SOURCE, TARGET, &|| false)
            .err()
            .unwrap();
        assert!(error.contains("invalid.gltf"), "{error}");
    }

    #[test]
    fn path_references_settings_publication_is_exclusive() {
        let (_dir, project) = project();
        let check = check_move(&project, SOURCE, TARGET, &|| false).unwrap();
        project
            .with_move_lock(|| {
                assert!(project.with_move_lock(|| Ok(())).is_err());
                check.verify(&|| false)
            })
            .unwrap();
        project.with_move_lock(|| check.verify(&|| false)).unwrap();
    }

    #[test]
    fn path_references_respect_platform_case_and_normalize_separators() {
        assert!(same_path(r"Assets\Title Card.png", SOURCE));
        assert_eq!(same_path(r"assets\TITLE CARD.PNG", SOURCE), cfg!(windows));
        assert!(!same_path("Assets/Title Card.png.bak", SOURCE));
        assert_eq!(same_path("Assets/ÉTÉ", "Assets/été"), cfg!(windows));
        assert_eq!(same_path("Assets/xΣ1", "Assets/xσ1"), cfg!(windows));
    }
}
