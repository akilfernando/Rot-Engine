//! Bounded per-machine checkpoints. Restoring never grants project-save authority.
use crate::strings::Text;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
#[cfg(test)]
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_LEGACY_RECORD_BYTES: u64 = 1536 * 1024;
const MAX_COMPONENT_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;
/// A prefab draft is bounded like a project prefab file.
const MAX_PREFAB_DRAFT_BYTES: usize = 16 * 1024 * 1024;
/// One unfinished Inspector field: its raw text and the value it replaces.
const MAX_FIELD_TEXT_BYTES: usize = 16 * 1024;
const MAX_FIELD_LABEL_BYTES: usize = 1024;
const MAX_RECORD_BYTES: u64 =
    (MAX_COMPONENT_DOCUMENT_BYTES + MAX_PREFAB_DRAFT_BYTES) as u64 + 256 * 1024;
const MAX_DRAFT_BYTES: usize = 256 * 1024;
const MAX_MARKER_BYTES: u64 = 64 * 1024;
const MAX_RECORDS: usize = 16;
const RECORD_FILE: &str = "checkpoint.json";
/// Written once a slot's recovery has been published to a project sibling.
/// The slot itself stays until the creator accepts or discards it.
const PUBLISHED_FILE: &str = "published.json";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

fn regular(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(format!(
            "Recovery path must be a regular file: {}",
            path.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    regular(path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_RECORD_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        return Err("Recovery record exceeds its size limit; original preserved.".into());
    }
    Ok(Some(bytes))
}
/// How long one use of the recovery folder waits for another.
const DIRECTORY_WAIT: Duration = Duration::from_secs(1);

struct Lock(File);
impl Lock {
    fn acquire(path: &Path) -> Result<Self, String> {
        Self::try_acquire(path)?.ok_or_else(|| "Recovery is busy in another window.".into())
    }
    fn try_acquire(path: &Path) -> Result<Option<Self>, String> {
        regular(path)?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(format!("Recovery cannot be locked: {e}")),
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentStamp {
    scene_id: String,
    revision: u64,
    saved_sha256: String,
}

/// Whether a recovered field's raw text parsed when it was captured. Recovery
/// never applies the text; the creator re-enters it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftCheck {
    Valid,
    Invalid,
    /// Text fields are validated by the command that commits them.
    Unchecked,
}

/// The one Inspector field that had unfinished typing, with the document,
/// object and field it belongs to. Kept apart from the authored document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldDraft {
    /// The scene ID, or the prefab asset ID while a prefab was open.
    pub document_id: String,
    pub prefab: bool,
    pub target_id: String,
    pub target_name: String,
    pub component: String,
    pub field: String,
    pub text: String,
    pub original: String,
    pub check: DraftCheck,
}

impl FieldDraft {
    fn validate(&self) -> Result<(), String> {
        let labels = [
            &self.document_id,
            &self.target_id,
            &self.target_name,
            &self.component,
            &self.field,
        ];
        if labels
            .iter()
            .any(|label| label.len() > MAX_FIELD_LABEL_BYTES)
            || self.text.len() > MAX_FIELD_TEXT_BYTES
            || self.original.len() > MAX_FIELD_TEXT_BYTES
            || self.document_id.is_empty()
            || self.target_id.is_empty()
        {
            return Err("Invalid unfinished field metadata; original preserved.".into());
        }
        Ok(())
    }

    /// Fields over the bound are not recoverable; the guide states the limit.
    pub fn fits(&self) -> bool {
        self.validate().is_ok()
    }
}

/// The open prefab's working document, kept apart from the host scene.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabDraft {
    pub asset_id: String,
    /// Project-relative `Assets/….prefab` path of the prefab being edited.
    pub source: String,
    /// The prefab file the draft started from (or was last saved as).
    pub source_sha256: String,
    document_sha256: String,
    document: Box<RawValue>,
}

impl PrefabDraft {
    pub fn capture(
        asset_id: String,
        source: String,
        source_sha256: String,
        scene: &rot_scene::component_scene::ComponentScene,
    ) -> Result<Self, String> {
        let mut bytes = Vec::new();
        scene
            .write_json(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > MAX_PREFAB_DRAFT_BYTES {
            return Err("The prefab draft exceeds the recovery size limit.".into());
        }
        let document =
            RawValue::from_string(String::from_utf8(bytes).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        let draft = Self {
            asset_id,
            source,
            source_sha256,
            document_sha256: digest(document.get().as_bytes()),
            document,
        };
        draft.validate()?;
        Ok(draft)
    }

    fn validate(&self) -> Result<(), String> {
        if rot_scene::validate_id(&self.asset_id).is_err()
            || !self.source.starts_with("Assets/")
            || !self.source.ends_with(".prefab")
            || self.source.len() > 4096
            || self.source.split('/').any(|part| part.starts_with('.'))
            || !valid_digest(&self.source_sha256)
            || self.document.get().len() > MAX_PREFAB_DRAFT_BYTES
            || self.document_sha256 != digest(self.document.get().as_bytes())
        {
            return Err("Invalid prefab draft checkpoint; original preserved.".into());
        }
        Ok(())
    }

    /// The validated prefab document bytes, ready to publish as a new prefab.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = self.document.get().as_bytes();
        rot_scene::component_scene::PrefabSource::read_json(bytes)
            .map_err(|error| error.to_string())?;
        Ok(bytes.to_vec())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub origin: Option<PathBuf>,
    pub asset_origin: Option<PathBuf>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_component"
    )]
    component: Option<ComponentStamp>,
    document_sha256: String,
    document: Box<RawValue>,
    drafts: Box<RawValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    field: Option<FieldDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefab: Option<PrefabDraft>,
}
fn present_component<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<ComponentStamp>, D::Error> {
    ComponentStamp::deserialize(input).map(Some)
}

impl Snapshot {
    #[cfg(test)]
    pub fn capture(
        session: &rot_scene::Session,
        asset_origin: Option<PathBuf>,
        drafts: &Value,
    ) -> Result<Self, String> {
        let bytes = session.snapshot_bytes().map_err(|e| e.to_string())?;
        let document = RawValue::from_string(String::from_utf8(bytes).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let document_sha256 = digest(document.get().as_bytes());
        let drafts = serde_json::value::to_raw_value(drafts).map_err(|e| e.to_string())?;
        let snapshot = Self {
            origin: session.path().map(Path::to_path_buf),
            asset_origin,
            component: None,
            document_sha256,
            document,
            drafts,
            field: None,
            prefab: None,
        };
        snapshot.validate_metadata()?;
        Ok(snapshot)
    }
    pub fn capture_component(
        scene: &rot_scene::component_scene::ComponentScene,
        origin: PathBuf,
        saved_digest: [u8; 32],
        revision: u64,
    ) -> Result<Self, String> {
        struct Bounded(Vec<u8>);
        impl Write for Bounded {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.0.len().saturating_add(bytes.len()) > MAX_COMPONENT_DOCUMENT_BYTES {
                    return Err(std::io::Error::other(
                        "Scene exceeds the recovery size limit.",
                    ));
                }
                self.0.write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut bytes = Bounded(Vec::new());
        scene
            .write_json(&mut bytes)
            .map_err(|error| error.to_string())?;
        let document =
            RawValue::from_string(String::from_utf8(bytes.0).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        let document_sha256 = digest(document.get().as_bytes());
        let snapshot = Self {
            origin: Some(origin),
            asset_origin: None,
            component: Some(ComponentStamp {
                scene_id: scene.id.clone(),
                revision,
                saved_sha256: format!("{:x}", sha2::digest::Output::<Sha256>::from(saved_digest)),
            }),
            document_sha256,
            document,
            drafts: RawValue::from_string("{}".into()).expect("empty draft object"),
            field: None,
            prefab: None,
        };
        snapshot.validate_metadata()?;
        Ok(snapshot)
    }

    /// Attach unfinished work that is kept apart from the committed scene.
    pub fn with_drafts(
        mut self,
        field: Option<FieldDraft>,
        prefab: Option<PrefabDraft>,
    ) -> Result<Self, String> {
        if self.component.is_none() {
            return Err("Only committed Scene checkpoints carry separate drafts.".into());
        }
        self.field = field;
        self.prefab = prefab;
        self.validate_metadata()?;
        Ok(self)
    }

    pub fn is_component(&self) -> bool {
        self.component.is_some()
    }

    fn has_drafts(&self) -> bool {
        self.field.is_some() || self.prefab.is_some()
    }

    #[cfg(test)]
    pub fn field_draft(&self) -> Option<&FieldDraft> {
        self.field.as_ref()
    }

    pub fn prefab_draft(&self) -> Option<&PrefabDraft> {
        self.prefab.as_ref()
    }

    /// The scene ID and file this checkpoint belongs to.
    fn identity(&self) -> Option<Box<(PathBuf, String)>> {
        let stamp = self.component.as_ref()?;
        Some(Box::new((self.origin.clone()?, stamp.scene_id.clone())))
    }

    pub fn restore_component(&self) -> Result<rot_scene::component_scene::ComponentScene, String> {
        let stamp = self
            .component
            .as_ref()
            .ok_or("Expected a committed Scene checkpoint.")?;
        let scene =
            rot_scene::component_scene::ComponentScene::read_json(self.document.get().as_bytes())
                .map_err(|error| error.to_string())?;
        if scene.id != stamp.scene_id {
            return Err("Recovery scene identity does not match its checkpoint.".into());
        }
        Ok(scene)
    }

    fn validate_metadata(&self) -> Result<(), String> {
        for path in [&self.origin, &self.asset_origin].into_iter().flatten() {
            if !path.is_absolute() || path.as_os_str().as_encoded_bytes().len() > 4096 {
                return Err("Recovery origins must be bounded absolute paths.".into());
            }
        }
        let limit = if let Some(stamp) = &self.component {
            if self.origin.is_none()
                || self.asset_origin.is_some()
                || self.drafts.get() != "{}"
                || rot_scene::validate_id(&stamp.scene_id).is_err()
                || !valid_digest(&stamp.saved_sha256)
            {
                return Err(
                    "Invalid committed Scene checkpoint metadata; original preserved.".into(),
                );
            }
            MAX_COMPONENT_DOCUMENT_BYTES
        } else {
            rot_scene::MAX_FILE_BYTES as usize
        };
        if self.component.is_none() && self.has_drafts() {
            return Err("Invalid recovery draft metadata; original preserved.".into());
        }
        if let Some(field) = &self.field {
            field.validate()?;
        }
        if let Some(prefab) = &self.prefab {
            prefab.validate()?;
        }
        if self.document.get().len() > limit || self.drafts.get().len() > MAX_DRAFT_BYTES {
            return Err(
                "Recovery document/draft bounds exceeded; existing checkpoint preserved.".into(),
            );
        }
        if self.document_sha256 != digest(self.document.get().as_bytes()) {
            return Err("Recovery document checksum does not match; original preserved.".into());
        }
        Ok(())
    }
    /// Version 1 is the legacy session, 2 a committed scene, 3 a committed
    /// scene with separate drafts. Version 2 stays readable by older editors.
    fn version(&self) -> u32 {
        match (self.is_component(), self.has_drafts()) {
            (false, _) => 1,
            (true, false) => 2,
            (true, true) => 3,
        }
    }
    pub fn restore(&self) -> Result<rot_scene::Session, String> {
        self.validate_metadata()?;
        rot_scene::Session::from_snapshot_bytes(self.document.get().as_bytes())
            .map_err(|e| e.to_string())
    }
    #[cfg(test)]
    pub fn drafts(&self) -> Result<Value, String> {
        serde_json::from_str(self.drafts.get()).map_err(|e| e.to_string())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: String,
    version: u32,
    sequence: u64,
    timestamp: u64,
    snapshot: Snapshot,
}
impl Record {
    fn decode(bytes: &[u8]) -> Result<Self, String> {
        let record: Self =
            serde_json::from_slice(bytes).map_err(|e| format!("Invalid recovery record: {e}"))?;
        if record.format != "rot-editor-recovery"
            || record.version != record.snapshot.version()
            || record.sequence == 0
            || (!record.snapshot.is_component() && bytes.len() as u64 > MAX_LEGACY_RECORD_BYTES)
        {
            return Err("Unsupported recovery format/version/sequence; original preserved.".into());
        }
        record.snapshot.validate_metadata()?;
        Ok(record)
    }
}

/// Where a slot's recovery was published. Identifies the checkpoint bytes it
/// describes, so a note never applies to a different record.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Published {
    checkpoint_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
}

impl Published {
    fn read(path: &Path, record: &[u8]) -> Result<Option<Self>, String> {
        let marker = path.join(PUBLISHED_FILE);
        regular(&marker)?;
        let file = match File::open(&marker) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_MARKER_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_MARKER_BYTES {
            return Err("Recovery publication note is too large; original preserved.".into());
        }
        let published: Self = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid recovery publication note: {e}"))?;
        // A note written for other checkpoint bytes does not describe this one.
        Ok((published.checkpoint_sha256 == digest(record)).then_some(published))
    }
}

#[derive(Clone)]
pub struct Store {
    root: PathBuf,
}
pub struct Candidate {
    pub id: String,
    pub origin: Option<PathBuf>,
    pub scene_id: Option<String>,
    pub timestamp: u64,
    pub sequence: Option<u64>,
    pub revision: Option<u64>,
    pub component: bool,
    pub field: Option<FieldDraft>,
    /// The prefab path of a recoverable prefab draft.
    pub prefab: Option<String>,
    pub published: Option<Published>,
    pub error: Option<String>,
}
impl Store {
    pub fn open(root: PathBuf) -> Result<Self, String> {
        if !root.is_absolute() {
            return Err("Recovery directory must be absolute.".into());
        }
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        if !root.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
            return Err("Recovery directory cannot be a symlink or special file.".into());
        }
        Ok(Self {
            root: root.canonicalize().map_err(|e| e.to_string())?,
        })
    }
    fn directory_lock(&self) -> Result<Lock, String> {
        // Each open scene has a record of its own, so several workers of one
        // window use the folder at once. Each holds it for a few files only.
        let path = self.root.join(".allocation.lock");
        let until = Instant::now() + DIRECTORY_WAIT;
        loop {
            if let Some(lock) = Lock::try_acquire(&path)? {
                return Ok(lock);
            }
            if Instant::now() >= until {
                return Lock::acquire(&path);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn directories(&self) -> Result<Vec<PathBuf>, String> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(&self.root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with("window-"))
            {
                paths.push(entry.path());
            }
            if paths.len() > MAX_RECORDS {
                return Err(
                    "Recovery directory exceeds16 records; move excess entries aside explicitly."
                        .into(),
                );
            }
        }
        paths.sort();
        Ok(paths)
    }
    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if !id.starts_with("window-")
            || id.len() > 64
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err("Invalid recovery identity.".into());
        }
        let path = self.root.join(id);
        if !path.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
            return Err("Recovery entry must be a real directory.".into());
        }
        Ok(path)
    }
    pub fn allocate(&self) -> Result<Journal, String> {
        let _directory = self.directory_lock()?;
        if self.directories()?.len() >= MAX_RECORDS && !self.prune_oldest_published()? {
            return Err(crate::strings::Text::RecoveryFull.plain().into());
        }
        let temporary = tempfile::Builder::new()
            .prefix("window-")
            .tempdir_in(&self.root)
            .map_err(|e| e.to_string())?;
        let owner = Lock::acquire(&temporary.path().join(".owner"))?;
        let path = temporary.keep();
        Ok(Journal {
            store: self.clone(),
            path,
            owner,
            expected: None,
            sequence: 0,
            identity: None,
        })
    }
    /// The storage bound: when every slot is taken, retire the oldest slot
    /// whose recovery is already published in its project. Slots that hold
    /// the only copy of work, or belong to an open window, are never pruned.
    fn prune_oldest_published(&self) -> Result<bool, String> {
        let mut oldest: Option<(u64, PathBuf, Lock)> = None;
        for path in self.directories()? {
            if !path.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
                continue;
            }
            let Ok(Some(owner)) = Lock::try_acquire(&path.join(".owner")) else {
                continue;
            };
            let Ok(Some(bytes)) = read_optional(&path.join(RECORD_FILE)) else {
                continue;
            };
            let Ok(record) = Record::decode(&bytes) else {
                continue;
            };
            if !matches!(Published::read(&path, &bytes), Ok(Some(_))) {
                continue;
            }
            if oldest
                .as_ref()
                .is_none_or(|(timestamp, _, _)| record.timestamp < *timestamp)
            {
                oldest = Some((record.timestamp, path, owner));
            }
        }
        let Some((_, path, owner)) = oldest else {
            return Ok(false);
        };
        retire_owned(&path, owner)?;
        Ok(true)
    }
    pub fn scan(&self) -> Result<Vec<Candidate>, String> {
        let _directory = self.directory_lock()?;
        let mut candidates = Vec::new();
        for path in self.directories()? {
            let mut candidate = Candidate {
                id: path.file_name().unwrap().to_string_lossy().into_owned(),
                origin: None,
                scene_id: None,
                timestamp: 0,
                sequence: None,
                revision: None,
                component: false,
                field: None,
                prefab: None,
                published: None,
                error: None,
            };
            if !path.symlink_metadata().map_err(|e| e.to_string())?.is_dir() {
                candidate.error = Some(Text::RecoveryRecoveryEntryIsNot.plain().into());
                candidates.push(candidate);
                continue;
            }
            let _owner = match Lock::try_acquire(&path.join(".owner")) {
                Ok(Some(owner)) => owner,
                Ok(None) => continue,
                Err(error) => {
                    candidate.error = Some(error);
                    candidates.push(candidate);
                    continue;
                }
            };
            match read_optional(&path.join(RECORD_FILE))
                .and_then(|bytes| {
                    bytes.ok_or_else(|| "No completed checkpoint in this recovery entry.".into())
                })
                .and_then(|bytes| {
                    let record = Record::decode(&bytes)?;
                    Ok((Published::read(&path, &bytes)?, record))
                }) {
                Ok((published, record)) => {
                    candidate.published = published;
                    candidate.field = record.snapshot.field.clone();
                    candidate.prefab = record
                        .snapshot
                        .prefab
                        .as_ref()
                        .map(|prefab| prefab.source.clone());
                    candidate.origin = record.snapshot.origin.clone();
                    candidate.timestamp = record.timestamp;
                    candidate.sequence = Some(record.sequence);
                    if let Some(stamp) = &record.snapshot.component {
                        candidate.component = true;
                        candidate.scene_id = Some(stamp.scene_id.clone());
                        candidate.revision = Some(stamp.revision);
                    } else {
                        match record.snapshot.restore() {
                            Ok(session) => {
                                candidate.scene_id = Some(session.scene().id.clone());
                                candidate.revision = Some(session.scene().revision);
                            }
                            Err(error) => candidate.error = Some(error),
                        }
                    }
                }
                Err(error) => candidate.error = Some(error),
            }
            candidates.push(candidate);
        }
        candidates.sort_by(|a, b| b.timestamp.cmp(&a.timestamp).then_with(|| a.id.cmp(&b.id)));
        Ok(candidates)
    }
    pub fn claim(&self, id: &str) -> Result<(Journal, Snapshot), String> {
        let _directory = self.directory_lock()?;
        let path = self.path(id)?;
        let owner = Lock::acquire(&path.join(".owner"))?;
        let bytes = read_optional(&path.join(RECORD_FILE))?
            .ok_or("Recovery has no completed checkpoint.")?;
        let record = Record::decode(&bytes)?;
        if !record.snapshot.is_component() {
            record.snapshot.restore()?;
        }
        Ok((
            Journal {
                store: self.clone(),
                path,
                owner,
                expected: Some(digest(&bytes)),
                sequence: record.sequence,
                identity: record.snapshot.identity(),
            },
            record.snapshot,
        ))
    }
    pub fn discard(&self, id: &str) -> Result<(), String> {
        let _directory = self.directory_lock()?;
        let path = self.path(id)?;
        let owner = Lock::acquire(&path.join(".owner"))?;
        retire_owned(&path, owner)
    }
}
pub struct Journal {
    store: Store,
    path: PathBuf,
    owner: Lock,
    expected: Option<String>,
    sequence: u64,
    /// The scene file and ID this slot records. A slot never changes document.
    identity: Option<Box<(PathBuf, String)>>,
}
impl Journal {
    #[cfg(test)]
    pub fn checkpoint(&mut self, snapshot: Snapshot) -> Result<(), String> {
        self.checkpoint_current(snapshot, || true)
    }
    pub fn checkpoint_current(
        &mut self,
        snapshot: Snapshot,
        current: impl Fn() -> bool,
    ) -> Result<(), String> {
        snapshot.validate_metadata()?;
        let identity = snapshot.identity();
        if self.identity.is_some() && identity != self.identity {
            return Err("This recovery slot belongs to another scene; original preserved.".into());
        }
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or("Recovery sequence exhausted; keep the existing checkpoint.")?;
        let record = Record {
            format: "rot-editor-recovery".into(),
            version: snapshot.version(),
            sequence,
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            snapshot,
        };
        let bytes = serde_json::to_vec(&record).map_err(|e| e.to_string())?;
        let limit = if record.version >= 2 {
            MAX_RECORD_BYTES
        } else {
            MAX_LEGACY_RECORD_BYTES
        };
        if bytes.len() as u64 > limit {
            return Err(
                "Recovery record exceeds its size limit; previous checkpoint preserved.".into(),
            );
        }
        let path = self.path.join(RECORD_FILE);
        if read_optional(&path)?.as_deref().map(digest) != self.expected {
            return Err(
                "Recovery checkpoint changed outside this window; original preserved.".into(),
            );
        }
        let mut temporary =
            tempfile::NamedTempFile::new_in(&self.path).map_err(|e| e.to_string())?;
        temporary
            .write_all(&bytes)
            .and_then(|()| temporary.flush())
            .and_then(|()| temporary.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        if !current() {
            return Ok(());
        }
        temporary.persist(&path).map_err(|e| e.to_string())?;
        self.expected = Some(digest(&bytes));
        self.sequence = sequence;
        if identity.is_some() {
            self.identity = identity;
        }
        #[cfg(unix)]
        File::open(&self.path)
            .and_then(|directory| directory.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    /// Record where this claimed slot's recovery now lives in the project.
    /// The checkpoint itself stays until the creator accepts or discards it.
    pub fn mark_published(&self, update: impl FnOnce(&mut Published)) -> Result<(), String> {
        let bytes = read_optional(&self.path.join(RECORD_FILE))?
            .ok_or("Recovery has no completed checkpoint.")?;
        if Some(digest(&bytes)) != self.expected {
            return Err("Recovery changed outside this window; original preserved.".into());
        }
        let mut published = Published::read(&self.path, &bytes)
            .ok()
            .flatten()
            .unwrap_or_else(|| Published {
                checkpoint_sha256: digest(&bytes),
                ..Default::default()
            });
        update(&mut published);
        let note = serde_json::to_vec(&published).map_err(|e| e.to_string())?;
        if note.len() as u64 > MAX_MARKER_BYTES {
            return Err("Recovery publication note is too large.".into());
        }
        regular(&self.path.join(PUBLISHED_FILE))?;
        let mut temporary =
            tempfile::NamedTempFile::new_in(&self.path).map_err(|e| e.to_string())?;
        temporary
            .write_all(&note)
            .and_then(|()| temporary.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        temporary
            .persist(self.path.join(PUBLISHED_FILE))
            .map_err(|e| e.to_string())?;
        #[cfg(unix)]
        File::open(&self.path)
            .and_then(|directory| directory.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub fn retire(self) -> Result<(), String> {
        let _directory = self.store.directory_lock()?;
        if read_optional(&self.path.join(RECORD_FILE))?
            .as_deref()
            .map(digest)
            != self.expected
        {
            return Err("Recovery changed outside this window; cleanup preserved it.".into());
        }
        retire_owned(&self.path, self.owner)
    }
}
fn retire_owned(path: &Path, owner: Lock) -> Result<(), String> {
    // Preserve unexpected data; cleanup only files this mechanism creates.
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name != ".owner" && name != RECORD_FILE && name != PUBLISHED_FILE {
            return Err(crate::strings::Text::RecoveryMoveUnexpectedFiles
                .plain()
                .into());
        }
        regular(&entry.path())?;
    }
    // The record goes first, so a partial cleanup never leaves a note
    // describing a missing checkpoint.
    for file in [RECORD_FILE, PUBLISHED_FILE] {
        match fs::remove_file(path.join(file)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    drop(owner);
    fs::remove_file(path.join(".owner"))
        .and_then(|()| fs::remove_dir(path))
        .map_err(|e| e.to_string())
}

#[derive(Default)]
pub struct Deadline {
    first: Option<Instant>,
    due: Option<Instant>,
}
impl Deadline {
    pub fn changed(&mut self, now: Instant) {
        let first = *self.first.get_or_insert(now);
        self.due = Some((now + Duration::from_secs(2)).min(first + Duration::from_secs(15)));
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(now))
    }
    pub fn ready(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| due <= now)
    }
    pub fn clear(&mut self) {
        self.first = None;
        self.due = None;
    }
}

#[cfg(test)]
mod tests;
