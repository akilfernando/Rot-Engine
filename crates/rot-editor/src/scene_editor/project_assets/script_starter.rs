//! Publish built-in script starters through the Windows project asset worker.

use super::windows_files::{AssetDirectory, StagedFile};
use super::{script_filename, ScriptTemplate};
use rot_assets::visual_script::source_digest;
use rot_assets::{AssetStateIdentity, AssetStore};
use rot_support::platform::PublicationDirectory;
use std::io;
use std::path::Path;

pub(in crate::scene_editor) struct PreparedScriptStarter {
    directory: AssetDirectory,
    name: String,
    source: String,
    template: ScriptTemplate,
    catalog: AssetStateIdentity,
    project_identity: [u64; 3],
}

#[derive(Debug)]
pub(in crate::scene_editor) struct CreatedScriptStarter {
    pub(in crate::scene_editor) id: String,
    pub(in crate::scene_editor) source: String,
    pub(in crate::scene_editor) asset_revision: u64,
    pub(in crate::scene_editor) digest: String,
}

type CreateError = (String, String);
pub(in crate::scene_editor) type Result = std::result::Result<CreatedScriptStarter, CreateError>;

pub(super) struct Published {
    pub(super) source: String,
    id: String,
    template: ScriptTemplate,
    digest: String,
    metadata: Vec<u8>,
    _source_file: StagedFile,
    _sidecar_file: StagedFile,
    _directory: AssetDirectory,
}

impl Published {
    pub(super) fn confirm(self, store: &AssetStore) -> Result {
        let fail = || {
            failure(
                "source_import_failed",
                format!(
                    "Created {}, but Assets could not confirm the new script. Check its import status.",
                    self.source
                ),
            )
        };
        let (info, text) = store.verify_script(&self.id).map_err(|_| fail())?;
        if info.source != self.source
            || info.hash.as_deref() != Some(&self.digest)
            || text.as_ref() != self.template.imported_text().as_ref()
        {
            return Err(fail());
        }
        store
            .verify_registered_source_sidecar(&self.source, &self.metadata)
            .map_err(|_| fail())?;
        Ok(CreatedScriptStarter {
            id: self.id,
            source: self.source,
            asset_revision: store.revision(),
            digest: self.digest,
        })
    }
}

fn publish_file(
    staged: &StagedFile,
    name: &str,
    occupied: &str,
) -> std::result::Result<(), CreateError> {
    staged.publish(name).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            failure("asset_exists", occupied)
        } else {
            failure("source_write_failed", error)
        }
    })
}

fn failure(code: &str, message: impl ToString) -> CreateError {
    (code.into(), message.to_string())
}

pub(super) fn prepare(
    store: &AssetStore,
    parent: &Path,
    name: &str,
    template: ScriptTemplate,
) -> std::result::Result<PreparedScriptStarter, CreateError> {
    let folder_error = || {
        failure(
            "invalid_arguments",
            "Choose an existing regular folder inside Assets.",
        )
    };
    let name =
        script_filename(name, template).map_err(|error| failure("invalid_arguments", error))?;
    // Hold the destination from admission through import so queued work cannot
    // redirect to a directory installed under the same name.
    let root = PublicationDirectory::open(store.root()).map_err(|_| folder_error())?;
    let project_identity = crate::platform::file_identity::Identity::from_file(root.as_file())
        .map_err(|_| folder_error())?
        .volume_and_file_id();
    let directory = AssetDirectory::open(root, parent, false).ok_or_else(folder_error)?;
    let source = format!("{}/{}", directory.source, name);
    AssetStore::project_source_limit(&source)
        .map_err(|error| failure("invalid_arguments", error))?;
    Ok(PreparedScriptStarter {
        directory,
        name,
        source,
        template,
        catalog: store.state_identity(),
        project_identity,
    })
}

pub(super) fn publish(
    store: &AssetStore,
    job: PreparedScriptStarter,
    active: impl Fn() -> bool,
    project_matches: impl FnOnce([u64; 3]) -> bool,
) -> std::result::Result<Published, CreateError> {
    let write_failed = |error: io::Error| failure("source_write_failed", error);
    let changed = || {
        failure(
            "stale_asset_revision",
            "The project or asset catalog changed. Inspect Assets again.",
        )
    };
    if !active() || !store.matches_identity(&job.catalog) || !project_matches(job.project_identity)
    {
        return Err(changed());
    }
    let PreparedScriptStarter {
        directory,
        name,
        source,
        template,
        ..
    } = job;
    let sidecar = format!("{name}.rotmeta");
    let file_occupied = "A file with that name already exists.";
    let sidecar_occupied = "That name already has an import sidecar.";

    let mut entropy = [0; 16];
    rot_support::platform::ipc::unpredictable_bytes(&mut entropy).map_err(write_failed)?;
    let nonce = u128::from_le_bytes(entropy);
    let id = format!("asset-{nonce:032x}");
    let metadata = format!("{{\n  \"id\": \"{id}\"\n}}\n").into_bytes();
    let stage = |kind| format!(".rot-script-starter-{nonce:032x}-{kind}");
    let mut source_file =
        StagedFile::write_bytes(&directory, &stage("source"), template.source().as_bytes())
            .map_err(write_failed)?;
    let mut sidecar_file =
        StagedFile::write_bytes(&directory, &stage("sidecar"), &metadata).map_err(write_failed)?;

    store
        .with_current_catalog(|| {
            let publish = || {
                if !active() {
                    return Err(changed());
                }
                if store.asset_info(&id).is_some() || store.model(&id).is_some() {
                    return Err(failure(
                        "source_write_failed",
                        "Couldn't allocate a fresh script ID. Try again.",
                    ));
                }
                if store
                    .infos()
                    .any(|info| info.source.eq_ignore_ascii_case(&source))
                {
                    return Err(failure(
                        "asset_exists",
                        "That name is already in the asset catalog.",
                    ));
                }
                if directory.occupied(&name).map_err(write_failed)? {
                    return Err(failure("asset_exists", file_occupied));
                }
                // The first successful rename reserves the exact new ID. If
                // the source cannot publish, only our held sidecar is deleted.
                publish_file(&sidecar_file, &sidecar, sidecar_occupied)?;
                if !active() {
                    return Err(changed());
                }
                publish_file(&source_file, &name, file_occupied)?;
                source_file.keep();
                sidecar_file.keep();
                Ok(Published {
                    source,
                    id,
                    template,
                    digest: source_digest(template.source()),
                    metadata,
                    _source_file: source_file,
                    _sidecar_file: sidecar_file,
                    _directory: directory,
                })
            };
            Ok(publish())
        })
        .map_err(|_| changed())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::project_assets::{ProjectAssets, Snapshot};
    use std::cell::Cell;
    use std::fs;
    use std::time::{Duration, Instant};

    fn project() -> tempfile::TempDir {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.path().join("Assets/Logic")).unwrap();
        project
    }

    fn plain(
        store: &AssetStore,
        name: &str,
    ) -> std::result::Result<PreparedScriptStarter, CreateError> {
        prepare(store, Path::new("Assets/Logic"), name, ScriptTemplate::Lua)
    }

    fn next_snapshot(worker: &ProjectAssets) -> Snapshot {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(update) = worker.take_update() {
                return update.unwrap();
            }
            assert!(Instant::now() < deadline, "No new Assets snapshot");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn imports_all_templates_and_distinguishes_graph_source_from_runtime_lua() {
        let project = project();
        let worker =
            ProjectAssets::start(project.path().into(), &eframe::egui::Context::default()).unwrap();
        let mut snapshot = next_snapshot(&worker);
        let stale = plain(&snapshot.store, "Stale").unwrap();
        for (name, template) in [
            ("Plain", ScriptTemplate::Lua),
            ("Walk.lua", ScriptTemplate::WalkController),
            ("Spin.vscript", ScriptTemplate::Visual),
        ] {
            let prepared = worker
                .prepare_script_starter(
                    &snapshot.store,
                    "Assets/Logic".into(),
                    name.into(),
                    template,
                )
                .unwrap();
            let imported = worker
                .create_script_starter(prepared)
                .unwrap()
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap();
            snapshot = next_snapshot(&worker);
            let source = format!("Assets/Logic/{}", script_filename(name, template).unwrap());
            assert_eq!(imported.source, source);
            assert_eq!(imported.asset_revision, snapshot.store.revision());
            assert_eq!(imported.digest, source_digest(template.source()));
            let (info, text) = snapshot.store.ready_script(&imported.id).unwrap();
            assert_eq!(info.source, source);
            assert_eq!(info.hash.as_deref(), Some(imported.digest.as_str()));
            assert_eq!(text.as_ref(), template.imported_text().as_ref());
            assert_eq!(
                fs::read(project.path().join(&source)).unwrap(),
                template.source().as_bytes()
            );
            if template == ScriptTemplate::Visual {
                assert_ne!(imported.digest, source_digest(text));
            }
            let metadata = fs::read(project.path().join(format!("{source}.rotmeta"))).unwrap();
            let metadata: serde_json::Value = serde_json::from_slice(&metadata).unwrap();
            assert_eq!(metadata["id"].as_str(), Some(imported.id.as_str()));
        }
        let refused = worker
            .create_script_starter(stale)
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap_err();
        assert_eq!(refused.0, "stale_asset_revision");
        assert!(!project.path().join("Assets/Logic/Stale.lua").exists());
        assert!(!project
            .path()
            .join("Assets/Logic/Stale.lua.rotmeta")
            .exists());
    }

    #[test]
    fn refuses_reserved_names_and_a_sidecar_that_arrives_after_preparation() {
        let project = project();
        let store = AssetStore::open(project.path()).unwrap();
        let folder = project.path().join("Assets/Logic");
        for name in ["NUL.lua", "Com¹.lua", "code.lua:stream", "foo..lua"] {
            assert_eq!(plain(&store, name).err().unwrap().0, "invalid_arguments");
        }
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        let prepared = plain(&store, "Orphan").unwrap();
        let sidecar = folder.join("Orphan.lua.rotmeta");
        let external = br#"{"id":"external-registration"}"#;
        fs::write(&sidecar, external).unwrap();
        let result = publish(&store, prepared, || true, |_| true);
        assert_eq!(result.err().unwrap().0, "asset_exists");
        assert_eq!(fs::read(sidecar).unwrap(), external);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(!folder.join("Orphan.lua").exists());
    }

    #[test]
    fn a_file_that_arrives_after_sidecar_reservation_rolls_back_only_owned_files() {
        let project = project();
        let store = AssetStore::open(project.path()).unwrap();
        let prepared = plain(&store, "Existing").unwrap();
        let folder = project.path().join("Assets/Logic");
        let sidecar = folder.join("Existing.lua.rotmeta");
        let source = folder.join("Existing.lua");
        let appeared = Cell::new(false);
        let result = publish(
            &store,
            prepared,
            || {
                if sidecar.exists() && !appeared.get() {
                    assert!(fs::rename(&sidecar, folder.join("Foreign.rotmeta")).is_err());
                    let staged = fs::read_dir(&folder)
                        .unwrap()
                        .map(|entry| entry.unwrap().path())
                        .find(|path| {
                            path.file_name()
                                .unwrap()
                                .to_string_lossy()
                                .starts_with(".rot-script-starter-")
                        })
                        .unwrap();
                    assert!(fs::rename(staged, folder.join("Foreign.lua")).is_err());
                    fs::write(&source, b"Original bytes").unwrap();
                    appeared.set(true);
                }
                true
            },
            |_| true,
        );
        assert!(appeared.get());
        assert_eq!(result.err().unwrap().0, "asset_exists");
        assert_eq!(fs::read(&source).unwrap(), b"Original bytes");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert!(!sidecar.exists());
    }

    #[test]
    fn pins_the_destination_before_admission_and_refuses_a_redirected_directory() {
        let project = project();
        let store = AssetStore::open(project.path()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        let assets = project.path().join("Assets");
        let logic = assets.join("Logic");
        let original = assets.join("Original Logic");
        let prepared = plain(&store, "No").unwrap();
        assert!(fs::rename(&logic, &original).is_err());
        drop(prepared);
        fs::rename(&logic, &original).unwrap();
        let result = std::process::Command::new("cmd")
            .current_dir(&assets)
            .args(["/D", "/C", "mklink", "/J", "Logic"])
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let result = plain(&store, "No");
        fs::remove_dir(&logic).unwrap();
        assert_eq!(result.err().unwrap().0, "invalid_arguments");
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&original).unwrap().count(), 0);
    }
}
