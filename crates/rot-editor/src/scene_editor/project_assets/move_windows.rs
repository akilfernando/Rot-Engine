//! Windows moves keep both actual folders pinned through the catalog refresh.
//! Check bytes using ordinary read handles. Only the short commit needs DELETE.
use super::{
    check_move_destination, movable_identity, verify_move_contents,
    windows_files::{valid_component, AssetDirectory, StagedFile},
    AnimationClipFile, AssetStatus, AssetStore, MaterialFile, PrefabFile,
};
use crate::{
    platform::file_identity::Identity,
    scene_editor::{component_workspace::project_uses_scan, project_startup::ProjectDirectory},
};
use rot_support::platform::{file_change_time, MoveFile, PublicationDirectory};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

pub(in crate::scene_editor) struct MoveRequest {
    pub(in crate::scene_editor) id: String,
    pub(in crate::scene_editor) source: PathBuf,
    pub(in crate::scene_editor) folder: PathBuf,
    pub(in crate::scene_editor) hash: String,
    pub(in crate::scene_editor) origin_id: [u64; 3],
    pub(in crate::scene_editor) destination_id: [u64; 3],
    pub(in crate::scene_editor) catalog: rot_assets::AssetStateIdentity,
}

enum Expected {
    Imports(Vec<(String, String)>),
    Model(String, String),
    Authored(String, String),
}

pub(super) struct MoveReceipt {
    original: String,
    destination: String,
    expected: Expected,
    // Ordinary readers can inspect both files during reconciliation. Keep
    // the two exact objects protected from writes until confirmation.
    _files: (MoveFile, MoveFile),
    _origin: AssetDirectory,
    _target: AssetDirectory,
}

impl MoveReceipt {
    pub(super) fn confirm(
        self,
        store: &AssetStore,
        prefabs: &[PrefabFile],
        materials: &[MaterialFile],
        clips: &[AnimationClipFile],
    ) -> Result<(), String> {
        let dest = &self.destination;
        let confirmed = match &self.expected {
            Expected::Imports(expected) => expected.iter().all(|(id, hash)| {
                store.asset_info(id).is_some_and(|info| {
                    &info.source == dest
                        && info.hash.as_ref() == Some(hash)
                        && info.status == AssetStatus::Ready
                })
            }),
            Expected::Model(id, hash) => store
                .model(id)
                .is_some_and(|m| &m.source == dest && &m.hash == hash),
            Expected::Authored(id, hash) => {
                let matches = |key: &str, source: &str, digest: &str| {
                    key == id && source == dest && digest == hash
                };
                prefabs.iter().any(|p| matches(&p.id, &p.source, &p.hash))
                    || materials.iter().any(|m| matches(&m.id, &m.source, &m.hash))
                    || clips.iter().any(|c| matches(&c.id, &c.source, &c.hash))
            }
        };
        if confirmed {
            return Ok(());
        }
        Err(format!(
            "Files moved from {} to {dest}, but Assets could not confirm all IDs and contents. Check the new location.",
            self.original
        ))
    }
}

fn changed() -> String {
    "The project, file or folder changed. Refresh Assets and choose the folder again.".into()
}

fn folder(
    store: &AssetStore,
    project_id: [u64; 3],
    path: &Path,
    expected: [u64; 3],
) -> Result<AssetDirectory, String> {
    let root = PublicationDirectory::open(store.root()).map_err(|_| changed())?;
    if Identity::from_file(root.as_file())
        .map_err(|_| changed())?
        .volume_and_file_id()
        != project_id
    {
        return Err(changed());
    }
    let held = AssetDirectory::open(root, path, false).ok_or_else(changed)?;
    if held.identity().map_err(|_| changed())? != expected
        || held.source != path.to_str().ok_or_else(changed)?.replace('\\', "/")
    {
        return Err(changed());
    }
    Ok(held)
}

#[derive(PartialEq)]
struct Stamp {
    id: [u64; 3],
    length: u64,
    change: i64,
}

impl Stamp {
    fn from_file(file: &File) -> io::Result<Self> {
        Ok(Self {
            id: Identity::from_file(file)?.volume_and_file_id(),
            length: file.metadata()?.len(),
            change: file_change_time(file)?,
        })
    }

    fn read(origin: &AssetDirectory, leaf: &str, limit: usize) -> Result<(File, Self), String> {
        let (file, change) = origin
            .held()
            .open_read(leaf)
            .map_err(|e| format!("Could not open {leaf}. {e}"))?;
        let stamp = Self::from_file(&file).map_err(|_| changed())?;
        if stamp.change != change {
            return Err(changed());
        }
        if stamp.length > limit as u64 {
            return Err(format!("{leaf} is too large to move."));
        }
        Ok((file, stamp))
    }
}

struct Pair<'a> {
    origin: &'a AssetDirectory,
    target: &'a AssetDirectory,
    leaf: &'a str,
    sidecar: String,
}

impl Pair<'_> {
    fn free_target(&self) -> Result<(), String> {
        for name in [self.leaf, &self.sidecar] {
            if self
                .target
                .occupied(name)
                .map_err(|e| format!("Check {name}. {e}"))?
            {
                return Err(format!(
                    "{}/{name} already exists. Choose another folder.",
                    self.target.source
                ));
            }
        }
        Ok(())
    }

    fn restore_settings(&self, bytes: &[u8]) -> io::Result<()> {
        // A failed rollback must not turn the unchanged source into an
        // unregistered file on the next scan. Never replace a late writer.
        let mut nonce = [0; 16];
        rot_support::platform::ipc::unpredictable_bytes(&mut nonce)?;
        let stage = format!(".rot-move-{:032x}", u128::from_le_bytes(nonce));
        let mut file = StagedFile::write_bytes(self.origin, &stage, bytes)?;
        file.publish(&self.sidecar)?;
        file.keep();
        Ok(())
    }

    fn commit(
        &self,
        source: Stamp,
        meta: Stamp,
        bytes: &[u8],
        active: impl Fn() -> bool,
    ) -> Result<(MoveFile, MoveFile), String> {
        let pin = |name: &str, stamp: Stamp| {
            let file = self
                .origin
                .held()
                .open_move(name)
                .map_err(|e| format!("Close any program using {name} and try again. {e}"))?;
            if Stamp::from_file(file.as_file()).map_err(|_| changed())? != stamp {
                return Err(changed());
            }
            Ok(file)
        };
        let input = pin(self.leaf, source)?;
        let settings = pin(&self.sidecar, meta)?;
        self.free_target()?;
        if !active() {
            return Err(changed());
        }
        // Never expose this ID beside a file we did not move. A late
        // destination writer can win either name, even while a different
        // writer is occupying our old name and preventing rollback.
        let mut nonce = [0; 16];
        rot_support::platform::ipc::unpredictable_bytes(&mut nonce).map_err(|e| e.to_string())?;
        let stage = rot_assets::project_move_recovery_name(u128::from_le_bytes(nonce));
        settings
            .stage_for_move(self.target.held(), &stage)
            .map_err(|e| format!("Could not move the settings. {e}"))?;
        let backup = format!("{}/{stage}", self.target.source);
        let failure = if !active() {
            "Move cancelled.".to_string()
        } else if let Err(error) = input.move_to(self.target.held()) {
            format!("Could not move the source. {error}")
        } else {
            let reason = if active() {
                match settings.move_to(self.target.held()) {
                    Ok(()) => return Ok((input, settings)),
                    Err(error) => format!("Could not publish the settings. {error}"),
                }
            } else {
                "Move cancelled.".into()
            };
            if let Err(error) = input.restore() {
                return Err(format!("{reason} The source remains in {}. Could not restore it. {error} Recover its settings from {backup}.", self.target.source));
            }
            reason
        };
        if let Err(rollback) = settings.restore() {
            // The input is still held at its original name and denies writes.
            let recovery = match self.restore_settings(bytes) {
                Ok(()) => "Restored a verified copy beside the original.".to_string(),
                Err(error) => format!("Check both settings files before continuing. {error}"),
            };
            return Err(format!(
                "{failure} Could not return {}. {rollback} {recovery} Original settings kept at {backup}.",
                self.sidecar,
            ));
        }
        Err(failure)
    }
}

impl MoveRequest {
    fn expected(&self, store: &AssetStore, source: &str) -> Result<Expected, String> {
        match movable_identity(store, &self.id, Path::new(source))? {
            None => Ok(Expected::Authored(self.id.clone(), self.hash.clone())),
            Some(hash) if hash != self.hash => Err(changed()),
            Some(hash) if store.model(&self.id).is_some() => {
                Ok(Expected::Model(self.id.clone(), hash))
            }
            Some(_) => {
                let mut imports = Vec::new();
                for info in store.infos().filter(|info| info.source == source) {
                    if info.status != AssetStatus::Ready || info.hash.as_ref() != Some(&self.hash) {
                        return Err("Refresh every import of this file before moving it.".into());
                    }
                    imports.push((info.id.clone(), self.hash.clone()));
                }
                if !imports.iter().any(|(id, _)| id == &self.id) {
                    return Err(changed());
                }
                Ok(Expected::Imports(imports))
            }
        }
    }

    pub(super) fn publish(
        &self,
        project: &ProjectDirectory,
        store: &AssetStore,
        active: impl Fn() -> bool,
    ) -> Result<MoveReceipt, String> {
        if !active()
            || !store.matches_identity(&self.catalog)
            || project.root() != store.root()
            || self.origin_id == self.destination_id
        {
            return Err(changed());
        }
        let project_id = project.conversation_identity()?;
        let origin = folder(
            store,
            project_id,
            self.source.parent().ok_or_else(changed)?,
            self.origin_id,
        )?;
        let target = folder(store, project_id, &self.folder, self.destination_id)?;
        let leaf = self
            .source
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| valid_component(s))
            .ok_or_else(changed)?;
        let original = format!("{}/{leaf}", origin.source);
        if original != self.source.to_str().ok_or_else(changed)?.replace('\\', "/") {
            return Err(changed());
        }
        let destination = format!("{}/{leaf}", target.source);
        let expected = self.expected(store, &original)?;
        let pair = Pair {
            origin: &origin,
            target: &target,
            leaf,
            sidecar: format!("{leaf}.rotmeta"),
        };
        let limit = AssetStore::project_source_limit(&destination).map_err(|e| e.to_string())?;
        pair.free_target()?;
        check_move_destination(store, &destination)?;
        let cancelled = || !active();
        let check =
            project_uses_scan::check_move(project, store, &original, &destination, &cancelled)?;
        let (input, source) = Stamp::read(&origin, leaf, limit)?;
        let (settings, meta) = Stamp::read(
            &origin,
            &pair.sidecar,
            rot_assets::MAX_PROJECT_SIDECAR_BYTES,
        )?;
        let mut bytes = Vec::new();
        settings
            .take(meta.length + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != meta.length {
            return Err(changed());
        }
        store
            .verify_move_sidecar(&self.id, &original, &bytes)
            .map_err(|e| e.to_string())?;
        verify_move_contents(
            input,
            &original,
            source.length,
            Some(&self.hash),
            matches!(expected, Expected::Model(..)),
        )?;

        // This order matches project-settings edits. Both read handles are
        // closed and the final scan releases its readers before open_move.
        let files = project.with_move_lock(|| {
            store
                .with_current_catalog(|| {
                    let fail = rot_assets::AssetError;
                    check.verify(&cancelled).map_err(fail)?;
                    pair.commit(source, meta, &bytes, &active).map_err(|error| {
                        fail(format!(
                            "Move from {original} to {destination} failed. {error}"
                        ))
                    })
                })
                .map_err(|error| error.to_string())
        })?;
        Ok(MoveReceipt {
            original,
            destination,
            expected,
            _files: files,
            _origin: origin,
            _target: target,
        })
    }
}

#[cfg(test)]
#[test]
fn move_to_folder_detects_replaced_files_between_read_and_pin() {
    use std::fs;
    for replace_meta in [false, true] {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().canonicalize().unwrap();
        let root = path.as_path();
        fs::create_dir_all(root.join("Assets/Lights")).unwrap();
        let directory = |path: &str| {
            AssetDirectory::open(
                PublicationDirectory::open(root).unwrap(),
                Path::new(path),
                false,
            )
            .unwrap()
        };
        let origin = directory("Assets");
        let target = directory("Assets/Lights");
        let pair = Pair {
            origin: &origin,
            target: &target,
            leaf: "Lantern.prefab",
            sidecar: "Lantern.prefab.rotmeta".into(),
        };
        let bytes = br#"{"id":"lantern"}"#;
        fs::write(root.join("Assets").join(pair.leaf), b"Lantern").unwrap();
        fs::write(root.join("Assets").join(&pair.sidecar), bytes).unwrap();
        let (_, source) = Stamp::read(&origin, pair.leaf, 100).unwrap();
        let (_, settings) = Stamp::read(&origin, &pair.sidecar, 100).unwrap();
        let replace = if replace_meta {
            &pair.sidecar
        } else {
            pair.leaf
        };
        let path = root.join("Assets").join(replace);
        fs::rename(&path, root.join("previous")).unwrap();
        fs::copy(root.join("previous"), &path).unwrap();
        let error = pair.commit(source, settings, bytes, || true).err().unwrap();
        assert_eq!(error, changed());
        assert!(fs::read_dir(root.join("Assets/Lights"))
            .unwrap()
            .next()
            .is_none());
        assert_eq!(
            fs::read(root.join("previous")).unwrap(),
            fs::read(path).unwrap()
        );
    }
}
