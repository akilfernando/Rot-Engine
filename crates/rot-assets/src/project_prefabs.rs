//! Project-local authoring files and the sidecar identity used by scene links.
use super::*;
use std::sync::Arc;

pub(super) const MAX_PREFAB_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct PrefabFile {
    pub id: String,
    pub source: String,
    pub hash: String,
    pub bytes: Arc<[u8]>,
}

impl PrefabFile {
    pub fn from_bytes(id: String, source: String, bytes: Arc<[u8]>) -> Self {
        Self {
            id,
            source,
            hash: digest(&bytes),
            bytes,
        }
    }
}

impl PartialEq for PrefabFile {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.source == other.source && self.hash == other.hash
    }
}
impl Eq for PrefabFile {}

impl AssetStore {
    pub fn read_project_prefabs(&self) -> (Vec<PrefabFile>, Vec<ProjectFileIssue>) {
        self.project_prefabs(true)
    }

    /// Snapshot only prefabs with an existing asset identity during a Build.
    pub fn read_existing_project_prefabs(&self) -> (Vec<PrefabFile>, Vec<ProjectFileIssue>) {
        self.project_prefabs(false)
    }

    fn project_prefabs(&self, assign_missing: bool) -> (Vec<PrefabFile>, Vec<ProjectFileIssue>) {
        let paths = match project_paths(&self.root, ".prefab") {
            Ok(paths) => paths,
            Err(failure) => {
                return (
                    Vec::new(),
                    vec![ProjectFileIssue::invalid("Assets", failure)],
                )
            }
        };
        let mut issues = Vec::new();
        let mut files = Vec::new();
        let mut counts = BTreeMap::new();
        for source in paths {
            let result = (|| -> Result<PrefabFile, AssetError> {
                let path = confined_path(&self.root, &source, false)?;
                let sidecar = sidecar_path(&path);
                let id = match existing_metadata(&sidecar)? {
                    Some(entries) => prefab_metadata(&entries)?.id.clone(),
                    None if !assign_missing => return Err(error("The prefab sidecar is missing.")),
                    None => {
                        let _lock = super::super::lock(&self.root)?;
                        if let Some(entries) = existing_metadata(&sidecar)? {
                            prefab_metadata(&entries)?.id.clone()
                        } else {
                            let stamp = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos();
                            let id = format!(
                                "prefab-{}",
                                digest(format!("{stamp}/{source}").as_bytes())
                            );
                            write_metadata(&sidecar, None, &[metadata(id.clone())])?;
                            id
                        }
                    }
                };
                *counts.entry(id.clone()).or_insert(0) += 1;
                let bytes = read_bounded(&path, MAX_PREFAB_BYTES)?;
                Ok(PrefabFile::from_bytes(id, source.clone(), bytes.into()))
            })();
            match result {
                Ok(file) => files.push(file),
                Err(failure) => issues.push(ProjectFileIssue::invalid(source, failure)),
            }
        }
        files.retain(|file| {
            if counts[&file.id] != 1 || self.registry.has_asset_id(&file.id) {
                issues.push(ProjectFileIssue::invalid(
                    &file.source,
                    "Prefab asset ID is already in use.",
                ));
                false
            } else {
                true
            }
        });
        (files, issues)
    }
}

fn metadata(id: String) -> Metadata {
    Metadata {
        id,
        mesh_normal_policy: None,
        texture_role: None,
        sound_load_type: None,
        sound_encoding: Default::default(),
        sound_beat: None,
        texture_max_size: None,
        texture_filter: Default::default(),
        texture_edges: Default::default(),
        texture_compression: Default::default(),
        import_scale: None,
        lods: Vec::new(),
        retarget_from: Vec::new(),
        humanoid: BTreeMap::new(),
        labels: Vec::new(),
        address: String::new(),
    }
}

fn prefab_metadata(entries: &[Metadata]) -> Result<&Metadata, AssetError> {
    match entries {
        [entry]
            if entry.mesh_normal_policy.is_none()
                && entry.texture_role.is_none()
                && entry.sound_load_type.is_none()
                && entry.sound_encoding.is_preserve()
                && entry.sound_beat.is_none()
                && entry.texture_settings().is_default()
                && entry.import_scale.is_none()
                && entry.lods.is_empty() =>
        {
            Ok(entry)
        }
        _ => Err(error(
            "A prefab requires one sidecar ID without mesh or texture settings.",
        )),
    }
}

/// Validate a prefab sidecar read from an already opened file.
pub fn verify_project_prefab_sidecar(id: &str, bytes: &[u8]) -> Result<(), AssetError> {
    if prefab_metadata(&parse_metadata(bytes)?)?.id != id {
        return Err(error("The prefab sidecar ID has changed."));
    }
    Ok(())
}

/// Compare an accepted prefab source and sidecar without writing either file.
pub fn verify_project_prefab(
    project_root: &Path,
    source: &str,
    id: &str,
    expected: &[u8],
) -> Result<(), AssetError> {
    verify_project_prefab_inner(project_root, source, id, expected, true)
}

/// Observe a captured prefab without creating the project asset lock.
pub fn verify_project_prefab_read_only(
    project_root: &Path,
    source: &str,
    id: &str,
    expected: &[u8],
) -> Result<(), AssetError> {
    verify_project_prefab_inner(project_root, source, id, expected, false)
}

fn verify_project_prefab_inner(
    project_root: &Path,
    source: &str,
    id: &str,
    expected: &[u8],
    lock: bool,
) -> Result<(), AssetError> {
    if !source.starts_with("Assets/")
        || !source.ends_with(".prefab")
        || source.split('/').any(|part| part.starts_with('.'))
    {
        return Err(error("Choose a .prefab file in Assets."));
    }
    validate_id(id)?;
    let root = fs::canonicalize(project_root)?;
    let _lock = lock.then(|| super::super::lock_soon(&root)).transpose()?;
    let path = confined_path(&root, source, false)?;
    verify_prefab_bytes(&path, &sidecar_path(&path), &metadata(id.into()), expected)
}

fn verify_prefab_bytes(
    path: &Path,
    sidecar: &Path,
    entry: &Metadata,
    expected: &[u8],
) -> Result<(), AssetError> {
    if !is_only_import(existing_metadata(sidecar)?.as_deref(), entry)
        || read_bounded(path, MAX_PREFAB_BYTES)? != expected
    {
        return Err(error(
            "The prefab source or its sidecar changed. Reopen or reload it first.",
        ));
    }
    Ok(())
}

/// Compare the source and its stable sidecar before publishing an authoring
/// command or its inverse. The caller has already validated the prefab data.
pub fn publish_project_prefab(
    project_root: &Path,
    source: &str,
    id: &str,
    before: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), AssetError> {
    if !source.starts_with("Assets/")
        || !source.ends_with(".prefab")
        || source.split('/').any(|part| part.starts_with('.'))
    {
        return Err(error("Choose a .prefab file in Assets."));
    }
    validate_id(id)?;
    let root = fs::canonicalize(project_root)?;
    let _lock = super::super::lock_soon(&root)?;
    // Older projects can have a scene but no Assets directory until their first asset.
    if before.is_none() && after.is_some() {
        fs::create_dir_all(root.join("Assets"))?;
    }
    let path = confined_path(&root, source, before.is_none())?;
    let sidecar = sidecar_path(&path);
    let parent = path.parent().expect("validated project directory");
    let entry = metadata(id.into());
    if let Some(expected) = before {
        verify_prefab_bytes(&path, &sidecar, &entry, expected)?;
    } else if !is_missing(&path)? || !is_missing(&sidecar)? {
        return Err(error("A prefab or sidecar with this name already exists."));
    }
    match (before, after) {
        (None, Some(bytes)) => {
            let mut staged = tempfile::NamedTempFile::new_in(parent)?;
            write_bytes(&mut staged, bytes)?;
            write_metadata(&sidecar, None, std::slice::from_ref(&entry))?;
            if let Err(failure) = staged.persist_noclobber(&path) {
                let _ = fs::remove_file(&sidecar);
                return Err(failure.error.into());
            }
        }
        (Some(_), Some(bytes)) => {
            if bytes.len() > MAX_PREFAB_BYTES {
                return Err(error("Prefab source is too large."));
            }
            super::super::atomic_write(parent, &path, bytes)?;
        }
        (Some(_), None) => {
            let staged = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
            fs::rename(&sidecar, &staged)?;
            if let Err(failure) = fs::remove_file(&path) {
                fs::rename(&staged, &sidecar)?;
                return Err(failure.into());
            }
        }
        (None, None) => {}
    }
    Ok(())
}

fn write_bytes(staged: &mut tempfile::NamedTempFile, bytes: &[u8]) -> Result<(), AssetError> {
    if bytes.len() > MAX_PREFAB_BYTES {
        return Err(error("Prefab source is too large."));
    }
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    Ok(())
}

#[test]
fn observing_a_captured_prefab_leaves_the_project_lock_absent() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("Assets")).unwrap();
    let source = "Assets/Door.prefab";
    let path = root.join(source);
    let bytes = b"captured prefab bytes";
    fs::write(&path, bytes).unwrap();
    write_metadata(&sidecar_path(&path), None, &[metadata("door".into())]).unwrap();

    verify_project_prefab_read_only(root, source, "door", bytes).unwrap();
    assert!(!root.join(".rot-assets.lock").exists());
    fs::write(&path, b"modified prefab bytes").unwrap();
    assert!(verify_project_prefab_read_only(root, source, "door", bytes).is_err());
    assert!(!root.join(".rot-assets.lock").exists());
}

#[test]
fn prefab_attachment_sidecar_requires_one_matching_prefab_id() {
    verify_project_prefab_sidecar("door", br#"{"id":"door"}"#).unwrap();
    for bytes in [
        br#"{"id":"gate"}"#.as_slice(),
        br#"{"id":"door","texture_max_size":512}"#,
        br#"{"imports":[{"id":"door"},{"id":"gate"}]}"#,
    ] {
        assert!(verify_project_prefab_sidecar("door", bytes).is_err());
    }
}
