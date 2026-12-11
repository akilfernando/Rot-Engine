//! Read and publish checked project script source on Windows.

use super::file_identity::{open_regular, pin_regular, Identity};
use rot_assets::visual_script::{compile, is_visual_script, source_digest, SOURCE_CHANGED};
use rot_assets::{AssetError, AssetStore, MAX_LUA_SOURCE_BYTES, MAX_PROJECT_SIDECAR_BYTES};
use rot_support::platform::PinnedDirectory;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const CATALOG_CHANGED: &str = "asset catalog changed on disk; reopen before retrying";
const LUA_SOURCE_CHANGED: &str = "The Lua source or its folder changed. Inspect the latest source.";

#[derive(Clone, Copy)]
pub(crate) enum SourceKind {
    Lua,
    VisualScript,
}

impl SourceKind {
    fn name(self) -> &'static str {
        match self {
            Self::Lua => "Lua",
            Self::VisualScript => "Visual Script",
        }
    }

    fn source_changed(self) -> &'static str {
        match self {
            Self::Lua => LUA_SOURCE_CHANGED,
            Self::VisualScript => SOURCE_CHANGED,
        }
    }

    fn sidecar_changed(self) -> String {
        format!(
            "The {} import metadata is missing or changed. Refresh the asset and inspect the source again.",
            self.name()
        )
    }

    fn stage_prefix(self) -> &'static str {
        match self {
            Self::Lua => ".rot-lua-",
            Self::VisualScript => ".rot-visual-script-",
        }
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    identity: Identity,
    size: u64,
    last_write: u64,
}

impl Stamp {
    fn read(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self {
            identity: Identity::from_file(file)?,
            size: metadata.len(),
            last_write: metadata.last_write_time(),
        })
    }

    fn matches(&self, path: &Path) -> bool {
        open_regular(path)
            .and_then(|file| Self::read(&file))
            .is_ok_and(|current| current == *self)
    }
}

fn read_checked(file: &File, limit: usize) -> io::Result<(Stamp, Vec<u8>)> {
    let stamp = Stamp::read(file)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit || bytes.len() as u64 != stamp.size || Stamp::read(file)? != stamp {
        return Err(io::Error::other("File changed or exceeded its size limit."));
    }
    Ok((stamp, bytes))
}

fn matches_digest(bytes: &[u8], expected: &str) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|text| source_digest(text) == expected)
}

fn failure(code: &str, message: impl ToString) -> (String, String) {
    (
        code.into(),
        message.to_string().chars().take(1024).collect(),
    )
}

fn source_path(
    store: &AssetStore,
    kind: SourceKind,
    source: &str,
) -> Result<PathBuf, &'static str> {
    let supported = match kind {
        SourceKind::Lua => source.ends_with(".lua"),
        SourceKind::VisualScript => is_visual_script(source),
    };
    if !source.starts_with("Assets/")
        || !supported
        || source.contains(['\\', ':', '\0'])
        || source
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(['.', ' ']))
    {
        return Err(match kind {
            SourceKind::Lua => "Choose a regular Lua source in Assets.",
            SourceKind::VisualScript => "Choose a regular Visual Script in Assets.",
        });
    }
    Ok(store.root().join(source))
}

/// Read the graph resolved from the accepted asset ID without waiting for the catalog lock.
pub(crate) fn read_visual_script(store: &AssetStore, source: &str) -> Result<String, String> {
    read_source(store, SourceKind::VisualScript, source, None)
}

/// Read the registered Lua path resolved by the caller and require its accepted digest.
pub(crate) fn read_lua(
    store: &AssetStore,
    source: &str,
    expected_digest: &str,
) -> Result<String, String> {
    read_source(store, SourceKind::Lua, source, Some(expected_digest))
}

fn read_source(
    store: &AssetStore,
    kind: SourceKind,
    source: &str,
    expected_digest: Option<&str>,
) -> Result<String, String> {
    let changed = kind.source_changed();
    let path = source_path(store, kind, source)?;
    let parent = path.parent().expect("Script source is inside Assets");
    let _pin = PinnedDirectory::open(parent).map_err(|_| changed)?;
    let file = match kind {
        SourceKind::Lua => pin_regular(&path),
        SourceKind::VisualScript => open_regular(&path),
    }
    .map_err(|_| changed)?;
    let _sidecar = if matches!(kind, SourceKind::Lua) {
        // Hold both files while checking the registration and content against the snapshot.
        let metadata_path = store.root().join(format!("{source}.rotmeta"));
        let metadata_file = pin_regular(&metadata_path).map_err(|_| kind.sidecar_changed())?;
        let (_, metadata) = read_checked(&metadata_file, MAX_PROJECT_SIDECAR_BYTES)
            .map_err(|_| kind.sidecar_changed())?;
        store
            .verify_registered_source_sidecar(source, &metadata)
            .map_err(|_| kind.sidecar_changed())?;
        Some(metadata_file)
    } else {
        None
    };
    let (stamp, bytes) = read_checked(&file, MAX_LUA_SOURCE_BYTES).map_err(|_| changed)?;
    if !stamp.matches(&path) {
        return Err(changed.into());
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("The {} source must be UTF-8 text.", kind.name()))?;
    if expected_digest.is_some_and(|expected| source_digest(&text) != expected) {
        return Err(changed.into());
    }
    Ok(text)
}

/// The worker resolves `source` from the accepted script asset ID.
pub(crate) fn publish(
    store: &AssetStore,
    kind: SourceKind,
    source: &str,
    expected_digest: &str,
    text: &str,
    active: impl Fn() -> bool,
) -> Result<(), (String, String)> {
    let language = kind.name();
    let source_changed = kind.source_changed();
    let sidecar_changed = || kind.sidecar_changed();
    let project_changed =
        || format!("The project closed or moved before the {language} could be saved.");
    let stage_changed = || format!("The staged {language} changed before it could be saved.");
    let failed = |message: &str| failure("source_write_failed", message);
    let changed = || failure("source_changed", source_changed);
    let path = source_path(store, kind, source).map_err(failed)?;
    if text.len() > MAX_LUA_SOURCE_BYTES {
        return Err(failure(
            "source_write_failed",
            format!("the file is over {MAX_LUA_SOURCE_BYTES} bytes"),
        ));
    }
    match kind {
        SourceKind::Lua => {
            rot_behavior::check_lua_syntax(text)
                .map_err(|error| failure("source_write_failed", error))?;
        }
        SourceKind::VisualScript => {
            compile(text).map_err(|error| failure("source_write_failed", error))?;
        }
    }
    if !active() {
        return Err(failed(&project_changed()));
    }

    let parent = path.parent().expect("Script source is inside Assets");
    let _pin = PinnedDirectory::open(parent).map_err(|_| changed())?;
    let original = open_regular(&path).map_err(|_| changed())?;
    let (before, bytes) = read_checked(&original, MAX_LUA_SOURCE_BYTES).map_err(|_| changed())?;
    if !matches_digest(&bytes, expected_digest) {
        return Err(changed());
    }

    let mut staged = tempfile::Builder::new()
        .prefix(kind.stage_prefix())
        .tempfile_in(parent)
        .map_err(|error| failure("source_write_failed", error))?;
    staged
        .write_all(text.as_bytes())
        .and_then(|()| staged.as_file().sync_all())
        .map_err(|error| failure("source_write_failed", error))?;
    let staged_stamp =
        Stamp::read(staged.as_file()).map_err(|error| failure("source_write_failed", error))?;
    let metadata_path = store.root().join(format!("{source}.rotmeta"));

    store
        .with_current_catalog(|| {
            if !active() {
                return Err(AssetError(project_changed()));
            }
            // Registration can change on disk before the watcher updates the catalog.
            let metadata_file =
                open_regular(&metadata_path).map_err(|_| AssetError(sidecar_changed()))?;
            let (metadata_stamp, metadata) =
                read_checked(&metadata_file, MAX_PROJECT_SIDECAR_BYTES)
                    .map_err(|_| AssetError(sidecar_changed()))?;
            store
                .verify_registered_source_sidecar(source, &metadata)
                .map_err(|_| AssetError(sidecar_changed()))?;

            let staged_file =
                open_regular(staged.path()).map_err(|_| AssetError(stage_changed()))?;
            let (staged_now, staged_bytes) = read_checked(&staged_file, MAX_LUA_SOURCE_BYTES)
                .map_err(|_| AssetError(stage_changed()))?;
            if staged_stamp.identity != staged_now.identity || staged_bytes != text.as_bytes() {
                return Err(AssetError(stage_changed()));
            }

            let verified = open_regular(&path).map_err(|_| AssetError(source_changed.into()))?;
            let (current, bytes) = read_checked(&verified, MAX_LUA_SOURCE_BYTES)
                .map_err(|_| AssetError(source_changed.into()))?;
            if current != before || !matches_digest(&bytes, expected_digest) {
                return Err(AssetError(source_changed.into()));
            }
            if !metadata_stamp.matches(&metadata_path) {
                return Err(AssetError(sidecar_changed()));
            }
            if !staged_now.matches(staged.path()) {
                return Err(AssetError(stage_changed()));
            }
            if !active() {
                return Err(AssetError(project_changed()));
            }
            if !current.matches(&path) {
                return Err(AssetError(source_changed.into()));
            }

            // The directory stays pinned through replacement. The catalog lock
            // coordinates Rot writers. Outside editors can still change an
            // entry between its last check and the Windows rename.
            drop(original);
            drop(verified);
            drop(staged_file);
            staged
                .persist(&path)
                .map_err(|error| AssetError(error.to_string()))?;
            Ok(())
        })
        .map_err(|error| {
            let code = if error.0 == source_changed {
                "source_changed"
            } else if error.0 == CATALOG_CHANGED || error.0 == sidecar_changed() {
                "stale_asset_revision"
            } else {
                "source_write_failed"
            };
            failure(code, error)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::fs;

    const SOURCE: &str = "Assets/Logic/Counter.vscript";
    const SIDECAR: &str = "Assets/Logic/Counter.vscript.rotmeta";
    const ID: &str = "asset-b7c3e1a95d2f4a6c8e0b1d3f";
    const ORIGINAL: &str =
        include_str!("../../../../examples/content/button-counter/Assets/Counter.vscript");
    const METADATA: &[u8] = include_bytes!(
        "../../../../examples/content/button-counter/Assets/Counter.vscript.rotmeta"
    );
    const LUA_SOURCE: &str = "Assets/Logic/Marker.lua";
    const LUA_SIDECAR: &str = "Assets/Logic/Marker.lua.rotmeta";
    const LUA_ID: &str = "asset-adca9d5e69b1fdf1e92f735e";
    const LUA_ORIGINAL: &str = "return { speed = 3 }\n";
    const LUA_REVIEWED: &str = "return { speed = 6 }\n";
    const LUA_METADATA: &[u8] =
        include_bytes!("../../../../examples/content/button-counter/Assets/Marker.lua.rotmeta");

    fn project() -> (tempfile::TempDir, AssetStore) {
        let (project, store) = project_with(SOURCE, SIDECAR, ORIGINAL, METADATA);
        assert_eq!(store.asset_info(ID).unwrap().source, SOURCE);
        (project, store)
    }

    fn project_with(
        source: &str,
        sidecar: &str,
        text: &str,
        metadata: &[u8],
    ) -> (tempfile::TempDir, AssetStore) {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.path().join("Assets/Logic")).unwrap();
        fs::write(project.path().join(source), text).unwrap();
        fs::write(project.path().join(sidecar), metadata).unwrap();
        let mut store = AssetStore::open(project.path()).unwrap();
        assert!(store
            .reconcile_project_files(&BTreeSet::new(), || true)
            .is_empty());
        (project, store)
    }

    fn stage_exists(parent: &Path, kind: SourceKind) -> bool {
        fs::read_dir(parent).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(kind.stage_prefix())
        })
    }

    fn assert_files(root: &Path, source: &str, metadata: &[u8]) {
        assert_eq!(fs::read(root.join(SOURCE)).unwrap(), source.as_bytes());
        assert_eq!(fs::read(root.join(SIDECAR)).unwrap(), metadata);
        assert!(!stage_exists(
            &root.join("Assets/Logic"),
            SourceKind::VisualScript
        ));
    }

    fn replacement() -> String {
        assert_eq!(ORIGINAL.matches(r#""right": 3"#).count(), 1);
        ORIGINAL.replace(r#""right": 3"#, r#""right": 4"#)
    }

    #[test]
    fn replacement_reimports_the_original_id() {
        let (project, mut store) = project();
        assert_eq!(read_visual_script(&store, SOURCE).unwrap(), ORIGINAL);
        let replacement = replacement();
        publish(
            &store,
            SourceKind::VisualScript,
            SOURCE,
            &source_digest(ORIGINAL),
            &replacement,
            || true,
        )
        .unwrap();
        assert_files(project.path(), &replacement, METADATA);
        let changed = BTreeSet::from([SOURCE.into()]);
        assert!(store.reconcile_project_files(&changed, || true).is_empty());
        let asset = store.asset_info(ID).unwrap();
        assert_eq!(asset.source, SOURCE);
        assert_eq!(
            asset.hash.as_deref(),
            Some(source_digest(&replacement).as_str())
        );
    }

    #[test]
    fn detects_an_edit_arriving_after_staging() {
        let (project, store) = project();
        let newer = format!("{ORIGINAL}\n");
        let edited = Cell::new(false);
        let result = publish(
            &store,
            SourceKind::VisualScript,
            SOURCE,
            &source_digest(ORIGINAL),
            &replacement(),
            || {
                if !edited.get()
                    && stage_exists(
                        &project.path().join("Assets/Logic"),
                        SourceKind::VisualScript,
                    )
                {
                    fs::write(project.path().join(SOURCE), &newer).unwrap();
                    edited.set(true);
                }
                true
            },
        );
        assert!(edited.get());
        assert_eq!(result.unwrap_err().0, "source_changed");
        assert_files(project.path(), &newer, METADATA);
    }

    #[test]
    fn refuses_an_unreconciled_sidecar_change() {
        let (project, store) = project();
        let changed = br#"{"id":"changed-counter-id"}"#;
        fs::write(project.path().join(SIDECAR), changed).unwrap();
        assert_eq!(
            publish(
                &store,
                SourceKind::VisualScript,
                SOURCE,
                &source_digest(ORIGINAL),
                &replacement(),
                || true
            )
            .unwrap_err(),
            (
                "stale_asset_revision".into(),
                "The Visual Script import metadata is missing or changed. Refresh the asset and inspect the source again.".into()
            )
        );
        assert_files(project.path(), ORIGINAL, changed);
    }

    #[test]
    fn refuses_a_reparse_source_parent() {
        let (project, store) = project();
        let outside = tempfile::tempdir().unwrap();
        let assets = project.path().join("Assets");
        let parent = assets.join("Logic");
        let original_parent = project.path().join("Original Logic");
        fs::rename(&parent, &original_parent).unwrap();
        fs::write(outside.path().join("Counter.vscript"), ORIGINAL).unwrap();
        fs::write(outside.path().join("Counter.vscript.rotmeta"), METADATA).unwrap();
        let output = std::process::Command::new("cmd")
            .current_dir(&assets)
            .args(["/D", "/C", "mklink", "/J", "Logic"])
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let unavailable = read_visual_script(&store, SOURCE);
        let result = publish(
            &store,
            SourceKind::VisualScript,
            SOURCE,
            &source_digest(ORIGINAL),
            &replacement(),
            || true,
        );
        fs::remove_dir(&parent).unwrap();
        assert_eq!(unavailable.unwrap_err(), SOURCE_CHANGED);
        assert_eq!(result.unwrap_err().0, "source_changed");
        for location in [outside.path(), &original_parent] {
            assert_eq!(
                fs::read(location.join("Counter.vscript")).unwrap(),
                ORIGINAL.as_bytes()
            );
            assert_eq!(
                fs::read(location.join("Counter.vscript.rotmeta")).unwrap(),
                METADATA
            );
            assert!(!stage_exists(location, SourceKind::VisualScript));
        }
    }

    #[test]
    fn cleans_the_stage_if_the_worker_is_no_longer_active() {
        let (project, store) = project();
        assert_eq!(
            publish(
                &store,
                SourceKind::VisualScript,
                SOURCE,
                &source_digest(ORIGINAL),
                &replacement(),
                || {
                    !stage_exists(
                        &project.path().join("Assets/Logic"),
                        SourceKind::VisualScript,
                    )
                }
            )
            .unwrap_err(),
            (
                "source_write_failed".into(),
                "The project closed or moved before the Visual Script could be saved.".into()
            )
        );
        assert_files(project.path(), ORIGINAL, METADATA);
    }

    #[test]
    fn lua_read_and_publish_refuse_changed_source_or_registration() {
        let (project, store) = project_with(LUA_SOURCE, LUA_SIDECAR, LUA_ORIGINAL, LUA_METADATA);
        let path = project.path().join(LUA_SOURCE);
        let sidecar = project.path().join(LUA_SIDECAR);
        let info = store.ready_script(LUA_ID).unwrap().0;
        let accepted = info.hash.as_deref().unwrap();
        assert_eq!(info.source, LUA_SOURCE);
        assert_eq!(
            read_lua(&store, LUA_SOURCE, accepted).unwrap(),
            LUA_ORIGINAL
        );
        let apply = || {
            publish(
                &store,
                SourceKind::Lua,
                LUA_SOURCE,
                accepted,
                LUA_REVIEWED,
                || true,
            )
        };

        let changed = "return { speed = 9 }\n";
        fs::write(&path, changed).unwrap();
        assert_eq!(
            read_lua(&store, LUA_SOURCE, accepted).unwrap_err(),
            LUA_SOURCE_CHANGED
        );
        assert_eq!(apply().unwrap_err().0, "source_changed");
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);

        let wrong_id = br#"{"id":"changed-marker-id"}"#;
        fs::write(&path, LUA_ORIGINAL).unwrap();
        fs::write(&sidecar, wrong_id).unwrap();
        assert_eq!(
            read_lua(&store, LUA_SOURCE, accepted).unwrap_err(),
            SourceKind::Lua.sidecar_changed()
        );
        assert_eq!(apply().unwrap_err().0, "stale_asset_revision");
        assert_eq!(fs::read_to_string(&path).unwrap(), LUA_ORIGINAL);
        assert_eq!(fs::read(&sidecar).unwrap(), wrong_id.as_slice());

        fs::write(&sidecar, LUA_METADATA).unwrap();
        let catalog = project.path().join(".rot-assets.json");
        let mut catalog_bytes = fs::read(&catalog).unwrap();
        catalog_bytes.push(b'\n');
        fs::write(catalog, catalog_bytes).unwrap();
        assert_eq!(apply().unwrap_err().0, "stale_asset_revision");
        assert_eq!(fs::read_to_string(&path).unwrap(), LUA_ORIGINAL);
        assert_eq!(fs::read(&sidecar).unwrap(), LUA_METADATA);
        assert!(!stage_exists(
            &project.path().join("Assets/Logic"),
            SourceKind::Lua
        ));
    }

    #[test]
    fn lua_read_and_publish_refuse_a_replaced_parent_even_with_identical_bytes() {
        let (project, store) = project_with(LUA_SOURCE, LUA_SIDECAR, LUA_ORIGINAL, LUA_METADATA);
        let accepted = store
            .ready_script(LUA_ID)
            .unwrap()
            .0
            .hash
            .as_deref()
            .unwrap();
        let outside = tempfile::tempdir().unwrap();
        let assets = project.path().join("Assets");
        let parent = assets.join("Logic");
        let original_parent = project.path().join("Original Logic");
        fs::rename(&parent, &original_parent).unwrap();
        let external_source = outside.path().join("Marker.lua");
        fs::write(&external_source, LUA_ORIGINAL).unwrap();
        fs::write(outside.path().join("Marker.lua.rotmeta"), LUA_METADATA).unwrap();
        let output = std::process::Command::new("cmd")
            .current_dir(&assets)
            .args(["/D", "/C", "mklink", "/J", "Logic"])
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let read = read_lua(&store, LUA_SOURCE, accepted);
        let apply = publish(
            &store,
            SourceKind::Lua,
            LUA_SOURCE,
            accepted,
            LUA_REVIEWED,
            || true,
        );
        fs::remove_dir(parent).unwrap();
        assert_eq!(read.unwrap_err(), LUA_SOURCE_CHANGED);
        assert_eq!(apply.unwrap_err().0, "source_changed");
        for location in [outside.path(), &original_parent] {
            assert_eq!(
                fs::read_to_string(location.join("Marker.lua")).unwrap(),
                LUA_ORIGINAL
            );
            assert_eq!(
                fs::read(location.join("Marker.lua.rotmeta")).unwrap(),
                LUA_METADATA
            );
            assert!(!stage_exists(location, SourceKind::Lua));
        }
    }
}
