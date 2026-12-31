//! Labels in an asset's `.rotmeta` file, and one change to many files.
//!
//! A batch is planned and staged whole before the first file is replaced.
//! Every file is then compared with what was read and replaced in turn, and
//! the ones already replaced are put back if one fails. Each replacement is
//! a rename, so a process that dies in the middle leaves every file whole:
//! some with the new values and the rest with the old ones.
use super::*;
use std::path::Path;

/// Labels one asset can hold, and the bytes in one label.
pub const MAX_LABELS: usize = 8;
pub const MAX_LABEL_BYTES: usize = 32;
/// Imports one batch can change.
pub const MAX_IMPORT_EDITS: usize = 10_000;
/// Threads that read, check and stage a batch.
const STAGE_THREADS: usize = 8;

/// The form labels are compared and sorted by. It ignores case in every
/// script that has it; it does not fold accents or Unicode compositions.
pub fn label_key(label: &str) -> String {
    label.trim().to_lowercase()
}

/// Labels as a sidecar stores them: trimmed, one of each without regard to
/// case (the first as typed), and sorted. Refuses what a file cannot hold.
pub fn normalize_labels<'a>(
    labels: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<String>, AssetError> {
    let mut sorted = BTreeMap::new();
    for label in labels {
        let label = label.trim();
        check_label(label)?;
        sorted
            .entry(label_key(label))
            .or_insert_with(|| label.to_owned());
    }
    if sorted.len() > MAX_LABELS {
        return Err(error(format!(
            "An asset can have at most {MAX_LABELS} labels."
        )));
    }
    Ok(sorted.into_values().collect())
}

fn check_label(label: &str) -> Result<(), AssetError> {
    if label.is_empty() {
        return Err(error("A label needs at least one character."));
    }
    if label.len() > MAX_LABEL_BYTES {
        return Err(error(format!(
            "The label {label:?} is over {MAX_LABEL_BYTES} bytes."
        )));
    }
    // A search quotes a label that has a space.
    if label.chars().any(|c| c.is_control() || c == '"') {
        return Err(error(format!(
            "The label {label:?} has a quote or a control character."
        )));
    }
    Ok(())
}

/// The labels of a file a creator may have edited: any order and spacing,
/// but a repeated label is refused rather than dropped.
pub(super) fn checked_labels(labels: &[String]) -> Result<Vec<String>, AssetError> {
    let mut seen = BTreeSet::new();
    for label in labels {
        if !seen.insert(label_key(label)) {
            return Err(error(format!(
                "The label {:?} is listed twice. Labels ignore case.",
                label.trim()
            )));
        }
    }
    normalize_labels(labels.iter().map(String::as_str))
}

/// One kind of value a batch replaces in an asset's sidecar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportValue {
    Labels(Vec<String>),
    /// Empty for none.
    Address(String),
    Texture(TextureImportSettings),
    Sound(SoundImportSettings),
}

impl ImportValue {
    /// Whether the file has to be imported again. Labels and addresses only
    /// name it.
    pub fn changes_import(&self) -> bool {
        !matches!(self, Self::Labels(_) | Self::Address(_))
    }
}

/// A guarded change to one import: `source`'s sidecar must still hold
/// `before` for `id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportEdit {
    pub id: String,
    pub source: String,
    pub before: ImportValue,
    pub after: ImportValue,
}

struct StagedSidecar {
    source: String,
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
    staged: Option<tempfile::TempPath>,
}

/// The sidecars a batch replaced, with what they held before.
pub struct PublishedImports {
    files: Vec<StagedSidecar>,
}

impl PublishedImports {
    /// The changed files' sources, sorted, each once.
    pub fn sources(&self) -> impl ExactSizeIterator<Item = &str> {
        self.files.iter().map(|file| file.source.as_str())
    }
}

impl AssetStore {
    /// Every labelled import in `Assets/`, by asset ID. A sidecar that does
    /// not read is left out; the scan that imports it reports why.
    pub fn read_project_labels(&self) -> BTreeMap<String, Vec<String>> {
        self.read_project_notes().0
    }

    /// The labels of every labelled import and the addresses of the project,
    /// from one reading of the sidecars.
    pub fn read_project_notes(&self) -> (BTreeMap<String, Vec<String>>, ProjectAddresses) {
        let entries = self.noted_entries();
        let labelled = entries.iter().filter(|(_, entry)| !entry.labels.is_empty());
        let labels = labelled.map(|(_, entry)| (entry.id.clone(), entry.labels.clone()));
        (labels.collect(), ProjectAddresses::collect(entries))
    }

    /// Replace a value in every file of `edits`, or in none. `keep` is asked
    /// between files; once it says no, the files are as they were.
    pub fn publish_import_edits(
        &self,
        edits: &[ImportEdit],
        keep: &(dyn Fn() -> bool + Sync),
    ) -> Result<PublishedImports, AssetError> {
        self.publish_import_edits_with(edits, keep, &mut |staged, path| {
            staged.persist(path).map_err(|failure| failure.error)
        })
    }

    fn publish_import_edits_with(
        &self,
        edits: &[ImportEdit],
        keep: &(dyn Fn() -> bool + Sync),
        replace: &mut dyn FnMut(tempfile::TempPath, &Path) -> std::io::Result<()>,
    ) -> Result<PublishedImports, AssetError> {
        if edits.len() > MAX_IMPORT_EDITS {
            return Err(error(format!(
                "One change can cover at most {MAX_IMPORT_EDITS} assets."
            )));
        }
        // Two imports of one image share its sidecar.
        let mut by_source = BTreeMap::<&str, Vec<&ImportEdit>>::new();
        for edit in edits {
            by_source.entry(&edit.source).or_default().push(edit);
        }
        self.with_current_catalog(|| {
            self.check_address_edits(edits)?;
            let sources: Vec<_> = by_source.into_iter().collect();
            let mut files = self.stage_sidecars(&sources, keep)?;
            let mut done = 0;
            let mut failure = None;
            for file in &mut files {
                let result = if keep() {
                    replace_sidecar(file, replace)
                } else {
                    Err(cancelled())
                };
                if let Err(error) = result {
                    failure = Some(error);
                    break;
                }
                done += 1;
            }
            match failure {
                None => Ok(PublishedImports { files }),
                Some(failure) => Err(put_back(&files[..done], &failure)),
            }
        })
    }

    /// Put back every file a batch replaced, as a cancel does. A file that
    /// changed since is left alone and named.
    pub fn restore_import_edits(&self, published: &PublishedImports) -> Result<(), AssetError> {
        self.with_current_catalog(|| match put_back_files(&published.files) {
            failed if failed.is_empty() => Ok(()),
            failed => Err(error(left_changed(&failed))),
        })
    }

    /// Adopt one source's sidecar after a batch replaced it, as the project
    /// scan would. The caller scans the project once for the whole batch.
    /// When `active` turns false on the way, the error says cancelled,
    /// whichever step gave up.
    pub fn reimport_project_source(
        &mut self,
        source: &str,
        active: impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        self.reimport_source(source, &active)
            .map_err(|error| if active() { error } else { cancelled() })
    }

    fn reimport_source(
        &mut self,
        source: &str,
        active: &impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        let importer =
            Importer::from_path(source).ok_or_else(|| error("Unsupported asset source."))?;
        let metadata = load_metadata(&sidecar_path(&confined_path(&self.root, source, false)?))?;
        let issues = self.reconcile_source(
            source,
            importer,
            Some(metadata),
            &BTreeMap::new(),
            Reconcile::Changed,
            &mut FirstImports::default(),
            active,
        )?;
        match issues.first() {
            Some(issue) => Err(error(issue.to_string())),
            None => Ok(()),
        }
    }

    fn stage_sidecars(
        &self,
        sources: &[(&str, Vec<&ImportEdit>)],
        keep: &(dyn Fn() -> bool + Sync),
    ) -> Result<Vec<StagedSidecar>, AssetError> {
        let stage = |sources: &[(&str, Vec<&ImportEdit>)]| {
            sources
                .iter()
                .map(|(source, edits)| {
                    if keep() {
                        self.stage_sidecar(source, edits)
                    } else {
                        Err(cancelled())
                    }
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(STAGE_THREADS);
        if sources.len() < 2 * threads {
            return stage(sources);
        }
        // Most of the time goes to waiting for the disk to keep each staged
        // file, and to hashing the sources.
        let parts = std::thread::scope(|scope| {
            sources
                .chunks(sources.len().div_ceil(threads))
                .map(|part| scope.spawn(move || stage(part)))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|part| {
                    part.join()
                        .unwrap_or_else(|_| Err(error("Checking the files stopped.")))
                })
                .collect::<Result<Vec<_>, _>>()
        })?;
        Ok(parts.into_iter().flatten().collect())
    }

    fn stage_sidecar(
        &self,
        source: &str,
        edits: &[&ImportEdit],
    ) -> Result<StagedSidecar, AssetError> {
        let named = |failure: AssetError| error(format!("{source}: {failure}"));
        if !source.starts_with("Assets/") {
            return Err(named(error("only a file in Assets keeps its own settings")));
        }
        let importer = Importer::from_path(source);
        let path = sidecar_path(&confined_path(&self.root, source, false)?);
        let before = read_bounded(&path, MAX_PROJECT_SIDECAR_BYTES).map_err(named)?;
        let mut entries = parse_metadata(&before).map_err(named)?;
        let mut hashed = false;
        for edit in edits {
            let entry = entries
                .iter_mut()
                .find(|entry| entry.id == edit.id)
                .ok_or_else(|| named(changed_on_disk()))?;
            let kind = match edit.after {
                ImportValue::Labels(_) | ImportValue::Address(_) => None,
                ImportValue::Texture(_) => Some(AssetKind::Texture),
                ImportValue::Sound(_) => Some(AssetKind::Sound),
            };
            if let Some(kind) = kind {
                let record = self
                    .registry
                    .assets
                    .get(&edit.id)
                    .filter(|record| record.kind == kind && record.source == source)
                    .ok_or_else(|| named(error("the asset moved or was removed")))?;
                // The settings describe the bytes the creator sees.
                if !hashed {
                    let current = super::super::source_hash(&self.root, source, kind);
                    if record.hash.is_none() || current.ok() != record.hash {
                        return Err(named(error("the file changed; refresh Assets and retry")));
                    }
                    hashed = true;
                }
                if settings(kind, entry)?.1 != record.texture_role {
                    return Err(named(changed_on_disk()));
                }
            }
            apply_value(entry, &edit.before, &edit.after).map_err(named)?;
        }
        if let Some(importer) = importer {
            self.verify_sidecar(source, importer, &entries, &BTreeMap::new())
                .map_err(named)?;
        }
        let after = encode_metadata(&entries).map_err(named)?;
        let parent = path
            .parent()
            .ok_or_else(|| error("Missing asset directory."))?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        staged.write_all(&after)?;
        staged.as_file().sync_all()?;
        Ok(StagedSidecar {
            source: source.to_owned(),
            path,
            before,
            after,
            // Closes the handle: a batch can be larger than the open file limit.
            staged: Some(staged.into_temp_path()),
        })
    }

    pub(super) fn sidecar_entries(&self, source: &str) -> Vec<Metadata> {
        confined_path(&self.root, source, false)
            .and_then(|path| load_metadata(&sidecar_path(&path)))
            .unwrap_or_default()
    }

    /// A material, prefab, clip or other JSON file has no catalog entry: its
    /// copy gets a new ID from the scan. Keep the labels of a labelled one.
    /// The address stays with the original.
    pub(super) fn duplicate_labels(
        &self,
        source: &str,
        target: &str,
        active: impl Fn() -> bool,
    ) -> Result<(), AssetError> {
        let mut entries = self.sidecar_entries(source);
        let [entry] = &mut entries[..] else {
            return Ok(());
        };
        if entry.labels.is_empty() || Importer::from_path(source).is_some() {
            return Ok(());
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let hash = digest(format!("{stamp}/{target}").as_bytes());
        entry.id = format!("asset-{hash}");
        entry.address.clear();
        let path = sidecar_path(&confined_path(&self.root, target, false)?);
        self.with_current_catalog(|| {
            if !active() {
                return Err(error("Project closed during duplication."));
            }
            write_metadata(&path, None, &entries)
        })
    }
}

fn changed_on_disk() -> AssetError {
    error("its .rotmeta file changed on disk; refresh Assets and retry")
}

pub(super) fn cancelled() -> AssetError {
    error("Cancelled.")
}

fn apply_value(
    entry: &mut Metadata,
    before: &ImportValue,
    after: &ImportValue,
) -> Result<(), AssetError> {
    let current = match before {
        ImportValue::Labels(before) => entry.labels == *before,
        ImportValue::Address(before) => entry.address == *before,
        ImportValue::Texture(before) => entry.texture_settings() == before.normalized(),
        ImportValue::Sound(before) => entry.sound_settings() == *before,
    };
    if !current {
        return Err(changed_on_disk());
    }
    match (before, after) {
        (ImportValue::Labels(_), ImportValue::Labels(after)) => {
            entry.labels = normalize_labels(after.iter().map(String::as_str))?;
        }
        (ImportValue::Address(_), ImportValue::Address(after)) => {
            entry.address = match after.as_str() {
                "" => String::new(),
                address => checked_address(address)?,
            };
        }
        (ImportValue::Texture(_), ImportValue::Texture(after)) => {
            after.validate()?;
            entry.set_texture_settings(*after);
        }
        (ImportValue::Sound(_), ImportValue::Sound(after)) => {
            entry.sound_load_type = after.load_type;
            if let Some(beat) = &after.beat {
                beat.validate()?;
            }
            entry.sound_encoding = after.encoding;
            entry.sound_beat = after.beat;
        }
        _ => return Err(error("One change cannot replace one kind with another.")),
    }
    Ok(())
}

fn replace_sidecar(
    file: &mut StagedSidecar,
    replace: &mut dyn FnMut(tempfile::TempPath, &Path) -> std::io::Result<()>,
) -> Result<(), AssetError> {
    let named = |failure: AssetError| error(format!("{}: {failure}", file.source));
    if read_bounded(&file.path, MAX_PROJECT_SIDECAR_BYTES).map_err(named)? != file.before {
        return Err(named(changed_on_disk()));
    }
    let staged = file
        .staged
        .take()
        .ok_or_else(|| error("The staged file is gone."))?;
    replace(staged, &file.path).map_err(|failure| named(failure.into()))
}

/// Put back what a batch replaced, newest first. Returns the sources that
/// could not be: another program changed them, or they cannot be written.
fn put_back_files(files: &[StagedSidecar]) -> Vec<&str> {
    let mut failed = Vec::new();
    for file in files.iter().rev() {
        let restored = read_bounded(&file.path, MAX_PROJECT_SIDECAR_BYTES)
            .is_ok_and(|current| current == file.after)
            && file.path.parent().is_some_and(|parent| {
                super::super::atomic_write(parent, &file.path, &file.before).is_ok()
            });
        if !restored {
            failed.push(file.source.as_str());
        }
    }
    failed
}

fn left_changed(failed: &[&str]) -> String {
    format!(
        "{} could not be put back and keep the new values: {}",
        failed.len(),
        failed.join(", ")
    )
}

fn put_back(files: &[StagedSidecar], failure: &AssetError) -> AssetError {
    let failed = put_back_files(files);
    if failed.is_empty() {
        error(failure.to_string())
    } else {
        error(format!("{failure} {}", left_changed(&failed)))
    }
}

#[cfg(test)]
#[path = "project_edits_tests.rs"]
mod tests;
