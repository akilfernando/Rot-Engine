//! Bounded, staged asset mutations. Hosts own worker scheduling and publication authorization.
use super::*;
use std::time::SystemTime;

/// Opaque identity for the complete accepted in-memory state, including diagnostics.
/// Equality is pointer identity, not catalog revision or payload comparison.
#[derive(Clone, Debug)]
pub struct AssetStateIdentity(Arc<()>);
impl AssetStateIdentity {
    pub(super) fn new() -> Self {
        Self(Arc::new(()))
    }
}
impl PartialEq for AssetStateIdentity {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for AssetStateIdentity {}

#[derive(Clone, Debug)]
pub enum AssetMutation {
    Import {
        id: String,
        source: String,
    },
    ImportMesh {
        id: String,
        source: String,
        normal_policy: MeshNormalPolicy,
        import_scale: Option<ImportScale>,
    },
    ImportTexture {
        id: String,
        source: String,
        role: TextureRole,
        settings: TextureImportSettings,
    },
    ImportSound {
        id: String,
        source: String,
        settings: SoundImportSettings,
    },
    SetSoundSettings {
        id: String,
        settings: SoundImportSettings,
    },
    /// Re-import one OBJ mesh with a new Import Scale.
    SetImportScale {
        id: String,
        scale: Option<ImportScale>,
    },
    /// Re-import one texture with new Max Size, Filter or Edges.
    SetTextureSettings {
        id: String,
        settings: TextureImportSettings,
    },
    Refresh {
        id: String,
    },
    ImportGlb {
        id: String,
        source: String,
    },
    RefreshGlb {
        id: String,
    },
    Rename {
        id: String,
        source: String,
    },
}
impl AssetMutation {
    fn id(&self) -> &str {
        match self {
            Self::Import { id, .. }
            | Self::ImportMesh { id, .. }
            | Self::ImportTexture { id, .. }
            | Self::ImportSound { id, .. }
            | Self::SetSoundSettings { id, .. }
            | Self::SetTextureSettings { id, .. }
            | Self::SetImportScale { id, .. }
            | Self::Refresh { id }
            | Self::ImportGlb { id, .. }
            | Self::RefreshGlb { id }
            | Self::Rename { id, .. } => id,
        }
    }
    fn is_refresh(&self) -> bool {
        matches!(self, Self::Refresh { .. })
    }
}

/// Filesystem-free captured authority and shallow immutable payload ownership.
/// Move this value to the asset worker before calling prepare.
#[derive(Debug)]
pub struct AssetRequest {
    pub(super) store: AssetStore,
    pub(super) mutation: AssetMutation,
    /// The sidecar entry import rules chose, written with the import.
    pub(super) chosen: Option<super::project_files::Metadata>,
    origin: AssetStateIdentity,
}

/// Worker-retained candidate. No source/cache/catalog publication has happened.
/// A host must revalidate its document/draft/deadline authority before publish.
#[derive(Debug)]
pub struct PreparedAsset {
    store: AssetStore,
    mutation: AssetMutation,
    chosen: Option<super::project_files::Metadata>,
    origin: AssetStateIdentity,
    preparation: Result<Plan, PreparedFailure>,
}

/// Worker completion, including failed Refresh diagnostics. Returning this from
/// rejected adoption keeps candidate/old payload destruction under caller control.
#[derive(Debug)]
pub struct AssetCompletion {
    // Allocated on the worker. The small envelope moves cheaply through channels
    // and rejected Result values while retaining ownership of every payload.
    inner: Box<CompletedAsset>,
}
#[derive(Debug)]
struct CompletedAsset {
    store: AssetStore,
    origin: AssetStateIdentity,
    result: Result<AssetOutcome, AssetError>,
    catalog_published: bool,
}
impl AssetCompletion {
    pub fn state_identity(&self) -> &AssetStateIdentity {
        &self.inner.origin
    }
    pub fn result(&self) -> Result<&AssetOutcome, &AssetError> {
        self.inner.result.as_ref()
    }
    /// A committed catalog cannot be rolled back by rejecting UI adoption.
    pub fn catalog_published(&self) -> bool {
        self.inner.catalog_published
    }
}

/// The accepted identity is distinct from its renderer resources.
#[derive(Debug)]
pub enum AssetOutcome {
    Asset(AssetInfo),
    Model(Box<ModelInfo>),
}

impl AssetOutcome {
    pub fn as_asset(&self) -> Option<&AssetInfo> {
        match self {
            Self::Asset(info) => Some(info),
            Self::Model(_) => None,
        }
    }
}

#[derive(Debug)]
pub struct AssetAdoption {
    pub result: Result<AssetOutcome, AssetError>,
    /// Send this store back to a worker for destruction; do not drop it on the UI thread.
    pub retired: AssetStore,
}

#[derive(Debug)]
enum Snapshot {
    Mesh(Arc<Mesh>),
    Texture(Arc<Texture>),
    Sound(Arc<ResolvedSound>),
    Script(Arc<str>),
}
#[derive(Debug)]
enum StagedCache {
    Bytes(Vec<u8>),
    Texture { max_size: Option<u32> },
    Sound { reuse_cache: bool },
}

impl Snapshot {
    fn stage_cache(
        &self,
        hash: &str,
        policy: Option<MeshNormalPolicy>,
        texture_settings: TextureImportSettings,
        source: Vec<u8>,
    ) -> Result<StagedCache, AssetError> {
        match self {
            Self::Mesh(mesh) => {
                encode_mesh_cache(hash, mesh, policy.expect("validated mesh policy"))
                    .map(StagedCache::Bytes)
            }
            Self::Texture(_) => Ok(StagedCache::Texture {
                max_size: texture_settings.max_size,
            }),
            Self::Sound(_) => Ok(StagedCache::Sound { reuse_cache: false }),
            Self::Script(_) => Ok(StagedCache::Bytes(source)),
        }
    }
}
#[derive(Debug)]
pub(super) struct PreparedRegistry {
    pub(super) registry: Registry,
    pub(super) bytes: Vec<u8>,
}
#[derive(Debug)]
enum Plan {
    Content {
        kind: AssetKind,
        mesh_normal_policy: Option<MeshNormalPolicy>,
        source: String,
        hash: String,
        snapshot: Snapshot,
        cache: StagedCache,
        registry: Option<PreparedRegistry>,
    },
    Model(Box<glb_catalog::PreparedModel>),
    Rename {
        old_source: String,
        new_source: String,
        witness: RenameWitness,
        registry: Option<PreparedRegistry>,
    },
}
#[derive(Debug)]
struct PreparedFailure {
    error: AssetError,
    witness: Option<SourceWitness>,
    refresh_diagnostic: bool,
}
#[derive(Debug)]
enum SourceWitness {
    Hash {
        source: String,
        kind: AssetKind,
        hash: String,
    },
    ReadFailed {
        source: String,
        kind: AssetKind,
    },
}

// Rename does not accept content and historically permits corrupt/oversized
// sources. Recheck file identity without adding a decode or bounded-content rule.
#[derive(Debug, PartialEq, Eq)]
struct RenameWitness {
    len: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    file: bool,
    directory: bool,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}
impl RenameWitness {
    fn read(path: &Path) -> Result<Self, AssetError> {
        let meta = fs::metadata(path)?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            created: meta.created().ok(),
            file: meta.is_file(),
            directory: meta.is_dir(),
            #[cfg(unix)]
            dev: meta.dev(),
            #[cfg(unix)]
            ino: meta.ino(),
        })
    }
}

impl AssetStore {
    pub fn state_identity(&self) -> AssetStateIdentity {
        self.identity.clone()
    }
    pub fn matches_identity(&self, identity: &AssetStateIdentity) -> bool {
        self.identity == *identity
    }

    /// Worker-only: check the exact accepted catalog baseline and retain its
    /// advisory lock through an external publication action. The callback must
    /// not reenter asset mutation/open for this root. This coordinates cooperating
    /// catalog writers, not noncooperating filesystem edits or a scene transaction.
    pub fn with_current_catalog<T>(
        &self,
        action: impl FnOnce() -> Result<T, AssetError>,
    ) -> Result<T, AssetError> {
        let _lock = self.guard(self.revision())?;
        action()
    }

    /// Capture bounded metadata and Arc handles only: no reads, locks, hashes,
    /// cache work or pixel equality. Hosts allow at most one outstanding request.
    pub fn request_at(
        &self,
        expected: u64,
        mutation: AssetMutation,
    ) -> Result<AssetRequest, AssetError> {
        if expected != self.revision() {
            return Err(revision_conflict(expected, self.revision()));
        }
        validate_mutation(self, &mutation)?;
        Ok(AssetRequest {
            store: self.shallow_snapshot(),
            mutation,
            chosen: None,
            origin: self.identity.clone(),
        })
    }
    pub(super) fn shallow_snapshot(&self) -> Self {
        Self {
            root: self.root.clone(),
            registry: self.registry.clone(),
            baseline: self.baseline.clone(),
            meshes: self.meshes.clone(),
            textures: self.textures.clone(),
            sounds: self.sounds.clone(),
            scripts: self.scripts.clone(),
            clips: self.clips.clone(),
            infos: self.infos.clone(),
            identity: self.identity.clone(),
        }
    }

    /// Metadata-identity check plus ownership moves only. No payload comparison,
    /// source I/O or large-buffer destruction occurs here. The host must reserve
    /// publication authority until it acknowledges even a failed completion.
    pub fn adopt(&mut self, completion: AssetCompletion) -> Result<AssetAdoption, AssetCompletion> {
        if !self.matches_identity(completion.state_identity()) {
            return Err(completion);
        }
        let CompletedAsset { store, result, .. } = *completion.inner;
        let retired = std::mem::replace(self, store);
        Ok(AssetAdoption { result, retired })
    }

    /// Synchronous convenience path for CLI/non-UI callers. All work and retired
    /// resource destruction run on the calling thread; editors use staged methods.
    pub(super) fn apply_sync(
        &mut self,
        expected: u64,
        mutation: AssetMutation,
    ) -> Result<AssetOutcome, AssetError> {
        let completion = self.request_at(expected, mutation)?.prepare().publish();
        match self.adopt(completion) {
            Ok(AssetAdoption { result, retired }) => {
                drop(retired);
                result
            }
            // Exclusive &mut ownership makes this unreachable without an internal
            // identity bug. Preserve a clear error rather than silently retrying.
            Err(completion) => {
                let committed = completion.catalog_published();
                Err(error(format!("asset completion identity changed during synchronous mutation (catalog_published={committed}); inspect before retrying")))
            }
        }
    }
    fn apply_asset_sync(
        &mut self,
        expected: u64,
        mutation: AssetMutation,
    ) -> Result<AssetInfo, AssetError> {
        match self.apply_sync(expected, mutation)? {
            AssetOutcome::Asset(info) => Ok(info),
            AssetOutcome::Model(_) => Err(error("expected an OBJ or PNG asset outcome")),
        }
    }
    pub fn import(&mut self, id: &str, source: &str) -> Result<AssetInfo, AssetError> {
        self.import_at(self.revision(), id, source)
    }
    pub fn import_at(
        &mut self,
        expected: u64,
        id: &str,
        source: &str,
    ) -> Result<AssetInfo, AssetError> {
        self.apply_asset_sync(
            expected,
            AssetMutation::Import {
                id: id.into(),
                source: source.into(),
            },
        )
    }
    /// Import a distinct immutable mesh interpretation. Existing import() stays flat.
    pub fn import_mesh(
        &mut self,
        id: &str,
        source: &str,
        normal_policy: MeshNormalPolicy,
    ) -> Result<AssetInfo, AssetError> {
        self.import_mesh_at(self.revision(), id, source, normal_policy)
    }
    pub fn import_mesh_at(
        &mut self,
        expected: u64,
        id: &str,
        source: &str,
        normal_policy: MeshNormalPolicy,
    ) -> Result<AssetInfo, AssetError> {
        self.apply_asset_sync(
            expected,
            AssetMutation::ImportMesh {
                id: id.into(),
                source: source.into(),
                normal_policy,
                import_scale: None,
            },
        )
    }
    /// Import an immutable PNG interpretation. Existing import() remains BaseColor.
    pub fn import_texture(
        &mut self,
        id: &str,
        source: &str,
        role: TextureRole,
    ) -> Result<AssetInfo, AssetError> {
        self.import_texture_at(self.revision(), id, source, role)
    }
    pub fn import_texture_at(
        &mut self,
        expected: u64,
        id: &str,
        source: &str,
        role: TextureRole,
    ) -> Result<AssetInfo, AssetError> {
        self.apply_asset_sync(
            expected,
            AssetMutation::ImportTexture {
                id: id.into(),
                source: source.into(),
                role,
                settings: TextureImportSettings::default(),
            },
        )
    }
    pub fn refresh(&mut self, id: &str) -> Result<AssetInfo, AssetError> {
        self.refresh_at(self.revision(), id)
    }
    pub fn refresh_at(&mut self, expected: u64, id: &str) -> Result<AssetInfo, AssetError> {
        self.apply_asset_sync(expected, AssetMutation::Refresh { id: id.into() })
    }
    pub fn rename(&mut self, id: &str, source: &str) -> Result<AssetInfo, AssetError> {
        self.rename_at(self.revision(), id, source)
    }
    pub fn rename_at(
        &mut self,
        expected: u64,
        id: &str,
        source: &str,
    ) -> Result<AssetInfo, AssetError> {
        self.apply_asset_sync(
            expected,
            AssetMutation::Rename {
                id: id.into(),
                source: source.into(),
            },
        )
    }
    fn update_info(&mut self, info: AssetInfo) {
        if self.infos.get(&info.id).map(Arc::as_ref) != Some(&info) {
            self.identity = AssetStateIdentity::new();
            self.infos.insert(info.id.clone(), Arc::new(info));
        }
    }
    fn refresh_failure(&mut self, id: &str, status: AssetStatus, failure: &AssetError) {
        self.update_info(self.info(id, status, Some(failure.to_string())));
    }
    fn install_snapshot(&mut self, id: &str, snapshot: Snapshot) {
        let changed = match snapshot {
            Snapshot::Mesh(mesh) => {
                let changed = self
                    .meshes
                    .get(id)
                    .is_none_or(|old| !Arc::ptr_eq(old, &mesh));
                if changed {
                    self.meshes.insert(id.into(), mesh);
                }
                changed
            }
            Snapshot::Texture(texture) => {
                let changed = self
                    .textures
                    .get(id)
                    .is_none_or(|old| !Arc::ptr_eq(old, &texture));
                if changed {
                    self.textures.insert(id.into(), texture);
                }
                changed
            }
            Snapshot::Script(text) => {
                let changed = self
                    .scripts
                    .get(id)
                    .is_none_or(|old| !Arc::ptr_eq(old, &text));
                if changed {
                    self.scripts.insert(id.into(), text);
                }
                changed
            }
            Snapshot::Sound(sound) => {
                let changed = self
                    .sounds
                    .get(id)
                    .is_none_or(|old| !Arc::ptr_eq(old, &sound));
                if changed {
                    self.sounds.insert(id.into(), sound);
                }
                changed
            }
        };
        if changed {
            self.identity = AssetStateIdentity::new();
        }
    }
    pub(super) fn install_registry(&mut self, prepared: PreparedRegistry) {
        self.registry = prepared.registry;
        self.baseline = Some(prepared.bytes);
        self.identity = AssetStateIdentity::new();
    }
}
fn revision_conflict(expected: u64, actual: u64) -> AssetError {
    error(format!("asset revision conflict: expected {expected}, current {actual}; inspect and retry explicitly"))
}
pub(super) fn validate_mutation(
    store: &AssetStore,
    mutation: &AssetMutation,
) -> Result<(), AssetError> {
    let id = mutation.id();
    match mutation {
        AssetMutation::Import { source, .. }
        | AssetMutation::ImportMesh { source, .. }
        | AssetMutation::ImportTexture { source, .. }
        | AssetMutation::ImportSound { source, .. } => {
            let kind = AssetKind::from_source(source)?;
            let policy = match mutation {
                AssetMutation::ImportMesh {
                    normal_policy,
                    import_scale,
                    ..
                } => {
                    if kind != AssetKind::Mesh {
                        return Err(error("ImportMesh requires an .obj mesh source"));
                    }
                    if let Some(scale) = import_scale {
                        if !source.ends_with(".obj") {
                            return Err(error("Only OBJ and model assets have an Import Scale"));
                        }
                        scale.validate()?;
                    }
                    Some(*normal_policy)
                }
                _ => (kind == AssetKind::Mesh).then_some(MeshNormalPolicy::Flat),
            };
            let role = match mutation {
                AssetMutation::ImportTexture { role, settings, .. } => {
                    if kind != AssetKind::Texture {
                        return Err(error("ImportTexture requires a .png texture source"));
                    }
                    settings.validate()?;
                    Some(*role)
                }
                _ => (kind == AssetKind::Texture).then_some(TextureRole::BaseColor),
            };
            let settings = if let AssetMutation::ImportSound { settings, .. } = mutation {
                if kind != AssetKind::Sound {
                    return Err(error("ImportSound requires an audio source"));
                }
                *settings
            } else {
                SoundImportSettings::default()
            };
            validate_id(id)?;
            validate_relative(source)?;
            if store.registry.has_asset_id(id) {
                return Err(error(format!("asset ID {id:?} already exists")));
            }
            if store.registry.assets.values().any(|record| {
                record.source == *source
                    && record.mesh_normal_policy == policy
                    && record.texture_role == role
                    && record.sound_settings().same_audio(settings)
            }) {
                return Err(error(format!(
                    "source {source:?} is already registered with this import interpretation; use its existing asset ID"
                )));
            }
        }
        AssetMutation::ImportGlb { source, .. } => {
            store.validate_model_request(id, Some(source))?;
        }
        AssetMutation::RefreshGlb { .. } => {
            store.validate_model_request(id, None)?;
        }
        AssetMutation::SetSoundSettings { settings, .. } => {
            let record = store
                .registry
                .assets
                .get(id)
                .ok_or_else(|| error(format!("unknown asset ID {id:?}")))?;
            if record.kind != AssetKind::Sound {
                return Err(error("Only sound assets have audio import settings"));
            }
            if store.registry.assets.iter().any(|(other, candidate)| {
                other != id
                    && candidate.source == record.source
                    && candidate.sound_settings().same_audio(*settings)
            }) {
                return Err(error(
                    "Another import from this source already has these audio import settings",
                ));
            }
        }
        AssetMutation::SetImportScale { scale, .. } => {
            let record = store
                .registry
                .assets
                .get(id)
                .ok_or_else(|| error(format!("unknown asset ID {id:?}")))?;
            if record.kind != AssetKind::Mesh || !record.source.ends_with(".obj") {
                return Err(error("Only OBJ and model assets have an Import Scale"));
            }
            if let Some(scale) = scale {
                scale.validate()?;
            }
        }
        AssetMutation::SetTextureSettings { settings, .. } => {
            let record = store
                .registry
                .assets
                .get(id)
                .ok_or_else(|| error(format!("unknown asset ID {id:?}")))?;
            if record.kind != AssetKind::Texture {
                return Err(error("Only texture assets have texture import settings"));
            }
            settings.validate()?;
        }
        AssetMutation::Refresh { .. } => {
            if !store.registry.assets.contains_key(id) {
                return Err(error(format!("unknown asset ID {id:?}")));
            }
        }
        AssetMutation::Rename { source, .. } => {
            let record = store
                .registry
                .assets
                .get(id)
                .ok_or_else(|| error(format!("unknown asset ID {id:?}")))?;
            validate_relative(source)?;
            if source != &record.source
                && store
                    .registry
                    .assets
                    .iter()
                    .any(|(other, candidate)| other != id && candidate.source == record.source)
            {
                return Err(error("source is shared by multiple import interpretations; rename is unavailable while another asset identity references it"));
            }
            if AssetKind::from_source(source)? != record.kind {
                return Err(error("rename cannot change an asset's kind"));
            }
            if record.kind == AssetKind::Texture
                && TextureSourceFormat::from_path(Path::new(source))
                    != TextureSourceFormat::from_path(Path::new(&record.source))
            {
                return Err(error("rename cannot change a texture's file format"));
            }
            if store.registry.assets.iter().any(|(other, candidate)| {
                other != id
                    && candidate.source == *source
                    && candidate.mesh_normal_policy == record.mesh_normal_policy
                    && candidate.texture_role == record.texture_role
            }) {
                return Err(error("rename destination is registered to another asset"));
            }
        }
    }
    Ok(())
}
pub(super) fn encode_registry(mut registry: Registry) -> Result<PreparedRegistry, AssetError> {
    registry.version = if registry
        .models
        .values()
        .any(|model| model.own_clips().next().is_some())
    {
        7
    } else if registry
        .assets
        .values()
        .any(|record| record.kind == AssetKind::Sound)
    {
        6
    } else if registry.models.is_empty() {
        4
    } else {
        5
    };
    registry.revision = registry
        .revision
        .checked_add(1)
        .ok_or_else(|| error("asset catalog revision exhausted"))?;
    let bytes = serde_json::to_vec_pretty(&registry)?;
    if bytes.len() > MAX_REGISTRY_BYTES {
        return Err(error("asset catalog exceeds byte limit"));
    }
    Ok(PreparedRegistry { registry, bytes })
}
impl AssetRequest {
    pub fn state_identity(&self) -> &AssetStateIdentity {
        &self.origin
    }
    /// Worker-only source/decode/equality/encoding stage. Failures retain their
    /// captured authority for safe diagnostic publication, not automatic retry.
    pub fn prepare(self) -> PreparedAsset {
        let preparation = self.prepare_inner();
        PreparedAsset {
            store: self.store,
            mutation: self.mutation,
            chosen: self.chosen,
            origin: self.origin,
            preparation,
        }
    }
    fn prepare_inner(&self) -> Result<Plan, PreparedFailure> {
        if registry_bytes(&self.store.root).map_err(PreparedFailure::plain)? != self.store.baseline
        {
            return Err(PreparedFailure::plain(error(
                "asset catalog changed on disk; reopen before retrying",
            )));
        }
        match &self.mutation {
            AssetMutation::Import { id, source } => self.prepare_content(
                id,
                source,
                AssetKind::from_source(source).map_err(PreparedFailure::plain)?,
                (AssetKind::from_source(source).map_err(PreparedFailure::plain)?
                    == AssetKind::Mesh)
                    .then_some(MeshNormalPolicy::Flat),
                (AssetKind::from_source(source).map_err(PreparedFailure::plain)?
                    == AssetKind::Texture)
                    .then_some(TextureRole::BaseColor),
                TextureImportSettings::default(),
                None,
                None,
            ),
            AssetMutation::ImportMesh {
                id,
                source,
                normal_policy,
                import_scale,
            } => self.prepare_content(
                id,
                source,
                AssetKind::Mesh,
                Some(*normal_policy),
                None,
                TextureImportSettings::default(),
                *import_scale,
                None,
            ),
            AssetMutation::SetImportScale { id, scale } => {
                let record = &self.store.registry.assets[id];
                self.prepare_content(
                    id,
                    &record.source,
                    AssetKind::Mesh,
                    record.mesh_normal_policy,
                    None,
                    TextureImportSettings::default(),
                    *scale,
                    Some(record),
                )
            }
            AssetMutation::ImportTexture {
                id,
                source,
                role,
                settings,
            } => self.prepare_content(
                id,
                source,
                AssetKind::Texture,
                None,
                Some(*role),
                settings.normalized(),
                None,
                None,
            ),
            AssetMutation::SetTextureSettings { id, settings } => {
                let record = &self.store.registry.assets[id];
                self.prepare_content(
                    id,
                    &record.source,
                    AssetKind::Texture,
                    None,
                    record.texture_role,
                    settings.normalized(),
                    None,
                    Some(record),
                )
            }
            AssetMutation::ImportSound {
                id,
                source,
                settings,
            } => self.prepare_sound(id, source, *settings, None),
            AssetMutation::SetSoundSettings { id, settings } => {
                let record = &self.store.registry.assets[id];
                self.prepare_sound(id, &record.source, *settings, Some(record))
            }
            AssetMutation::ImportGlb { id, source } => self
                .store
                .prepare_model(id, source, self.chosen.as_ref())
                .map(|candidate| Plan::Model(Box::new(candidate)))
                .map_err(PreparedFailure::plain),
            AssetMutation::RefreshGlb { id } => self
                .store
                .prepare_model(id, &self.store.registry.models[id].source, None)
                .map(|candidate| Plan::Model(Box::new(candidate)))
                .map_err(PreparedFailure::plain),
            AssetMutation::Refresh { id } => {
                let record = &self.store.registry.assets[id];
                self.prepare_content(
                    id,
                    &record.source,
                    record.kind,
                    record.mesh_normal_policy,
                    record.texture_role,
                    record.texture_settings,
                    record.import_scale,
                    Some(record),
                )
            }
            AssetMutation::Rename { id, source } => {
                let old_source = &self.store.registry.assets[id].source;
                let old = confined(&self.store.root, old_source, false)
                    .map_err(PreparedFailure::plain)?;
                let new =
                    confined(&self.store.root, source, true).map_err(PreparedFailure::plain)?;
                let witness = RenameWitness::read(&old).map_err(PreparedFailure::plain)?;
                if old == new {
                    return Ok(Plan::Rename {
                        old_source: old_source.clone(),
                        new_source: source.clone(),
                        witness,
                        registry: None,
                    });
                }
                if fs::symlink_metadata(&new).is_ok() {
                    return Err(PreparedFailure::plain(error(
                        "rename destination already exists; refusing to overwrite",
                    )));
                }
                if !witness.file {
                    return Err(PreparedFailure::plain(error(
                        "rename source must be an existing regular file",
                    )));
                }
                let mut next = self.store.registry.clone();
                next.assets.get_mut(id).expect("validated asset").source = source.clone();
                Ok(Plan::Rename {
                    old_source: old_source.clone(),
                    new_source: source.clone(),
                    witness,
                    registry: Some(encode_registry(next).map_err(PreparedFailure::plain)?),
                })
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn prepare_content(
        &self,
        id: &str,
        source: &str,
        kind: AssetKind,
        mesh_normal_policy: Option<MeshNormalPolicy>,
        texture_role: Option<TextureRole>,
        texture_settings: TextureImportSettings,
        import_scale: Option<ImportScale>,
        record: Option<&Record>,
    ) -> Result<Plan, PreparedFailure> {
        if kind == AssetKind::Sound {
            return self.prepare_sound(
                id,
                source,
                record.map(Record::sound_settings).unwrap_or_default(),
                record,
            );
        }
        let refresh = record.is_some();
        let bytes = read_source_bytes(&self.store.root, source, kind).map_err(|failure| {
            PreparedFailure {
                error: failure,
                witness: Some(SourceWitness::ReadFailed {
                    source: source.into(),
                    kind,
                }),
                refresh_diagnostic: refresh,
            }
        })?;
        let hash = digest(&bytes);
        let failure = |error| PreparedFailure {
            error,
            witness: Some(SourceWitness::Hash {
                source: source.into(),
                kind,
                hash: hash.clone(),
            }),
            refresh_diagnostic: refresh,
        };
        let same_settings = record.is_none_or(|r| {
            r.texture_settings == texture_settings && r.import_scale == import_scale
        });
        let unchanged = record.and_then(|r| r.hash.as_ref()) == Some(&hash) && same_settings;
        let cached = unchanged
            .then(|| match kind {
                AssetKind::Texture => self.store.textures.get(id).cloned().map(Snapshot::Texture),
                AssetKind::Sound => self.store.sounds.get(id).cloned().map(Snapshot::Sound),
                AssetKind::Script => self.store.scripts.get(id).cloned().map(Snapshot::Script),
                AssetKind::Mesh => None,
            })
            .flatten();
        // The mesh cache keeps the source's own positions; the scale is
        // applied after reading it, so a scale change never stales it.
        let mut mesh_cache = None;
        let snapshot = if let Some(cached) = cached {
            cached
        } else {
            let payload = parse_source(
                source,
                kind,
                mesh_normal_policy,
                texture_role,
                texture_settings,
                &bytes,
            )
            .map_err(failure)?;
            self.store
                .check_payload_budget(id, &payload)
                .map_err(failure)?;
            match payload {
                Payload::Mesh(mut mesh) => {
                    mesh_cache = Some(
                        encode_mesh_cache(
                            &hash,
                            &mesh,
                            mesh_normal_policy.expect("validated mesh policy"),
                        )
                        .map(StagedCache::Bytes)
                        .map_err(failure)?,
                    );
                    scale_mesh(&mut mesh, import_scale);
                    if let Some(old) = self
                        .store
                        .meshes
                        .get(id)
                        .filter(|old| old.as_ref() == &mesh)
                    {
                        Snapshot::Mesh(old.clone())
                    } else {
                        Snapshot::Mesh(Arc::new(mesh))
                    }
                }
                Payload::Texture(texture) => {
                    if let Some(old) = self
                        .store
                        .textures
                        .get(id)
                        .filter(|old| old.as_ref() == &texture)
                    {
                        Snapshot::Texture(old.clone())
                    } else {
                        Snapshot::Texture(Arc::new(texture))
                    }
                }
                Payload::Script(text) => Snapshot::Script(Arc::from(text)),
                Payload::Sound(sound) => Snapshot::Sound(
                    self.store
                        .sounds
                        .get(id)
                        .filter(|old| old.as_ref() == &sound)
                        .cloned()
                        .unwrap_or_else(|| Arc::new(sound)),
                ),
            }
        };
        let cache = match mesh_cache {
            Some(cache) => cache,
            None => snapshot
                .stage_cache(&hash, mesh_normal_policy, texture_settings, bytes)
                .map_err(failure)?,
        };
        let registry = if let Some(record) = record {
            if record.hash.as_ref() == Some(&hash) && same_settings {
                None
            } else {
                let mut next = self.store.registry.clone();
                let next_record = next.assets.get_mut(id).expect("validated asset");
                next_record.hash = Some(hash.clone());
                next_record.texture_settings = texture_settings;
                next_record.import_scale = import_scale;
                Some(encode_registry(next).map_err(failure)?)
            }
        } else {
            let mut next = self.store.registry.clone();
            next.assets.insert(
                id.into(),
                Record {
                    kind,
                    mesh_normal_policy,
                    texture_role,
                    sound_load_type: None,
                    sound_encoding: SoundEncoding::PreserveSource,
                    sound_beat: None,
                    texture_settings,
                    import_scale,
                    source: source.into(),
                    hash: Some(hash.clone()),
                },
            );
            Some(encode_registry(next).map_err(failure)?)
        };
        Ok(Plan::Content {
            kind,
            mesh_normal_policy,
            source: source.into(),
            hash,
            snapshot,
            cache,
            registry,
        })
    }

    fn prepare_sound(
        &self,
        id: &str,
        source: &str,
        settings: SoundImportSettings,
        record: Option<&Record>,
    ) -> Result<Plan, PreparedFailure> {
        let read = || {
            let mut file = open_source_sound(&self.store.root, source)?;
            let pin = ResourcePin::sound_file(&mut file)?;
            Ok::<_, AssetError>((file, pin))
        };
        let refresh = self.mutation.is_refresh();
        let kind = AssetKind::Sound;
        let (file, pin) = read().map_err(|error| PreparedFailure {
            error,
            witness: Some(SourceWitness::ReadFailed {
                source: source.into(),
                kind,
            }),
            refresh_diagnostic: refresh,
        })?;
        let hash = pin.source_hash();
        let failure = |error| PreparedFailure {
            error,
            witness: Some(SourceWitness::Hash {
                source: source.into(),
                kind,
                hash: hash.clone(),
            }),
            refresh_diagnostic: refresh,
        };
        let same_source = record.is_some_and(|record| record.hash.as_ref() == Some(&hash));
        let same_load = same_source
            && record.is_some_and(|record| record.sound_load_type == settings.load_type);
        let unchanged =
            same_source && record.is_some_and(|record| record.sound_settings() == settings);
        let sound = if let Some(sound) = same_load.then(|| self.store.sounds.get(id)).flatten() {
            sound.clone()
        } else {
            let payload = Payload::Sound(
                self.store
                    .resolve_sound(file, source, &hash, pin, settings.load_type)
                    .map_err(failure)?,
            );
            self.store
                .check_payload_budget(id, &payload)
                .map_err(failure)?;
            let Payload::Sound(sound) = payload else {
                unreachable!()
            };
            Arc::new(sound)
        };
        let registry = if unchanged {
            None
        } else {
            let mut next = self.store.registry.clone();
            next.assets.insert(
                id.into(),
                Record {
                    kind,
                    mesh_normal_policy: None,
                    texture_role: None,
                    sound_load_type: settings.load_type,
                    sound_encoding: settings.encoding,
                    sound_beat: settings.beat,
                    texture_settings: TextureImportSettings::default(),
                    import_scale: None,
                    source: source.into(),
                    hash: Some(hash.clone()),
                },
            );
            Some(encode_registry(next).map_err(failure)?)
        };
        Ok(Plan::Content {
            kind,
            mesh_normal_policy: None,
            source: source.into(),
            hash,
            snapshot: Snapshot::Sound(sound),
            cache: StagedCache::Sound {
                reuse_cache: same_load
                    && matches!(self.mutation, AssetMutation::SetSoundSettings { .. }),
            },
            registry,
        })
    }
}
impl PreparedFailure {
    fn plain(error: AssetError) -> Self {
        Self {
            error,
            witness: None,
            refresh_diagnostic: false,
        }
    }
}
impl PreparedAsset {
    pub fn state_identity(&self) -> &AssetStateIdentity {
        &self.origin
    }
    /// Worker-only publication. The host must reserve admitted document/root and
    /// deadline authority until this completion has been acknowledged/adopted.
    pub fn publish(self) -> AssetCompletion {
        self.publish_if(|| true)
    }

    pub(super) fn publish_if(self, active: impl Fn() -> bool) -> AssetCompletion {
        self.publish_with_project_validation(active, false)
    }

    pub(super) fn publish_with_project_validation(
        self,
        active: impl Fn() -> bool,
        validate_sidecar: bool,
    ) -> AssetCompletion {
        let Self {
            mut store,
            mutation,
            chosen,
            origin,
            preparation,
        } = self;
        let mut catalog_published = false;
        let result = match store.guard(store.revision()) {
            Err(failure) => Err(failure),
            Ok(_lock) if !active() => Err(error("Project closed during asset preparation.")),
            Ok(_lock) => match preparation {
                Err(failure) => publish_failure(&mut store, &mutation, failure),
                Ok(plan) => (|| {
                    if validate_sidecar {
                        store.validate_project_import_sidecar(&mutation)?;
                    }
                    if !active() {
                        return Err(error("Project closed during asset preparation."));
                    }
                    let written = chosen
                        .map(|entry| store.write_chosen_import(&mutation, entry))
                        .transpose()?;
                    let result = publish_plan(
                        &mut store,
                        &mutation,
                        plan,
                        &mut catalog_published,
                        active,
                        validate_sidecar,
                    );
                    match written {
                        Some(written) if result.is_err() && !catalog_published => written.undo(),
                        _ => {}
                    }
                    result
                })(),
            },
        };
        AssetCompletion {
            inner: Box::new(CompletedAsset {
                store,
                origin,
                result,
                catalog_published,
            }),
        }
    }
}
fn source_changed() -> AssetError {
    error("source changed during asset preparation; inspect and retry explicitly")
}
fn recheck_source(
    store: &AssetStore,
    source: &str,
    kind: AssetKind,
    hash: &str,
) -> Result<(), (AssetError, bool)> {
    if source_hash(&store.root, source, kind).map_err(|error| (error, true))? != hash {
        return Err((source_changed(), false));
    }
    Ok(())
}
fn publish_failure(
    store: &mut AssetStore,
    mutation: &AssetMutation,
    failure: PreparedFailure,
) -> Result<AssetOutcome, AssetError> {
    let mut actual = failure.error;
    let mut diagnostic = failure.refresh_diagnostic;
    if let Some(witness) = failure.witness {
        match witness {
            SourceWitness::Hash { source, kind, hash } => {
                if let Err((error, fresh_read_failure)) =
                    recheck_source(store, &source, kind, &hash)
                {
                    actual = error;
                    diagnostic = fresh_read_failure && mutation.is_refresh();
                }
            }
            SourceWitness::ReadFailed { source, kind } => {
                match source_hash(&store.root, &source, kind) {
                    Ok(_) => {
                        actual = source_changed();
                        diagnostic = false;
                    }
                    Err(error) => {
                        actual = error;
                        diagnostic = mutation.is_refresh();
                    }
                }
            }
        }
    }
    if diagnostic {
        let source = &store.registry.assets[mutation.id()].source;
        store.refresh_failure(mutation.id(), store.failure_status(source), &actual);
    }
    Err(actual)
}
fn publish_plan(
    store: &mut AssetStore,
    mutation: &AssetMutation,
    plan: Plan,
    catalog_published: &mut bool,
    active: impl Fn() -> bool,
    publish_sidecar: bool,
) -> Result<AssetOutcome, AssetError> {
    let id = mutation.id();
    match plan {
        Plan::Model(plan) => store
            .publish_model_if(*plan, catalog_published, active)
            .map(|info| AssetOutcome::Model(Box::new(info))),
        Plan::Content {
            kind,
            mesh_normal_policy,
            source,
            hash,
            snapshot,
            cache,
            registry,
        } => {
            if let Err((failure, fresh_read_failure)) = recheck_source(store, &source, kind, &hash)
            {
                if fresh_read_failure && mutation.is_refresh() {
                    store.refresh_failure(id, store.failure_status(&source), &failure);
                }
                return Err(failure);
            }
            let publication = (|| {
                if !active() {
                    return Err(error("Project closed during asset preparation."));
                }
                match (cache, &snapshot) {
                    (StagedCache::Bytes(cache), _) => {
                        let (directory, version) = match kind {
                            AssetKind::Mesh => (
                                "meshes",
                                mesh_normal_policy
                                    .expect("validated mesh policy")
                                    .cache_version(),
                            ),
                            AssetKind::Script => ("scripts", 1),
                            _ => unreachable!("only mesh and Lua caches are staged as bytes"),
                        };
                        let directory = store.kind_cache_directory(directory, true)?;
                        atomic_write(
                            &directory,
                            &directory.join(format!("v{version}-{hash}.bin")),
                            &cache,
                        )?;
                    }
                    (StagedCache::Texture { max_size }, Snapshot::Texture(texture)) => {
                        store.write_texture_cache(&hash, texture, max_size)?;
                    }
                    (StagedCache::Sound { reuse_cache }, Snapshot::Sound(sound)) => {
                        let cache = if reuse_cache {
                            store
                                .verified_sound_cache(&hash)
                                .or_else(|_| store.write_sound_cache(&source, &hash))?
                        } else {
                            store.write_sound_cache(&source, &hash)?
                        };
                        if let ResolvedSound::Streaming(stream) = sound.as_ref() {
                            stream.remember_verified(&cache)?;
                        }
                    }
                    _ => unreachable!("cache and snapshot kinds match"),
                }
                if registry.is_none() && publish_sidecar {
                    // A no-op against the catalog can still conflict with a newer sidecar.
                    match mutation {
                        AssetMutation::SetSoundSettings { .. } => {
                            super::project_files::check_sound_settings(
                                &store.root,
                                id,
                                &source,
                                store.registry.assets[id].sound_settings(),
                            )?;
                        }
                        AssetMutation::SetTextureSettings { .. }
                            if source.starts_with("Assets/") =>
                        {
                            let before = store.registry.assets[id].texture_settings;
                            store.write_texture_settings(id, &source, before, before)?;
                        }
                        _ => {}
                    }
                }
                if let Some(next) = &registry {
                    if !active() {
                        return Err(error("Project closed during asset preparation."));
                    }
                    let setting_change = match mutation {
                        AssetMutation::SetSoundSettings { settings, .. }
                            if publish_sidecar && source.starts_with("Assets/") =>
                        {
                            let before = store.registry.assets[id].sound_settings();
                            store.write_sound_settings(id, &source, before, *settings)?;
                            Some((before, *settings))
                        }
                        _ => None,
                    };
                    let texture_change = match mutation {
                        AssetMutation::SetTextureSettings { settings, .. }
                            if publish_sidecar && source.starts_with("Assets/") =>
                        {
                            let before = store.registry.assets[id].texture_settings;
                            let after = settings.normalized();
                            store.write_texture_settings(id, &source, before, after)?;
                            Some((before, after))
                        }
                        _ => None,
                    };
                    if let Err(failure) =
                        atomic_write(&store.root, &store.root.join(REGISTRY), &next.bytes)
                    {
                        if let Some((before, after)) = setting_change {
                            store.write_sound_settings(id, &source, after, before)?;
                        }
                        if let Some((before, after)) = texture_change {
                            store.write_texture_settings(id, &source, after, before)?;
                        }
                        return Err(failure);
                    }
                }
                Ok::<_, AssetError>(())
            })();
            if let Err(failure) = publication {
                if mutation.is_refresh() {
                    store.refresh_failure(id, AssetStatus::Invalid, &failure);
                }
                return Err(failure);
            }
            if let Some(next) = registry {
                store.install_registry(next);
                *catalog_published = true;
            }
            store.install_snapshot(id, snapshot);
            let info = store.info(id, AssetStatus::Ready, None);
            store.update_info(info.clone());
            Ok(AssetOutcome::Asset(info))
        }
        Plan::Rename {
            old_source,
            new_source,
            witness,
            registry,
        } => {
            let old = confined(&store.root, &old_source, false)?;
            let new = confined(&store.root, &new_source, true)?;
            if RenameWitness::read(&old)? != witness {
                return Err(source_changed());
            }
            let Some(next) = registry else {
                return Ok(AssetOutcome::Asset(store.infos[id].as_ref().clone()));
            };
            if fs::symlink_metadata(&new).is_ok() {
                return Err(error(
                    "rename destination already exists; refusing to overwrite",
                ));
            }
            if !old.is_file() {
                return Err(error("rename source must be an existing regular file"));
            }
            fs::rename(&old, &new)?;
            if let Err(failure) = atomic_write(&store.root, &store.root.join(REGISTRY), &next.bytes)
            {
                if let Err(rollback) = fs::rename(&new, &old) {
                    return Err(error(format!("catalog save failed ({failure}); source rename rollback also failed ({rollback}); recover {} to {} manually", new.display(), old.display())));
                }
                return Err(failure);
            }
            store.install_registry(next);
            *catalog_published = true;
            let mut info = store.infos[id].as_ref().clone();
            info.source = new_source;
            store.update_info(info.clone());
            Ok(AssetOutcome::Asset(info))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        for entry in fs::read_dir(root).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(files(&path));
            } else {
                let bytes = fs::read(&path).unwrap();
                found.insert(path, bytes);
            }
        }
        found
    }

    // One table owns the phase boundaries and stale authority that ordinary
    // synchronous import/refresh/rename regressions cannot interleave.
    #[test]
    fn prepared_mutation_boundaries_preserve_authority_and_retired_ownership() {
        #[derive(Clone, Copy, Debug)]
        enum Case {
            Success,
            SourceChanged,
            SourceMissing,
            RepairedFailure,
            CatalogChanged,
            CacheFailure,
            Busy,
            DiagnosticEpoch,
            RenameSourceChanged,
            RenameDestinationAppeared,
            CatalogLease,
        }
        for case in [
            Case::Success,
            Case::SourceChanged,
            Case::SourceMissing,
            Case::RepairedFailure,
            Case::CatalogChanged,
            Case::CacheFailure,
            Case::Busy,
            Case::DiagnosticEpoch,
            Case::RenameSourceChanged,
            Case::RenameDestinationAppeared,
            Case::CatalogLease,
        ] {
            let owner = tempfile::tempdir().unwrap();
            let project = owner.path().join("project");
            fs::create_dir(&project).unwrap();
            let first = texture::tests::png(
                1,
                1,
                png::ColorType::Rgb,
                png::BitDepth::Eight,
                &[12, 34, 56],
            );
            let changed = texture::tests::png(
                1,
                1,
                png::ColorType::Rgb,
                png::BitDepth::Eight,
                &[200, 150, 100],
            );
            fs::write(project.join("color.png"), &first).unwrap();
            let mut store = AssetStore::open(&project).unwrap();
            store.import("color", "color.png").unwrap();
            let original = store.texture_snapshots()["color"].clone();
            let identity = store.state_identity();
            let revision = store.revision();
            let catalog = fs::read(project.join(REGISTRY)).unwrap();
            if matches!(case, Case::CatalogLease) {
                let mut writer = AssetStore::open(&project).unwrap();
                let value = store
                    .with_current_catalog(|| {
                        // Another cooperating worker cannot publish while the
                        // checked external action owns the catalog reservation.
                        let failure = std::thread::spawn(move || writer.refresh("color"))
                            .join()
                            .unwrap()
                            .unwrap_err();
                        assert!(failure.to_string().contains("Busy"));
                        Ok(42)
                    })
                    .unwrap();
                assert_eq!(value, 42);
                let failure = store
                    .with_current_catalog::<()>(|| Err(error("external action failed")))
                    .unwrap_err();
                assert_eq!(failure.to_string(), "external action failed");
                drop(lock(&project).unwrap()); // callback error released the lock
                let mut external = catalog.clone();
                external.push(b'\n');
                fs::write(project.join(REGISTRY), &external).unwrap();
                let mut called = false;
                let failure = store
                    .with_current_catalog(|| {
                        called = true;
                        Ok(())
                    })
                    .unwrap_err();
                assert!(!called);
                assert!(failure.to_string().contains("reopen"));
                assert_eq!(fs::read(project.join(REGISTRY)).unwrap(), external);
                assert!(store.matches_identity(&identity));
                assert_eq!(store.revision(), revision);
                continue;
            }
            let staged_bytes: &[u8] =
                if matches!(case, Case::RepairedFailure | Case::DiagnosticEpoch) {
                    b"corrupt PNG"
                } else {
                    &changed
                };
            fs::write(project.join("color.png"), staged_bytes).unwrap();
            // Capture succeeds with the complete root unavailable and must not
            // recreate it or acquire a lock. Restore before worker preparation.
            let hidden = owner.path().join("hidden");
            fs::rename(&project, &hidden).unwrap();
            let mutation = if matches!(
                case,
                Case::RenameSourceChanged | Case::RenameDestinationAppeared
            ) {
                AssetMutation::Rename {
                    id: "color".into(),
                    source: "moved.png".into(),
                }
            } else {
                AssetMutation::Refresh { id: "color".into() }
            };
            let request = store.request_at(revision, mutation).unwrap();
            assert!(!project.exists());
            assert_eq!(request.state_identity(), &identity);
            fs::rename(&hidden, &project).unwrap();
            let before_prepare = files(&project);
            let prepared = request.prepare();
            assert_eq!(
                files(&project),
                before_prepare,
                "prepare wrote files: {case:?}"
            );
            assert!(store.matches_identity(&identity));
            assert!(Arc::ptr_eq(&original, &store.texture_snapshots()["color"]));
            let mut held = None;
            match case {
                Case::Success => (),
                Case::CatalogLease => unreachable!("catalog lease case handled above"),
                Case::SourceChanged => fs::write(project.join("color.png"), &first).unwrap(),
                Case::SourceMissing => fs::remove_file(project.join("color.png")).unwrap(),
                Case::RepairedFailure => fs::write(project.join("color.png"), &first).unwrap(),
                Case::CatalogChanged => {
                    let mut changed_catalog = catalog.clone();
                    changed_catalog.push(b'\n');
                    fs::write(project.join(REGISTRY), changed_catalog).unwrap();
                }
                Case::CacheFailure => {
                    fs::create_dir(
                        project
                            .join(".rot-cache/textures")
                            .join(format!("v1-{}.bin", digest(&changed))),
                    )
                    .unwrap();
                }
                Case::Busy => held = Some(lock(&project).unwrap()),
                Case::RenameSourceChanged => {
                    fs::write(project.join("color.png"), b"source identity changed").unwrap()
                }
                Case::RenameDestinationAppeared => {
                    fs::write(project.join("moved.png"), b"protected destination").unwrap()
                }
                Case::DiagnosticEpoch => {
                    let second = store
                        .request_at(revision, AssetMutation::Refresh { id: "color".into() })
                        .unwrap()
                        .prepare();
                    let first = store.adopt(prepared.publish()).unwrap();
                    assert!(first.result.is_err());
                    assert_eq!(store.revision(), revision);
                    assert!(!store.matches_identity(&identity));
                    let current = store.state_identity();
                    let stale = store.adopt(second.publish()).unwrap_err();
                    assert_eq!(stale.state_identity(), &identity);
                    assert!(stale.result().is_err());
                    assert!(!stale.catalog_published());
                    assert!(store.matches_identity(&current));
                    assert_eq!(store.revision(), revision);
                    assert!(Arc::ptr_eq(&original, &store.texture_snapshots()["color"]));
                    std::thread::spawn(move || {
                        drop(stale);
                        drop(first.retired);
                    })
                    .join()
                    .unwrap();
                    continue;
                }
            }
            let completion = prepared.publish();
            drop(held);
            assert_eq!(
                completion.catalog_published(),
                matches!(case, Case::Success)
            );
            let adoption = store.adopt(completion).unwrap();
            assert!(Arc::ptr_eq(
                &original,
                &adoption.retired.texture_snapshots()["color"]
            ));
            if matches!(case, Case::Success) {
                assert!(adoption.result.is_ok());
                assert_eq!(store.revision(), revision + 1);
                assert!(!store.matches_identity(&identity));
                assert!(!Arc::ptr_eq(&original, &store.texture_snapshots()["color"]));
            } else {
                assert!(adoption.result.is_err());
                assert_eq!(store.revision(), revision);
                assert!(Arc::ptr_eq(&original, &store.texture_snapshots()["color"]));
                if !matches!(case, Case::CatalogChanged) {
                    assert_eq!(fs::read(project.join(REGISTRY)).unwrap(), catalog);
                }
                let info = &store.infos["color"];
                if matches!(case, Case::SourceMissing) {
                    assert_eq!(info.status, AssetStatus::Missing);
                    assert!(!store.matches_identity(&identity));
                } else if matches!(case, Case::CacheFailure) {
                    assert_eq!(info.status, AssetStatus::Invalid);
                    assert!(!store.matches_identity(&identity));
                } else {
                    assert_eq!(info.status, AssetStatus::Ready);
                    assert!(store.matches_identity(&identity));
                }
            }
            if matches!(case, Case::RenameDestinationAppeared) {
                assert_eq!(
                    fs::read(project.join("moved.png")).unwrap(),
                    b"protected destination"
                );
                assert!(project.join("color.png").exists());
            }
            if matches!(case, Case::RenameSourceChanged) {
                assert_eq!(
                    fs::read(project.join("color.png")).unwrap(),
                    b"source identity changed"
                );
                assert!(!project.join("moved.png").exists());
            }
            std::thread::spawn(move || drop(adoption.retired))
                .join()
                .unwrap();
        }
        // Importing the same source under another normal policy shares source
        // authority, not derived cache identity. Exercise the staged import
        // boundaries that the texture Refresh rows above cannot reach.
        for case in [
            "success",
            "source_changed",
            "catalog_changed",
            "cache_failure",
            "partial",
        ] {
            let root = tempfile::tempdir().unwrap();
            let source = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvn 0 2 0\nf 1//1 2//1 3//1\n";
            fs::write(root.path().join("mesh.obj"), source).unwrap();
            let mut store = AssetStore::open(root.path()).unwrap();
            store.import("flat", "mesh.obj").unwrap();
            let original = store.mesh_snapshots()["flat"].clone();
            let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
            let revision = store.revision();
            if case == "partial" {
                fs::write(
                    root.path().join("mesh.obj"),
                    String::from_utf8_lossy(source).replace("2//1", "2"),
                )
                .unwrap();
            }
            let request = store
                .request_at(
                    revision,
                    AssetMutation::ImportMesh {
                        id: "smooth".into(),
                        source: "mesh.obj".into(),
                        normal_policy: MeshNormalPolicy::AuthoredWhenComplete,
                        import_scale: None,
                    },
                )
                .unwrap();
            let before = files(root.path());
            let prepared = request.prepare();
            assert_eq!(files(root.path()), before);
            match case {
                "source_changed" => {
                    fs::write(root.path().join("mesh.obj"), b"changed after preparation").unwrap()
                }
                "catalog_changed" => {
                    let mut external = catalog.clone();
                    external.push(b'\n');
                    fs::write(root.path().join(REGISTRY), external).unwrap();
                }
                "cache_failure" => fs::create_dir(
                    root.path()
                        .join(".rot-cache/meshes")
                        .join(format!("v4-{}.bin", digest(source))),
                )
                .unwrap(),
                _ => (),
            }
            let completion = prepared.publish();
            assert_eq!(completion.catalog_published(), case == "success");
            let adoption = store.adopt(completion).unwrap();
            assert_eq!(adoption.result.is_ok(), case == "success");
            assert_eq!(store.revision(), revision + u64::from(case == "success"));
            assert!(Arc::ptr_eq(&original, &store.mesh_snapshots()["flat"]));
            assert_eq!(store.mesh("smooth").is_some(), case == "success");
            if case != "catalog_changed" && case != "success" {
                assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
            }
            std::thread::spawn(move || drop(adoption.retired))
                .join()
                .unwrap();
        }
        // Role-aware import uses the same staged authority and retirement owner;
        // only its decoded representation/cache identity is new.
        for case in ["success", "source_changed", "cache_failure"] {
            let root = tempfile::tempdir().unwrap();
            let source = texture::tests::png(
                1,
                1,
                png::ColorType::Rgb,
                png::BitDepth::Eight,
                &[128, 17, 241],
            );
            fs::write(root.path().join("shared.png"), &source).unwrap();
            let mut store = AssetStore::open(root.path()).unwrap();
            store.import("color", "shared.png").unwrap();
            let color = store.texture_snapshots()["color"].clone();
            let catalog = fs::read(root.path().join(REGISTRY)).unwrap();
            let revision = store.revision();
            let request = store
                .request_at(
                    revision,
                    AssetMutation::ImportTexture {
                        id: "roughness".into(),
                        source: "shared.png".into(),
                        role: TextureRole::Roughness,
                        settings: TextureImportSettings::default(),
                    },
                )
                .unwrap();
            let before = files(root.path());
            let prepared = request.prepare();
            assert_eq!(files(root.path()), before);
            match case {
                "source_changed" => {
                    fs::write(root.path().join("shared.png"), b"changed after preparation").unwrap()
                }
                "cache_failure" => fs::create_dir(
                    root.path()
                        .join(".rot-cache/textures")
                        .join(format!("v2-{}.bin", digest(&source))),
                )
                .unwrap(),
                _ => (),
            }
            let completion = prepared.publish();
            assert_eq!(completion.catalog_published(), case == "success");
            let adoption = store.adopt(completion).unwrap();
            assert_eq!(adoption.result.is_ok(), case == "success");
            assert_eq!(store.revision(), revision + u64::from(case == "success"));
            assert!(Arc::ptr_eq(&color, &store.texture_snapshots()["color"]));
            if case == "success" {
                assert_eq!(
                    adoption
                        .result
                        .as_ref()
                        .unwrap()
                        .as_asset()
                        .unwrap()
                        .texture_role,
                    Some(TextureRole::Roughness)
                );
                assert_eq!(store.texture("roughness").unwrap().mips[0].bytes, [128]);
            } else {
                assert!(store.texture("roughness").is_none());
                assert_eq!(fs::read(root.path().join(REGISTRY)).unwrap(), catalog);
            }
            std::thread::spawn(move || drop(adoption.retired))
                .join()
                .unwrap();
        }
    }
}
