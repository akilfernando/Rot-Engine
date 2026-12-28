//! The bytes of a save file, and what a project decides about its saves.
//!
//! A project that sets nothing writes the first format, unchanged since it
//! was introduced: `{"format":"rot-save","version":1,"data":{...}}`. A slot
//! with a Save Version above 1 is written in the second:
//! `{"format":"rot-save","version":2,"save_version":3,"data":{...}}`. Builds
//! that only know the first treat the second as damaged, so it is written
//! only when a slot needs it.
//!
//! With Notice Edited Saves on, the second format also holds a check value
//! over the slot's data exactly as stored. It notices a file changed by
//! hand. It is not security: its key ships inside the game.
use crate::save_data::{SaveMap, MAX_SAVE_BYTES};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::io::{self, ErrorKind, Write};

const FORMAT: &str = "rot-save";
/// What the first format puts before a slot's data; `}` follows the data.
const FIRST_HEAD: &str = r#"{"format":"rot-save","version":1,"data":"#;
/// The most bytes a slot's data takes. It is measured with the first
/// format's fields, so a slot that fits one format fits the other.
const MAX_DATA_BYTES: usize = MAX_SAVE_BYTES - FIRST_HEAD.len() - 1;
/// The largest file read: the second format's fields are longer.
pub(crate) const MAX_FILE_BYTES: usize = MAX_SAVE_BYTES + 256;
/// The Save Version of a file that does not name one.
pub const FIRST_SAVE_VERSION: u32 = 1;
/// The largest Save Version a project can set.
pub const MAX_SAVE_VERSION: u32 = 1_000_000;
/// The longest Save Key, in bytes.
pub const MAX_SAVE_KEY_BYTES: usize = 128;

/// Project Settings for save data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveSettings {
    /// The number each save records, which `host.save.on_upgrade` compares.
    #[serde(default = "first", skip_serializing_if = "is_first")]
    pub version: u32,
    /// Write a check value with each save and compare it when reading.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notice_edits: bool,
    /// Text mixed into the check value's key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
}

fn first() -> u32 {
    FIRST_SAVE_VERSION
}

fn is_first(version: &u32) -> bool {
    *version == FIRST_SAVE_VERSION
}

impl Default for SaveSettings {
    fn default() -> Self {
        Self {
            version: FIRST_SAVE_VERSION,
            notice_edits: false,
            key: String::new(),
        }
    }
}

impl SaveSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(FIRST_SAVE_VERSION..=MAX_SAVE_VERSION).contains(&self.version) {
            return Err(format!(
                "Save version must be a whole number from {FIRST_SAVE_VERSION} to {MAX_SAVE_VERSION}."
            ));
        }
        if self.key.len() > MAX_SAVE_KEY_BYTES || self.key.chars().any(char::is_control) {
            return Err(format!(
                "Save key must be at most {MAX_SAVE_KEY_BYTES} UTF-8 bytes without controls."
            ));
        }
        Ok(())
    }

    /// What a store of this project's saves follows. `game` is the name its
    /// save folder has, which is part of the check value's key.
    pub fn rules(&self, game: &str) -> SaveRules {
        SaveRules {
            version: self.version.max(FIRST_SAVE_VERSION),
            check: self.notice_edits.then(|| CheckKey::new(game, &self.key)),
        }
    }
}

/// How a store writes and reads a project's slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveRules {
    /// The project's Save Version, which a new slot is written with.
    pub version: u32,
    /// Set while the project notices edited saves.
    check: Option<CheckKey>,
}

impl Default for SaveRules {
    fn default() -> Self {
        SaveSettings::default().rules("")
    }
}

/// What a project's check values are made with.
#[derive(Clone, Debug, PartialEq, Eq)]
struct CheckKey([u8; 32]);

/// Hash each part after its length, so parts cannot run into each other.
fn digest(purpose: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in [purpose.as_bytes()].iter().chain(parts) {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

impl CheckKey {
    fn new(game: &str, key: &str) -> Self {
        Self(digest("rot-save-key 1", &[game.as_bytes(), key.as_bytes()]))
    }

    /// The check value of a slot's data as it is stored.
    fn value(&self, version: u32, data: &[u8]) -> String {
        let digest = digest("rot-save-check 1", &[&self.0, &version.to_le_bytes(), data]);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// A slot read from a valid file.
pub(crate) struct Decoded {
    pub data: SaveMap,
    pub version: u32,
    /// The file has a check value and it does not match the data.
    pub edited: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    format: String,
    version: u32,
    #[serde(default, deserialize_with = "present")]
    save_version: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    check: Option<String>,
    data: T,
}

/// A field that is there holds a value: `null` is not an absent field.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// The slot in a file's bytes, or `None` for a damaged file.
pub(crate) fn decode(bytes: &[u8], rules: &SaveRules) -> Option<Decoded> {
    let value = crate::strict_json::parse(bytes).ok()?;
    let file: Envelope<SaveMap> = serde_json::from_value(value).ok()?;
    let known = match file.version {
        1 => file.save_version.is_none() && file.check.is_none(),
        2 => true,
        _ => false,
    };
    if !known || file.format != FORMAT {
        return None;
    }
    let version = file
        .save_version
        .unwrap_or(FIRST_SAVE_VERSION)
        .max(FIRST_SAVE_VERSION);
    let edited = match (&rules.check, &file.check) {
        (Some(key), Some(check)) => {
            let stored: Envelope<&RawValue> = serde_json::from_slice(bytes).ok()?;
            key.value(version, stored.data.get().as_bytes()) != *check
        }
        _ => false,
    };
    Some(Decoded {
        data: file.data,
        version,
        edited,
    })
}

/// A slot's file, in the first format when nothing asks for the second.
pub(crate) fn encode(data: &SaveMap, version: u32, rules: &SaveRules) -> io::Result<Vec<u8>> {
    if version == FIRST_SAVE_VERSION && rules.check.is_none() {
        let mut output = FIRST_HEAD.as_bytes().to_vec();
        write_data(data, &mut output)?;
        output.push(b'}');
        return Ok(output);
    }
    let mut output = format!(r#"{{"format":"{FORMAT}","version":2"#).into_bytes();
    if version != FIRST_SAVE_VERSION {
        write!(output, r#","save_version":{version}"#)?;
    }
    // The check value goes before the data it is made from, so leave room.
    let check_at = rules
        .check
        .is_some()
        .then(|| output.len() + r#","check":""#.len());
    if check_at.is_some() {
        write!(output, r#","check":"{:064}""#, 0)?;
    }
    output.extend_from_slice(br#","data":"#);
    let data_at = output.len();
    write_data(data, &mut output)?;
    if let (Some(key), Some(at)) = (&rules.check, check_at) {
        let value = key.value(version, &output[data_at..]);
        output[at..at + value.len()].copy_from_slice(value.as_bytes());
    }
    output.push(b'}');
    Ok(output)
}

/// Enforce the slot limit without building the file.
pub fn validate_size(data: &SaveMap) -> io::Result<()> {
    write_data(data, io::sink())
}

fn write_data(data: &SaveMap, output: impl Write) -> io::Result<()> {
    struct Limited<W> {
        output: W,
        remaining: usize,
    }
    impl<W: Write> Write for Limited<W> {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.remaining {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "save slot exceeds 16 MiB",
                ));
            }
            let written = self.output.write(bytes)?;
            self.remaining -= written;
            Ok(written)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.output.flush()
        }
    }
    let output = Limited {
        output,
        remaining: MAX_DATA_BYTES,
    };
    serde_json::to_writer(output, data)
        .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
}
