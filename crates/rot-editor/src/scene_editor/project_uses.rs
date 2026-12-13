//! Where an asset is used across the project's saved files: scenes,
//! prefabs, materials and project settings. Files are read from disk as
//! JSON text and searched for the asset's ID and path; no scene is loaded
//! into the editor. Work and memory are bounded and the scan runs off the
//! UI thread. Files are untrusted: an unreadable or malformed file is
//! named, never fatal.
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[path = "project_uses_search.rs"]
mod search;
pub(in crate::scene_editor) use search::find_in;
#[path = "project_uses_instances.rs"]
mod instances;
#[path = "project_uses_walk.rs"]
mod walk;
use instances::Nesting;
pub(crate) use instances::{InstanceUse, Instances};

/// The most files one search reads.
pub(crate) const MAX_FILES: usize = 4096;
/// The largest file one search reads.
pub(crate) const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// The deepest folder one search walks.
const MAX_DEPTH: usize = 16;
/// The most rows reported.
pub(crate) const MAX_ROWS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FileKind {
    Scene,
    Prefab,
    Material,
    ProjectSettings,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileUse {
    pub kind: FileKind,
    /// Project-relative path with `/` separators.
    pub file: String,
    /// How many places in the file name the asset.
    pub count: usize,
    /// For a prefab: its instances in this scene or prefab file.
    pub instances: Vec<InstanceUse>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProjectUses {
    /// Stable order: by kind, then path.
    pub uses: Vec<FileUse>,
    /// Files that could not be read or parsed, with the reason.
    pub unreadable: Vec<(String, String)>,
    /// More files or uses than the bounds allow; the list is partial.
    pub truncated: bool,
    pub files_read: usize,
    pub open_scene: usize,
    /// For a prefab: its instances in the open scene, read from memory.
    pub open_instances: Vec<InstanceUse>,
    /// Search hits retain the identity of the scene that was actually read.
    pub(in crate::scene_editor) scene_pins:
        std::collections::BTreeMap<String, crate::scene_editor::project_startup::ScenePin>,
}

/// What to look for: the asset's ID and its project-relative path. A
/// string value equal to either counts as one use.
pub(crate) struct Query<'a> {
    pub id: &'a str,
    pub source: &'a str,
}

fn kind_of(name: &str, at_root: bool) -> Option<FileKind> {
    if at_root && name == ".rot-project.json" {
        Some(FileKind::ProjectSettings)
    } else if at_root && name.ends_with(".scene.json") && !name.starts_with('.') {
        Some(FileKind::Scene)
    } else if !at_root && name.ends_with(".prefab") {
        Some(FileKind::Prefab)
    } else if !at_root && name.ends_with(".material.json") {
        Some(FileKind::Material)
    } else {
        None
    }
}

/// The files a search reads, in stable order, and whether the bounds cut
/// the list short. Hidden files and folders, symlinks and Play Check
/// sidecars are skipped.
/// A folder's entries by name, without hidden ones other than the project
/// settings file. `file_type` does not follow symlinks, so a symlink is
/// neither a file nor a folder here and is skipped.
fn listed(dir: &Path) -> Vec<(String, fs::FileType)> {
    let mut out: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .take(MAX_FILES * 4)
        .filter_map(|entry| {
            Some((
                entry.file_name().into_string().ok()?,
                entry.file_type().ok()?,
            ))
        })
        .filter(|(name, _)| !name.starts_with('.') || name == ".rot-project.json")
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(crate) fn candidate_files(root: &Path) -> (Vec<(FileKind, PathBuf)>, bool) {
    let mut files = Vec::new();
    let mut truncated = false;
    let entries = listed;
    for (name, kind) in entries(root) {
        if kind.is_file() && !name.ends_with(".play-check.json") {
            if let Some(kind) = kind_of(&name, true) {
                files.push((kind, root.join(name)));
            }
        }
    }
    let mut pending = vec![(root.join("Assets"), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        let mut folders = Vec::new();
        for (name, kind) in entries(&dir) {
            if files.len() >= MAX_FILES {
                truncated = true;
                break;
            }
            if kind.is_dir() {
                if depth + 1 < MAX_DEPTH {
                    folders.push(dir.join(&name));
                } else {
                    truncated = true;
                }
            } else if kind.is_file() {
                if let Some(kind) = kind_of(&name, false) {
                    files.push((kind, dir.join(name)));
                }
            }
        }
        pending.extend(folders.into_iter().rev().map(|dir| (dir, depth + 1)));
    }
    (files, truncated)
}

pub(crate) fn count(value: &Value, query: &Query) -> usize {
    let path = |text: &str| {
        text == query.source || (text.contains('\\') && text.replace('\\', "/") == query.source)
    };
    match value {
        Value::String(text) => usize::from(text == query.id || path(text)),
        Value::Array(items) => items.iter().map(|item| count(item, query)).sum(),
        // A map keyed by the asset's path (Lua modules) counts too.
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| usize::from(path(key)) + count(value, query))
            .sum(),
        _ => 0,
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("larger than {} MiB", MAX_FILE_BYTES >> 20));
    }
    // serde_json stops at 128 levels of nesting with an error.
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

/// Search the project. `cancelled` is polled between files.
#[cfg(test)]
pub(crate) fn find(root: &Path, query: &Query, cancelled: &dyn Fn() -> bool) -> ProjectUses {
    find_with(root, query, None, cancelled)
}

/// [`find`] that, for a prefab, also names its instances in each scene
/// and prefab file and in the open scene. See [`Instances`].
#[cfg(test)]
pub(crate) fn find_with(
    root: &Path,
    query: &Query,
    instances: Option<&Instances>,
    cancelled: &dyn Fn() -> bool,
) -> ProjectUses {
    let project = match crate::scene_editor::project_startup::ProjectDirectory::capture(root) {
        Ok(project) => project,
        Err(reason) => return ProjectUses::failure(reason),
    };
    find_in(&project, None, query, instances, cancelled)
}

/// The text files that can name an asset by its path: scenes, project
/// settings, prefabs, materials, Lua in Assets, editor scripts in Editor,
/// and visual scripts. Stable order; bounded like `candidate_files`.
fn text_files(root: &Path) -> (Vec<PathBuf>, bool) {
    let mut files = Vec::new();
    let mut truncated = false;
    for (name, kind) in listed(root) {
        if kind.is_file() && (name == ".rot-project.json" || name.ends_with(".scene.json")) {
            files.push(root.join(name));
        }
    }
    let text = |name: &str| {
        [".lua", ".vscript", ".prefab", ".material.json"]
            .iter()
            .any(|extension| name.ends_with(extension))
    };
    let mut pending = vec![(root.join("Editor"), 0usize), (root.join("Assets"), 0usize)];
    while let Some((dir, depth)) = pending.pop() {
        let mut folders = Vec::new();
        for (name, kind) in listed(&dir) {
            if files.len() >= MAX_FILES {
                truncated = true;
                break;
            }
            if kind.is_dir() && depth + 1 < MAX_DEPTH {
                folders.push(dir.join(&name));
            } else if kind.is_dir() {
                truncated = true;
            } else if kind.is_file() && text(&name) {
                files.push(dir.join(name));
            }
        }
        pending.extend(folders.into_iter().rev().map(|dir| (dir, depth + 1)));
    }
    (files, truncated)
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Saved files that name `source` by its path, so moving it would break
/// them. A Lua file in Assets is also named by its module, as in
/// `require("Scripts/enemy")` for `Assets/Scripts/enemy.lua`. A file that
/// cannot be read is an error, since it cannot be checked.
pub(crate) fn path_references(root: &Path, source: &str) -> Result<Vec<String>, String> {
    let mut needles = vec![source.to_owned()];
    if let Some(module) = source
        .strip_prefix("Assets/")
        .and_then(|path| path.strip_suffix(".lua"))
    {
        needles.push(format!("\"{module}\""));
        needles.push(format!("'{module}'"));
    }
    let (files, truncated) = text_files(root);
    if truncated {
        return Err(format!(
            "The project has more than {MAX_FILES} files to check for this path."
        ));
    }
    let mut named = Vec::new();
    for path in files {
        let file = relative(root, &path);
        if file == source {
            continue;
        }
        let mut bytes = Vec::new();
        let read = fs::File::open(&path)
            .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes));
        if read.is_err() || bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("Couldn't read {file} to check it for this path."));
        }
        let text = String::from_utf8_lossy(&bytes);
        // JSON may escape `/`; check both spellings.
        if needles.iter().any(|needle| {
            text.contains(needle.as_str()) || text.contains(&needle.replace('/', "\\/"))
        }) {
            named.push(file);
        }
    }
    Ok(named)
}

fn names_any(value: &Value, ids: &std::collections::BTreeSet<String>) -> bool {
    match value {
        Value::String(text) => ids.contains(text),
        Value::Array(items) => items.iter().any(|item| names_any(item, ids)),
        Value::Object(map) => map.values().any(|item| names_any(item, ids)),
        _ => false,
    }
}

/// The saved scenes and prefabs that name any of `ids` (a model and its
/// meshes), in stable order. A file that cannot be read, or bounds that cut
/// the search short, is an error: the answer would be a guess.
pub(crate) fn placements(
    root: &Path,
    ids: &std::collections::BTreeSet<String>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<String>, String> {
    let (files, truncated) = candidate_files(root);
    if truncated {
        return Err(format!(
            "the project has more than {MAX_FILES} files to check"
        ));
    }
    let mut named = Vec::new();
    for (kind, path) in files {
        if !matches!(kind, FileKind::Scene | FileKind::Prefab) {
            continue;
        }
        if cancelled() {
            return Err("the check was cancelled".into());
        }
        let file = relative(root, &path);
        let value =
            read_json(&path).map_err(|reason| format!("couldn't read {file} ({reason})"))?;
        if names_any(&value, ids) {
            named.push(file);
        }
    }
    Ok(named)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// Keep the entire format valid. Object names are plain strings, so
    /// these also catch a scan that accidentally matches substrings.
    fn document(names: &[&str]) -> String {
        let mut value: Value = serde_json::from_str(include_str!(
            "../../../../examples/content/nested-prefabs/Assets/Lantern.prefab"
        ))
        .unwrap();
        let base = &value["scene"]["objects"][0];
        let objects = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let mut row = base.clone();
                row["name"] = serde_json::json!(name);
                row["id"] = serde_json::json!(format!("item-{index}"));
                row
            })
            .collect::<Vec<_>>();
        value["scene"]["objects"] = Value::Array(objects);
        value.to_string()
    }

    #[test]
    fn project_uses_rejects_unchecked_settings_and_marks_missing_declarations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let settings = ".rot-project.json";
        write(
            root,
            "settings.backup",
            r#"{"startup_scene":{"file":"Custom.room","scene_id":"start"}}"#,
        );
        fs::hard_link(root.join("settings.backup"), root.join(settings)).unwrap();
        write(root, "Custom.room", &document(&["wall"]));
        let query = Query {
            id: "wall",
            source: "Assets/wall.png",
        };
        let checked = find(root, &query, &|| false);
        assert!(checked.uses.is_empty(), "{checked:?}");
        assert!(
            checked.unreadable.iter().any(|(file, _)| file == settings),
            "{checked:?}"
        );
        fs::remove_file(root.join(settings)).unwrap();
        write(
            root,
            settings,
            r#"{"startup_scene":{"file":"Missing.room","scene_id":"start"}}"#,
        );
        let missing = find(root, &query, &|| false);
        assert!(
            missing
                .unreadable
                .iter()
                .any(|(file, _)| file == "Missing.room"),
            "{missing:?}"
        );
        fs::File::create(root.join(settings))
            .unwrap()
            .set_len(rot_app::creation::MAX_DESCRIPTOR_BYTES as u64 + 1)
            .unwrap();
        let large = find(root, &query, &|| false);
        assert!(
            large
                .unreadable
                .iter()
                .any(|(file, why)| file == settings && why.contains("too large")),
            "{large:?}"
        );
        assert_eq!(large.files_read, 0);
        write(root, settings, r#"{"startup_scene":"wall"}"#);
        let broken = find(root, &query, &|| false);
        assert!(broken.uses.is_empty() && !broken.unreadable.is_empty());
    }

    #[test]
    fn project_uses_searches_declared_scenes_and_excludes_the_active_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            root,
            ".rot-project.json",
            r#"{
            "startup_scene":{"file":"Start.room","scene_id":"start"},
            "startup_transition":{"action_id":"door","target_scene":{"file":"Next.room","scene_id":"next"}}
        }"#,
        );
        write(root, "Start.room", &document(&["wall"]));
        write(root, "Next.room", &document(&[r"Assets\wall.png"]));
        write(root, "scene.json", &document(&["wall"]));
        write(root, "unrelated.json", &document(&["wall"]));
        let project =
            crate::scene_editor::project_startup::ProjectDirectory::capture(root).unwrap();
        let query = Query {
            id: "wall",
            source: "Assets/wall.png",
        };
        let found = find_in(&project, Some("scene.json"), &query, None, &|| false);
        assert_eq!(
            found
                .uses
                .iter()
                .map(|r| r.file.as_str())
                .collect::<Vec<_>>(),
            ["Next.room", "Start.room"],
            "{found:?}"
        );
        assert!(found.unreadable.is_empty() && !found.truncated);
        assert_eq!(found.scene_pins.len(), 2);
        let matched = found.scene_pins.get("Next.room").unwrap();
        matched.verify().unwrap();
        fs::rename(root.join("Next.room"), root.join("original.room")).unwrap();
        write(root, "Next.room", &document(&[r"Assets\wall.png"]));
        assert!(matched.verify().is_err());
        assert!(matched.load_current().is_err());
    }

    #[test]
    fn project_uses_keeps_an_incomplete_answer_distinct_from_no_matches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "scene.json", "not json");
        write(root, "Assets/Invalid.material.json", "true");
        write(
            root,
            "Assets/Invalid.prefab",
            r#"{"scene":{"objects":false}}"#,
        );
        write(
            root,
            "structural.scene.json",
            r#"{"scene":{"objects":"unused"}}"#,
        );
        write(root, "Assets/missing.material.json", r#"{"material":42}"#);
        fs::File::create(root.join("too-big.scene.json"))
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let found = find(
            root,
            &Query {
                id: "unused",
                source: "Assets/wall.png",
            },
            &|| false,
        );
        assert!(found.uses.is_empty());
        assert_eq!(found.unreadable.len(), 6, "{found:?}");
        assert!(found.scene_pins.is_empty());
    }

    #[test]
    fn project_uses_finds_basic_3d_and_mixed_case_scene_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let doc = document(&["asset", "asset-extra"]);
        let text = doc.as_str();
        write(root, "scene.json", text);
        write(root, "Other.ScEnE.JsOn", text);
        write(root, ".hidden.scene.json", text);
        write(root, "scene.play-check.json", text);
        let found = find(
            root,
            &Query {
                id: "asset",
                source: "Assets/Sound.wav",
            },
            &|| false,
        );
        assert_eq!(
            found
                .uses
                .iter()
                .map(|row| (row.file.as_str(), row.count))
                .collect::<Vec<_>>(),
            [("Other.ScEnE.JsOn", 1), ("scene.json", 1)]
        );
        assert!(found.unreadable.is_empty() && !found.truncated);
    }

    #[test]
    fn find_uses_of_an_animation_clip_lists_its_players_in_scenes_and_prefabs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/animation-clips")
            .canonicalize()
            .unwrap();
        let found = find(
            &root,
            &Query {
                id: "clip-animation-clips-spin",
                source: "Assets/Spin.anim.json",
            },
            &|| false,
        );
        let rows: Vec<_> = found
            .uses
            .iter()
            .map(|row| (row.kind, row.file.as_str(), row.count))
            .collect();
        assert_eq!(
            rows,
            [
                (FileKind::Scene, "clips.scene.json", 2),
                (FileKind::Prefab, "Assets/Coin.prefab", 1),
            ]
        );
    }

    #[test]
    fn find_uses_of_a_timeline_file_lists_both_scenes_that_play_it() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/timeline-files")
            .canonicalize()
            .unwrap();
        let found = find(
            &root,
            &Query {
                id: "timeline-timeline-files-gate",
                source: "Assets/Gate.timeline.json",
            },
            &|| false,
        );
        let rows: Vec<_> = found
            .uses
            .iter()
            .map(|row| (row.kind, row.file.as_str(), row.count))
            .collect();
        assert_eq!(
            rows,
            [
                (FileKind::Scene, "dock.scene.json", 1),
                (FileKind::Scene, "yard.scene.json", 1),
            ]
        );
    }

    #[test]
    fn find_lists_saved_files_in_order_and_names_unreadable_ones() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        write(root, "b.scene.json", &document(&["wall", "wall"]));
        write(root, "a.scene.json", &document(&["wall"]));
        write(root, "c.scene.json", &document(&["other"]));
        write(root, "a.scene.play-check.json", r#"{"texture":"wall"}"#);
        write(root, "broken.scene.json", "{ not json");
        write(
            root,
            ".rot-project.json",
            r#"{"player":{"icon":"Assets/wall.png"}}"#,
        );
        write(root, "Assets/Props/Crate.prefab", &document(&["wall"]));
        write(
            root,
            "Assets/Wall.material.json",
            &include_str!("../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json").replace("Painted Metal","wall"),
        );
        write(root, "Assets/wall.png.rotmeta", r#"{"id":"wall"}"#);
        // Nesting past serde_json's limit is an error, not a crash.
        write(root, "Assets/Deep.prefab", &"[".repeat(10_000));
        let found = find(
            root,
            &Query {
                id: "wall",
                source: "Assets/wall.png",
            },
            &|| false,
        );
        let rows: Vec<_> = found
            .uses
            .iter()
            .map(|row| (row.kind, row.file.as_str(), row.count))
            .collect();
        assert_eq!(
            rows,
            [
                (FileKind::Scene, "a.scene.json", 1),
                (FileKind::Scene, "b.scene.json", 2),
                (FileKind::Prefab, "Assets/Props/Crate.prefab", 1),
                (FileKind::Material, "Assets/Wall.material.json", 1),
                (FileKind::ProjectSettings, ".rot-project.json", 1),
            ]
        );
        let unreadable: Vec<_> = found
            .unreadable
            .iter()
            .map(|(file, _)| file.as_str())
            .collect();
        assert_eq!(unreadable, ["broken.scene.json", "Assets/Deep.prefab"]);
        assert!(!found.truncated);
        // The same search again gives the same list.
        assert_eq!(
            found,
            find(
                root,
                &Query {
                    id: "wall",
                    source: "Assets/wall.png"
                },
                &|| false
            )
        );
        // A cancelled search stops and says the list is partial.
        assert!(
            find(
                root,
                &Query {
                    id: "wall",
                    source: "x"
                },
                &|| true
            )
            .truncated
        );
    }

    #[test]
    fn a_large_project_is_searched_within_its_bounds() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let scene = document(&["m"; 200]);
        for n in 0..300 {
            let text = if n % 30 == 0 {
                scene.replace("\"m\"", "\"wall\"")
            } else {
                scene.clone()
            };
            write(root, &format!("level-{n:03}.scene.json"), &text);
        }
        let started = std::time::Instant::now();
        let found = find(
            root,
            &Query {
                id: "wall",
                source: "Assets/wall.png",
            },
            &|| false,
        );
        eprintln!(
            "300 scenes of {} bytes: {} files read, {} with uses, in {:?}",
            scene.len(),
            found.files_read,
            found.uses.len(),
            started.elapsed()
        );
        assert_eq!(found.files_read, 300);
        assert_eq!(found.uses.len(), 10);
        assert!(found.uses.iter().all(|row| row.count == 200));
    }

    #[test]
    fn path_references_name_requires_editor_scripts_and_settings() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        write(root, "Assets/Scripts/enemy.lua", "return {}");
        write(
            root,
            "Assets/player.lua",
            "local enemy = require('Scripts/enemy')",
        );
        write(
            root,
            "Editor/tidy.lua",
            "editor.read_asset(\"Assets/Data/levels.json\")",
        );
        write(
            root,
            ".rot-project.json",
            r#"{"fonts":["Assets\/Fonts\/Title.ttf"]}"#,
        );
        write(root, "Assets/Fonts/Title.ttf", "font");
        assert_eq!(
            path_references(root, "Assets/Scripts/enemy.lua").unwrap(),
            ["Assets/player.lua"]
        );
        assert_eq!(
            path_references(root, "Assets/Data/levels.json").unwrap(),
            ["Editor/tidy.lua"]
        );
        assert_eq!(
            path_references(root, "Assets/Fonts/Title.ttf").unwrap(),
            [".rot-project.json"]
        );
        assert!(path_references(root, "Assets/other.png")
            .unwrap()
            .is_empty());
    }
}
