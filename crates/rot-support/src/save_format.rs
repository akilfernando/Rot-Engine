//! The bytes of a save file, and what a project decides about its saves.
//!
//! A project that sets nothing writes the first format, unchanged since it
//! was introduced: `{"format":"rot-save","version":1,"data":{...}}`. A slot
//! with a Save Version above 1 is written in the second:
//! `{"format":"rot-save","version":2,"save_version":3,"data":{...}}`. Builds
//! that only know the first treat the second as damaged, so it is written
//! only when a slot needs it.
use crate::save_data::{SaveMap, MAX_SAVE_BYTES};
use serde::{Deserialize, Deserializer, Serialize};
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

/// Project Settings for save data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveSettings {
    /// The number each save records, which `host.save.on_upgrade` compares.
    #[serde(default = "first", skip_serializing_if = "is_first")]
    pub version: u32,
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
        Ok(())
    }

    /// What a store of this project's saves follows.
    pub fn rules(&self) -> SaveRules {
        SaveRules {
            version: self.version.max(FIRST_SAVE_VERSION),
        }
    }
}

/// How a store writes and reads a project's slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveRules {
    /// The project's Save Version, which a new slot is written with.
    pub version: u32,
}

impl Default for SaveRules {
    fn default() -> Self {
        SaveSettings::default().rules()
    }
}

/// A slot read from a valid file.
pub(crate) struct Decoded {
    pub data: SaveMap,
    pub version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    format: String,
    version: u32,
    #[serde(default, deserialize_with = "present")]
    save_version: Option<u32>,
    data: T,
}

/// A field that is there holds a value: `null` is not an absent field.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// The slot in a file's bytes, or `None` for a damaged file.
pub(crate) fn decode(bytes: &[u8]) -> Option<Decoded> {
    let value = crate::strict_json::parse(bytes).ok()?;
    let file: Envelope<SaveMap> = serde_json::from_value(value).ok()?;
    let known = match file.version {
        1 => file.save_version.is_none(),
        2 => true,
        _ => false,
    };
    (known && file.format == FORMAT).then(|| Decoded {
        data: file.data,
        version: file
            .save_version
            .unwrap_or(FIRST_SAVE_VERSION)
            .max(FIRST_SAVE_VERSION),
    })
}

/// A slot's file, in the first format when nothing asks for the second.
pub(crate) fn encode(data: &SaveMap, version: u32) -> io::Result<Vec<u8>> {
    let mut output = if version == FIRST_SAVE_VERSION {
        FIRST_HEAD.as_bytes().to_vec()
    } else {
        format!(r#"{{"format":"{FORMAT}","version":2,"save_version":{version},"data":"#)
            .into_bytes()
    };
    write_data(data, &mut output)?;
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
