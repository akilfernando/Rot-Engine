//! Publish typed material files under the same project checks as other new assets.

use super::windows_files::{AssetDirectory, StagedFile};
use super::{material_filename, numbered_import_names};
use crate::platform::file_identity::Identity;
use rot_assets::{
    verify_project_material_sidecar, AssetStateIdentity, AssetStore, MaterialFile,
    MATERIAL_EXTENSION, MAX_PROJECT_SIDECAR_BYTES,
};
use rot_scene::{MaterialLibrary, ResolvedMaterial, MAX_MATERIAL_INSTANCE_DEPTH};
use rot_support::platform::PublicationDirectory;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(in crate::scene_editor) struct MaterialRequest {
    pub parent: PathBuf,
    pub name: String,
    pub id: String,
    pub bytes: Vec<u8>,
    pub numbered: bool,
    pub create_assets: bool,
    /// The snapshots of every ancestor, nearest first.
    pub ancestors: Vec<MaterialFile>,
}

/// A snapshot of the selected destination. The worker opens and checks it
/// before it may create anything, even if notification delivery is late.
pub(in crate::scene_editor) struct MaterialSubmission {
    pub request: MaterialRequest,
    pub catalog: AssetStateIdentity,
    pub project: crate::scene_editor::project_startup::ProjectDirectory,
    pub folder_id: Option<[u64; 3]>,
}

struct PreparedMaterial {
    target: Destination,
    filename: String,
    id: String,
    bytes: Arc<[u8]>,
    metadata: Arc<[u8]>,
    ancestors: Vec<PinnedMaterial>,
    numbered: bool,
    catalog: AssetStateIdentity,
    project_identity: [u64; 3],
}

enum Destination {
    Existing(AssetDirectory),
    MissingAssets(PublicationDirectory),
}

struct PinnedMaterial {
    file: MaterialFile,
    source: File,
    sidecar: File,
    directory: AssetDirectory,
}

type CreateError = (String, String);
pub(in crate::scene_editor) type Result = std::result::Result<ConfirmedMaterial, CreateError>;
type Checked<T> = std::result::Result<T, CreateError>;

fn failure(code: &str, message: impl ToString) -> CreateError {
    (code.into(), message.to_string())
}

fn changed() -> CreateError {
    failure(
        "stale_asset_revision",
        "The project or asset catalog changed. Inspect Assets again.",
    )
}

fn stale_parent() -> CreateError {
    failure(
        "material_unavailable",
        "The parent material or its sidecar changed. Reload Assets and choose the parent again.",
    )
}

fn write_failed(error: io::Error) -> CreateError {
    failure("source_write_failed", error)
}

impl PinnedMaterial {
    fn open(root: &Path, file: MaterialFile) -> Checked<Self> {
        let (folder, name) = file.source.rsplit_once('/').ok_or_else(stale_parent)?;
        if !name.ends_with(MATERIAL_EXTENSION) || file.source.contains('\\') {
            return Err(stale_parent());
        }
        let limit = AssetStore::project_source_limit(&file.source).map_err(|_| stale_parent())?;
        let held = PublicationDirectory::open(root).map_err(|_| stale_parent())?;
        let directory =
            AssetDirectory::open(held, Path::new(folder), false).ok_or_else(stale_parent)?;
        if directory.source != folder || file.bytes.len() > limit {
            return Err(stale_parent());
        }
        let source = directory.pin_file(name).map_err(|_| stale_parent())?;
        let sidecar = directory
            .pin_file(&format!("{name}.rotmeta"))
            .map_err(|_| stale_parent())?;
        Ok(Self {
            file,
            source,
            sidecar,
            directory,
        })
    }

    fn verified_file(&self) -> Checked<MaterialFile> {
        let expected = &self.file;
        let bytes = read_pinned(&self.source, expected.bytes.len()).map_err(|_| stale_parent())?;
        let metadata =
            read_pinned(&self.sidecar, MAX_PROJECT_SIDECAR_BYTES).map_err(|_| stale_parent())?;
        let actual =
            MaterialFile::from_bytes(expected.id.clone(), expected.source.clone(), bytes.into());
        if !same_file(&actual, expected) {
            return Err(stale_parent());
        }
        verify_project_material_sidecar(&actual.id, &metadata).map_err(|_| stale_parent())?;
        Ok(actual)
    }
}

fn read_pinned(mut file: &File, limit: usize) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "File is too large.",
        ));
    }
    Ok(bytes)
}

fn same_file(first: &MaterialFile, second: &MaterialFile) -> bool {
    first == second && first.bytes == second.bytes
}

fn prepare(store: &AssetStore, request: MaterialRequest) -> Checked<PreparedMaterial> {
    let MaterialRequest {
        parent,
        name,
        id,
        bytes,
        numbered,
        create_assets,
        ancestors,
    } = request;
    let bad_folder = || {
        failure(
            "invalid_arguments",
            "Choose an existing regular folder inside Assets.",
        )
    };
    let filename = material_filename(&name).map_err(|error| failure("invalid_arguments", error))?;
    let mut metadata = serde_json::to_vec_pretty(&serde_json::json!({ "id": id }))
        .map_err(|error| failure("invalid_arguments", error))?;
    metadata.push(b'\n');
    verify_project_material_sidecar(&id, &metadata)
        .map_err(|error| failure("invalid_arguments", error))?;
    if ancestors.len() > MAX_MATERIAL_INSTANCE_DEPTH {
        return Err(failure(
            "material_unavailable",
            "This instance would have too many material ancestors.",
        ));
    }

    let root = PublicationDirectory::open(store.root()).map_err(|_| bad_folder())?;
    let project_identity = Identity::from_file(root.as_file())
        .map_err(|_| bad_folder())?
        .volume_and_file_id();
    let allow_root =
        create_assets && numbered && ancestors.is_empty() && parent == Path::new("Assets");
    let target = if allow_root && !root.occupied("Assets").map_err(write_failed)? {
        Destination::MissingAssets(root)
    } else {
        Destination::Existing(AssetDirectory::open(root, &parent, false).ok_or_else(bad_folder)?)
    };
    let folder = match &target {
        Destination::Existing(directory) => directory.source.as_str(),
        Destination::MissingAssets(_) => "Assets",
    };
    let source = format!("{folder}/{filename}");
    let limit = AssetStore::project_source_limit(&source)
        .map_err(|error| failure("invalid_arguments", error))?;
    if bytes.len() > limit {
        return Err(failure(
            "invalid_arguments",
            "Material source is too large.",
        ));
    }
    let ancestors: Vec<_> = ancestors
        .into_iter()
        .map(|file| PinnedMaterial::open(store.root(), file))
        .collect::<Checked<_>>()?;
    if ancestors
        .first()
        .is_some_and(|parent| parent.directory.source != folder)
    {
        return Err(bad_folder());
    }

    Ok(PreparedMaterial {
        target,
        filename,
        id,
        bytes: bytes.into(),
        metadata: metadata.into(),
        ancestors,
        numbered,
        catalog: store.state_identity(),
        project_identity,
    })
}

struct MaterialStage {
    file: StagedFile,
    staging_name: String,
    expected: Arc<[u8]>,
    verify_before_removal: bool,
}

impl MaterialStage {
    fn new(directory: &AssetDirectory, stage: &str, expected: Arc<[u8]>) -> io::Result<Self> {
        Ok(Self {
            file: StagedFile::write_bytes(directory, stage, &expected)?,
            staging_name: stage.to_string(),
            expected,
            verify_before_removal: false,
        })
    }

    fn publish(&mut self, name: &str) -> Checked<()> {
        self.file.publish(name).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                name_exists()
            } else {
                write_failed(error)
            }
        })?;
        self.verify_before_removal = true;
        Ok(())
    }

    fn unchanged(&self) -> bool {
        read_pinned(self.file.as_file(), self.expected.len())
            .is_ok_and(|bytes| bytes.as_slice() == self.expected.as_ref())
    }

    fn keep(&mut self) {
        self.verify_before_removal = false;
        self.file.keep();
    }
}

impl Drop for MaterialStage {
    fn drop(&mut self) {
        // A staged file denies competing writes and deletion until we finish.
        // Verify its bytes too before removing a published entry by its handle.
        if self.verify_before_removal {
            if !self.unchanged() {
                self.file.keep();
                return;
            }
            // Readers can delay deletion until their last handle closes.
            // Free the public name first, without replacing a new occupant
            // at the private name. StagedFile still deletes by held handle.
            let _ = self.file.publish(&self.staging_name);
        }
    }
}

pub(super) struct Published {
    pub(super) file: MaterialFile,
    source: MaterialStage,
    sidecar: MaterialStage,
    directory: AssetDirectory,
    parents: Vec<PinnedMaterial>,
    resolved: ResolvedMaterial,
}

/// Keep the confirmed files and their ancestry pinned until the editor adopts
/// the corresponding catalog snapshot and completes the caller's operation.
pub(in crate::scene_editor) struct ConfirmedMaterial {
    pub file: MaterialFile,
    source: MaterialStage,
    sidecar: MaterialStage,
    directory: AssetDirectory,
    _parents: Vec<PinnedMaterial>,
}

impl ConfirmedMaterial {
    /// Only disarm rollback once the editor accepts this exact catalog row
    /// and document, plus any scene edit needed by Promote.
    pub(in crate::scene_editor) fn accept(&mut self) {
        self.source.keep();
        self.sidecar.keep();
        self.directory.keep_created();
    }
}

fn name_exists() -> CreateError {
    failure(
        "asset_exists",
        "A file or sidecar with that name already exists.",
    )
}

fn verify_registrations(
    store: &AssetStore,
    id: &str,
    source: Option<&str>,
    parents: &[PinnedMaterial],
) -> Checked<()> {
    let expected: Vec<_> = std::iter::once((id, source))
        .chain(
            parents
                .iter()
                .map(|parent| (parent.file.id.as_str(), Some(parent.file.source.as_str()))),
        )
        .collect();
    let conflicts = store
        .conflicting_material_ids(&expected)
        .map_err(|error| failure("source_write_failed", error))?;
    if conflicts.contains(id) {
        return Err(failure(
            "material_exists",
            format!("Choose a new material ID. {id} is in use."),
        ));
    }
    if !conflicts.is_empty() {
        return Err(stale_parent());
    }
    Ok(())
}

fn resolve(file: &MaterialFile, ancestors: &[MaterialFile]) -> Checked<ResolvedMaterial> {
    let mut library = MaterialLibrary::default();
    for row in std::iter::once(file).chain(ancestors) {
        library.insert(&row.id, &row.source, &row.bytes, Some(&row.hash));
    }
    let resolved = library
        .resolve(&file.id)
        .map_err(|error| failure("material_unavailable", error))?;
    if !resolved
        .ancestors
        .iter()
        .eq(ancestors.iter().map(|row| &row.id))
    {
        return Err(stale_parent());
    }
    Ok(resolved)
}

pub(super) fn publish_submission(
    store: &AssetStore,
    job: MaterialSubmission,
    active: impl Fn() -> bool,
    matches_project: impl FnOnce([u64; 3]) -> bool,
) -> Checked<Published> {
    if !active() || !store.matches_identity(&job.catalog) || store.root() != job.project.root() {
        return Err(changed());
    }
    let project = job.project.conversation_identity().map_err(|_| changed())?;
    let prepared = prepare(store, job.request)?;
    let current = match &prepared.target {
        Destination::Existing(folder) => Some(folder.identity().map_err(|_| changed())?),
        Destination::MissingAssets(_) => None,
    };
    if prepared.project_identity != project || current != job.folder_id {
        return Err(changed());
    }
    publish(store, prepared, active, matches_project)
}

fn publish(
    store: &AssetStore,
    job: PreparedMaterial,
    active: impl Fn() -> bool,
    project_matches: impl FnOnce([u64; 3]) -> bool,
) -> Checked<Published> {
    if !active() || !store.matches_identity(&job.catalog) || !project_matches(job.project_identity)
    {
        return Err(changed());
    }
    if job.ancestors.iter().any(|parent| parent.file.id == job.id) {
        return Err(failure(
            "material_exists",
            "This material ID already belongs to a parent.",
        ));
    }
    let ancestors = job
        .ancestors
        .iter()
        .map(PinnedMaterial::verified_file)
        .collect::<Checked<Vec<_>>>()?;
    let mut file = MaterialFile::from_bytes(job.id, job.filename.clone(), job.bytes);
    let resolved = resolve(&file, &ancestors)?;
    let mut entropy = [0; 16];
    rot_support::platform::ipc::unpredictable_bytes(&mut entropy).map_err(write_failed)?;
    let nonce = u128::from_le_bytes(entropy);
    let stage = |kind| format!(".rot-material-{nonce:032x}-{kind}");

    store
        .with_current_catalog(|| {
            let write = || {
                if !active() {
                    return Err(changed());
                }
                verify_registrations(store, &file.id, None, &job.ancestors)?;
                let directory = match job.target {
                    Destination::Existing(directory) => directory,
                    Destination::MissingAssets(root) => AssetDirectory::create_assets(&root)
                        .map_err(|error| {
                            if error.kind() == io::ErrorKind::AlreadyExists {
                                changed()
                            } else {
                                write_failed(error)
                            }
                        })?,
                };
                let candidates =
                    numbered_import_names(&job.filename).expect("validated material filename");
                let limit = if job.numbered { 10_000 } else { 1 };
                let (name, sidecar_name) = choose_name(store, &directory, candidates.take(limit))?;
                file.source = format!("{}/{name}", directory.source);
                let mut source =
                    MaterialStage::new(&directory, &stage("source"), file.bytes.clone())
                        .map_err(write_failed)?;
                let mut sidecar = MaterialStage::new(&directory, &stage("sidecar"), job.metadata)
                    .map_err(write_failed)?;

                if !active() {
                    return Err(changed());
                }
                if directory.occupied(&name).map_err(write_failed)?
                    || directory.occupied(&sidecar_name).map_err(write_failed)?
                {
                    return Err(name_exists());
                }
                sidecar.publish(&sidecar_name)?;
                if !active() {
                    return Err(changed());
                }
                source.publish(&name)?;
                Ok(Published {
                    file,
                    source,
                    sidecar,
                    directory,
                    parents: job.ancestors,
                    resolved,
                })
            };
            Ok(write())
        })
        .map_err(|_| changed())?
}

fn choose_name(
    store: &AssetStore,
    directory: &AssetDirectory,
    candidates: impl Iterator<Item = String>,
) -> Checked<(String, String)> {
    for name in candidates {
        let sidecar = format!("{name}.rotmeta");
        let source = format!("{}/{name}", directory.source);
        AssetStore::project_source_limit(&source)
            .map_err(|error| failure("invalid_arguments", error))?;
        if !directory.occupied(&name).map_err(write_failed)?
            && !directory.occupied(&sidecar).map_err(write_failed)?
            && !store
                .infos()
                .any(|info| info.source.eq_ignore_ascii_case(&source))
            && !store
                .models()
                .any(|model| model.source.eq_ignore_ascii_case(&source))
        {
            return Ok((name, sidecar));
        }
    }
    Err(name_exists())
}

impl Published {
    pub(super) fn confirm(
        self,
        store: &AssetStore,
        materials: &[MaterialFile],
        active: impl Fn() -> bool,
    ) -> Result {
        let fail = || {
            failure(
                "source_import_failed",
                format!(
                    "Assets could not confirm the new material {}.",
                    self.file.source
                ),
            )
        };
        let file = store
            .with_current_catalog(|| {
                let confirm = || {
                    if !active() {
                        return Err(changed());
                    }
                    verify_registrations(
                        store,
                        &self.file.id,
                        Some(&self.file.source),
                        &self.parents,
                    )?;
                    let row = materials
                        .iter()
                        .find(|row| same_file(row, &self.file))
                        .ok_or_else(fail)?;
                    let parents = self
                        .parents
                        .iter()
                        .map(|parent| {
                            let file = parent.verified_file()?;
                            materials
                                .iter()
                                .find(|row| same_file(row, &file))
                                .cloned()
                                .ok_or_else(stale_parent)
                        })
                        .collect::<Checked<Vec<_>>>()?;
                    if resolve(row, &parents)? != self.resolved
                        || !self.source.unchanged()
                        || !self.sidecar.unchanged()
                    {
                        return Err(fail());
                    }
                    if !active() {
                        return Err(changed());
                    }
                    Ok(row.clone())
                };
                Ok(confirm())
            })
            .map_err(|_| changed())??;
        Ok(ConfirmedMaterial {
            file,
            source: self.source,
            sidecar: self.sidecar,
            directory: self.directory,
            _parents: self.parents,
        })
    }
}

#[cfg(test)]
mod tests;
