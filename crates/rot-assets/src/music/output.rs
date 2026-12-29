use super::{valid_id, write_vlq, Score};
use crate::audio::MAX_SOUND_SOURCE_BYTES;
use crate::{hex_hash, lock, read_bounded, reject_symlink, SoundBeat};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub const STALE_SCORE: &str = "The score changed on disk. Reopen it before saving or exporting.";
pub const STALE_OUTPUT: &str =
    "The output belongs to another source or changed outside Music Composer. Choose another name.";
pub const MISSING_SCORE: &str = "The score was not found.";
pub const SCORE_EXISTS: &str = "A score with that name already exists.";
pub const CANCELLED: &str = "The music operation was cancelled.";
const SCORE_BYTES: usize = 2 * 1024 * 1024;
const MIDI_BYTES: usize = 8 * 1024 * 1024;
const MARK_BYTES: usize = 512;
const STAMP_FORMAT: &str = "rot-music-output";
const SCORE_EXTENSION: &str = "rotsong";

#[derive(Clone, Debug)]
pub struct ScoreDocument {
    pub id: String,
    pub score: Score,
    /// SHA-256 of the saved score bytes, including formatting edits.
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportReceipt {
    pub source: String,
    pub score_digest: String,
    pub output_digest: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Sound,
    Midi,
}

impl ExportKind {
    fn target(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Sound => ("Assets", "wav", MAX_SOUND_SOURCE_BYTES),
            Self::Midi => ("Music", "mid", MIDI_BYTES),
        }
    }
}

fn digest(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    hex_hash(hash.finalize().into())
}

fn check_name(id: &str) -> Result<(), String> {
    let upper = id.to_ascii_uppercase();
    let device = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|suffix| suffix.len() == 1 && suffix.as_bytes()[0].is_ascii_digit());
    if !valid_id(id) || device || matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return Err(
            "Use 1–80 ASCII letters, digits, hyphens or underscores in a score or output name."
                .into(),
        );
    }
    Ok(())
}

fn project_root(root: &Path) -> Result<PathBuf, String> {
    let root = fs::canonicalize(root).map_err(|error| error.to_string())?;
    if !root.is_dir() {
        return Err("Select a project directory first.".into());
    }
    Ok(root)
}

fn folder(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = root.join(relative);
    reject_symlink(&path).map_err(|error| error.to_string())?;
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.is_dir() => {
            Err(format!("{relative} must be a project directory."))
        }
        Ok(_) => Ok(path),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(path),
        Err(error) => Err(error.to_string()),
    }
}

fn read_optional(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, String> {
    reject_symlink(path).map_err(|error| error.to_string())?;
    match fs::symlink_metadata(path) {
        Ok(_) => read_bounded(path, limit)
            .map(Some)
            .map_err(|error| error.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

fn ensure_folder(path: &Path) -> Result<(), String> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            reject_symlink(path).map_err(|error| error.to_string())?;
            if path.is_dir() {
                return Ok(());
            }
            Err(error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn write_checked(
    root: &Path,
    dir: &Path,
    path: &Path,
    bytes: &[u8],
    validate: impl FnOnce() -> Result<bool, String>,
    admit: impl FnOnce() -> bool,
) -> Result<(), String> {
    let parent = if dir.exists() { dir } else { root };
    let mut staged = tempfile::Builder::new()
        .prefix(".rot-composer-")
        .tempfile_in(parent)
        .map_err(|error| error.to_string())?;
    staged
        .write_all(bytes)
        .and_then(|()| staged.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    let replace = validate()?;
    if !admit() {
        return Err(CANCELLED.into());
    }
    ensure_folder(dir)?;
    reject_symlink(path).map_err(|error| error.to_string())?;
    let result = if replace {
        staged.persist(path)
    } else {
        staged.persist_noclobber(path)
    };
    result.map(|_| ()).map_err(|error| error.to_string())
}

pub fn list_scores(root: &Path) -> Result<Vec<String>, String> {
    let root = project_root(root)?;
    let dir = folder(&root, "Music")?;
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut result = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| error.to_string())?;
        let file_type = entry.file_type().map_err(|error| error.to_string())?;
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name();
        if let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".rotsong")) {
            if check_name(id).is_ok() {
                result.push(id.into());
            }
        }
    }
    result.sort_unstable();
    Ok(result)
}

pub fn load_score(root: &Path, id: &str) -> Result<ScoreDocument, String> {
    check_name(id)?;
    let root = project_root(root)?;
    let file = folder(&root, "Music")?.join(format!("{id}.{SCORE_EXTENSION}"));
    let bytes = read_optional(&file, SCORE_BYTES)?.ok_or(MISSING_SCORE)?;
    let score: Score = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    score.compile()?;
    Ok(ScoreDocument {
        id: id.into(),
        score,
        digest: digest(&[&bytes]),
    })
}

pub fn save_score(
    root: &Path,
    id: &str,
    score: &Score,
    expected_digest: Option<&str>,
) -> Result<ScoreDocument, String> {
    save_score_if(root, id, score, expected_digest, || true)
}

pub fn save_score_if(
    root: &Path,
    id: &str,
    score: &Score,
    expected_digest: Option<&str>,
    admit: impl FnOnce() -> bool,
) -> Result<ScoreDocument, String> {
    check_name(id)?;
    score.compile()?;
    let mut bytes = serde_json::to_vec_pretty(score).map_err(|error| error.to_string())?;
    bytes.push(b'\n');
    if bytes.len() > SCORE_BYTES {
        return Err("The score exceeds the editable file size limit.".into());
    }
    let root = project_root(root)?;
    let _lock = lock(&root).map_err(|error| error.to_string())?;
    let dir = folder(&root, "Music")?;
    let file = dir.join(format!("{id}.{SCORE_EXTENSION}"));
    write_checked(
        &root,
        &dir,
        &file,
        &bytes,
        || {
            check_score(&file, expected_digest)?;
            Ok(expected_digest.is_some())
        },
        admit,
    )?;
    Ok(ScoreDocument {
        id: id.into(),
        score: score.clone(),
        digest: digest(&[&bytes]),
    })
}

fn check_score(file: &Path, expected_digest: Option<&str>) -> Result<(), String> {
    match expected_digest {
        Some(expected) => {
            guarded_score_bytes(file, expected)?;
        }
        None if exists(file)? => return Err(SCORE_EXISTS.into()),
        None => {}
    }
    Ok(())
}

fn guarded_score_bytes(file: &Path, expected_digest: &str) -> Result<Vec<u8>, String> {
    let bytes = read_optional(file, SCORE_BYTES)
        .map_err(|_| STALE_SCORE)?
        .ok_or(STALE_SCORE)?;
    if digest(&[&bytes]) != expected_digest {
        return Err(STALE_SCORE.into());
    }
    Ok(bytes)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputStamp {
    format: String,
    score_id: String,
    score_digest: String,
    content_digest: String,
}

impl OutputStamp {
    fn attach(&self, kind: ExportKind, file: &mut Vec<u8>) -> Result<(), String> {
        let metadata = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        assert!(metadata.len() <= MARK_BYTES);
        match kind {
            // RIFF permits ancillary chunks. PCM and importer metadata are unchanged.
            ExportKind::Sound => {
                file.extend_from_slice(b"rtSC");
                file.extend_from_slice(&(metadata.len() as u32).to_le_bytes());
                file.extend_from_slice(&metadata);
                if metadata.len() % 2 != 0 {
                    file.push(0);
                }
                let riff_size = (file.len() as u32 - 8).to_le_bytes();
                file[4..8].copy_from_slice(&riff_size);
            }
            // A text meta event at delta zero is valid in a standard Type 0 file.
            ExportKind::Midi => {
                let mut event = vec![0, 0xff, 0x01];
                write_vlq(&mut event, metadata.len() as u64);
                event.extend_from_slice(&metadata);
                file.splice(22..22, event);
                let track_size = (file.len() as u32 - 22).to_be_bytes();
                file[18..22].copy_from_slice(&track_size);
            }
        }
        Ok(())
    }

    fn read(kind: ExportKind, file: &[u8]) -> Option<Self> {
        let (metadata, payload_digest) = match kind {
            ExportKind::Sound => {
                if file.get(..4)? != b"RIFF"
                    || file.get(8..12)? != b"WAVE"
                    || file.get(36..40)? != b"data"
                    || u32::from_le_bytes(file.get(4..8)?.try_into().ok()?) as usize + 8
                        != file.len()
                {
                    return None;
                }
                let pcm_bytes = u32::from_le_bytes(file.get(40..44)?.try_into().ok()?) as usize;
                let chunk = 44usize.checked_add(pcm_bytes)?;
                let data = file.get(chunk..)?;
                if data.get(..4)? != b"rtSC" {
                    return None;
                }
                let length = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
                if length > MARK_BYTES || data.len() != 8 + length.next_multiple_of(2) {
                    return None;
                }
                let canonical_size = (u32::try_from(chunk).ok()? - 8).to_le_bytes();
                let sum = digest(&[&file[..4], &canonical_size, &file[8..chunk]]);
                (&data[8..8 + length], sum)
            }
            ExportKind::Midi => {
                if file.get(..10)? != b"MThd\0\0\0\x06\0\0"
                    || file.get(14..18)? != b"MTrk"
                    || file.get(22..25)? != [0, 0xff, 0x01]
                    || u32::from_be_bytes(file.get(18..22)?.try_into().ok()?) as usize + 22
                        != file.len()
                {
                    return None;
                }
                let mut start = 25;
                let mut length = 0;
                let mut terminated = false;
                for _ in 0..2 {
                    let byte = *file.get(start)?;
                    start += 1;
                    length = (length << 7) | usize::from(byte & 0x7f);
                    if byte & 0x80 == 0 {
                        terminated = true;
                        break;
                    }
                }
                if !terminated || length > MARK_BYTES {
                    return None;
                }
                let end = start + length;
                let rest = file.get(end..)?;
                let canonical_size = u32::try_from(rest.len()).ok()?.to_be_bytes();
                let sum = digest(&[&file[..18], &canonical_size, rest]);
                (file.get(start..end)?, sum)
            }
        };
        let stamp: Self = serde_json::from_slice(metadata).ok()?;
        let ascii_hash =
            |hash: &str| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit());
        (stamp.format == STAMP_FORMAT
            && stamp.content_digest == payload_digest
            && ascii_hash(&stamp.score_digest))
        .then_some(stamp)
    }
}

fn owned_export(
    kind: ExportKind,
    score_id: &str,
    source: String,
    bytes: &[u8],
) -> Result<ExportReceipt, String> {
    let stamp = OutputStamp::read(kind, bytes)
        .filter(|stamp| stamp.score_id == score_id)
        .ok_or(STALE_OUTPUT)?;
    Ok(ExportReceipt {
        source,
        score_digest: stamp.score_digest,
        output_digest: digest(&[bytes]),
    })
}

pub fn inspect_export(
    root: &Path,
    score_id: &str,
    kind: ExportKind,
    output_id: &str,
) -> Result<Option<ExportReceipt>, String> {
    check_name(score_id)?;
    check_name(output_id)?;
    let root = project_root(root)?;
    let (folder_name, extension, limit) = kind.target();
    let dir = folder(&root, folder_name)?;
    let file = dir.join(format!("{output_id}.{extension}"));
    read_optional(&file, limit)?
        .map(|bytes| {
            owned_export(
                kind,
                score_id,
                format!("{folder_name}/{output_id}.{extension}"),
                &bytes,
            )
        })
        .transpose()
}

/// The beat of a sound rendered from a score of this project, while the
/// score is still the one it was rendered from.
pub(crate) fn rendered_beat(root: &Path, sound: &Path) -> Option<SoundBeat> {
    let bytes = read_optional(sound, MAX_SOUND_SOURCE_BYTES).ok()??;
    let stamp = OutputStamp::read(ExportKind::Sound, &bytes)?;
    let document = load_score(root, &stamp.score_id).ok()?;
    if document.digest != stamp.score_digest {
        return None;
    }
    document.score.compile().ok()?.beat()
}

pub fn publish_export(
    root: &Path,
    score_id: &str,
    expected_score_digest: &str,
    kind: ExportKind,
    output_id: &str,
    keep_running: impl Fn() -> bool,
) -> Result<ExportReceipt, String> {
    publish_export_if(
        root,
        score_id,
        expected_score_digest,
        kind,
        output_id,
        keep_running,
        || true,
    )
}

pub fn publish_export_if(
    root: &Path,
    score_id: &str,
    expected_score_digest: &str,
    kind: ExportKind,
    output_id: &str,
    keep_running: impl Fn() -> bool,
    admit: impl FnOnce() -> bool,
) -> Result<ExportReceipt, String> {
    check_name(score_id)?;
    check_name(output_id)?;
    let root = project_root(root)?;
    let score_file = folder(&root, "Music")?.join(format!("{score_id}.{SCORE_EXTENSION}"));
    if !keep_running() {
        return Err(CANCELLED.into());
    }
    let saved = guarded_score_bytes(&score_file, expected_score_digest)?;
    let score: Score = serde_json::from_slice(&saved).map_err(|error| error.to_string())?;
    let compiled = score.compile()?;
    let mut bytes = match kind {
        ExportKind::Sound => compiled.wav(&keep_running)?,
        ExportKind::Midi => compiled.midi()?,
    };
    let stamp = OutputStamp {
        format: STAMP_FORMAT.into(),
        score_id: score_id.into(),
        score_digest: expected_score_digest.into(),
        content_digest: digest(&[&bytes]),
    };
    stamp.attach(kind, &mut bytes)?;
    let output_digest = digest(&[&bytes]);
    let _lock = lock(&root).map_err(|error| error.to_string())?;
    let (folder_name, extension, limit) = kind.target();
    let dir = folder(&root, folder_name)?;
    let file = dir.join(format!("{output_id}.{extension}"));
    write_checked(
        &root,
        &dir,
        &file,
        &bytes,
        || {
            check_score(&score_file, Some(expected_score_digest))?;
            if let Some(existing) = read_optional(&file, limit).map_err(|_| STALE_OUTPUT)? {
                if OutputStamp::read(kind, &existing).is_none_or(|stamp| stamp.score_id != score_id)
                {
                    return Err(STALE_OUTPUT.into());
                }
                Ok(true)
            } else if kind == ExportKind::Sound
                && exists(&crate::project_files::sidecar_path(&file))?
            {
                Err(STALE_OUTPUT.into())
            } else {
                Ok(false)
            }
        },
        || keep_running() && admit(),
    )?;
    if kind == ExportKind::Sound {
        // The first import of a new file reads the beat with `rendered_beat`.
        crate::project_files::set_rendered_beat(&file, compiled.beat())
            .map_err(|error| error.to_string())?;
    }
    Ok(ExportReceipt {
        source: format!("{folder_name}/{output_id}.{extension}"),
        score_digest: expected_score_digest.into(),
        output_digest,
    })
}
