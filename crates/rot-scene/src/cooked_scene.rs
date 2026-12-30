//! Portable player scene blobs. The authoring schema supplies field names and
//! defaults through Serde, but the payload stores binary values directly.

use crate::component_scene::ComponentScene;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

pub const EXTENSION: &str = "rotscene";
pub const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_ALLOCATED: usize = 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 128;
const MAGIC: &[u8; 8] = b"ROTSCENE";
const HEADER: usize = 8 + 4 + 8 + 3 * 32;
const PAYLOAD: usize = HEADER + 32;

#[derive(Clone, Copy)]
pub struct Identity {
    pub source: [u8; 32],
    pub settings: [u8; 32],
    pub dependencies: [u8; 32],
}

impl Identity {
    pub fn key(self) -> [u8; 32] {
        Sha256::digest(self.header(0)).into()
    }

    fn header(self, payload_size: usize) -> [u8; HEADER] {
        let mut bytes = [0; HEADER];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..12].copy_from_slice(&VERSION.to_le_bytes());
        bytes[12..20].copy_from_slice(&(payload_size as u64).to_le_bytes());
        bytes[20..52].copy_from_slice(&self.source);
        bytes[52..84].copy_from_slice(&self.settings);
        bytes[84..116].copy_from_slice(&self.dependencies);
        bytes
    }
}

fn checksum(bytes: &[u8]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(&bytes[..HEADER]);
    digest.update(&bytes[PAYLOAD..]);
    digest.finalize().into()
}

/// What a player starts from. The Hierarchy's folders are the editor's and
/// are left out, whatever scene is given.
pub fn encode(scene: &ComponentScene, identity: Identity) -> Result<Vec<u8>, String> {
    scene.validate().map_err(|error| error.to_string())?;
    let mut value = serde_json::to_value(scene).map_err(|error| error.to_string())?;
    if let Value::Object(fields) = &mut value {
        fields.remove("folders");
    }
    let mut writer = Writer {
        bytes: vec![0; PAYLOAD],
        allocation: 0,
    };
    writer.value(&value, 0)?;
    let size = writer.bytes.len() - PAYLOAD;
    writer.bytes[..HEADER].copy_from_slice(&identity.header(size));
    let checksum = checksum(&writer.bytes);
    writer.bytes[HEADER..PAYLOAD].copy_from_slice(&checksum);
    Ok(writer.bytes)
}

/// Verify the envelope before decoding or trusting a candidate cache hit.
pub fn verify(bytes: &[u8], expected: Option<Identity>) -> Result<(), String> {
    if !(PAYLOAD..=MAX_BYTES).contains(&bytes.len()) {
        return Err("invalid cooked scene size".into());
    }
    if &bytes[..8] != MAGIC || bytes[8..12] != VERSION.to_le_bytes() {
        return Err("invalid cooked scene magic or version".into());
    }
    let size = bytes.len() - PAYLOAD;
    if bytes[12..20] != (size as u64).to_le_bytes() {
        return Err("invalid cooked scene payload length".into());
    }
    if expected.is_some_and(|identity| bytes[..HEADER] != identity.header(size)) {
        return Err("cooked scene cache identity does not match".into());
    }
    if bytes[HEADER..PAYLOAD] != checksum(bytes) {
        return Err("cooked scene checksum does not match".into());
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Result<Box<ComponentScene>, String> {
    verify(bytes, None)?;
    let mut reader = Reader {
        bytes: &bytes[PAYLOAD..],
        allocation: 0,
    };
    let value = reader.value(0)?;
    if !reader.bytes.is_empty() {
        return Err("trailing data after cooked scene".into());
    }
    serde_json::from_value(value).map_err(|error| error.to_string())
}

fn depth_check(depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err("cooked scene nesting exceeds the depth limit".into());
    }
    Ok(())
}

fn account(allocation: &mut usize, amount: usize) -> Result<(), String> {
    *allocation = allocation.saturating_add(amount);
    if *allocation > MAX_ALLOCATED {
        return Err("cooked scene exceeds the decoded memory limit".into());
    }
    Ok(())
}

// Includes conservative container overhead in addition to the value itself.
const ARRAY_ITEM: usize = 2 * std::mem::size_of::<Value>();
const MAP_ITEM: usize = 3 * (std::mem::size_of::<String>() + std::mem::size_of::<Value>());

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const SIGNED: u8 = 3;
const UNSIGNED: u8 = 4;
const FLOAT: u8 = 5;
const STRING: u8 = 6;
const ARRAY: u8 = 7;
const MAP: u8 = 8;

struct Writer {
    bytes: Vec<u8>,
    allocation: usize,
}

impl Writer {
    fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        if self.bytes.len().saturating_add(bytes.len()) > MAX_BYTES {
            return Err("cooked scene exceeds the file size limit".into());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn count(&mut self, count: usize, estimate: usize) -> Result<(), String> {
        account(&mut self.allocation, count.saturating_mul(estimate))?;
        let count = u32::try_from(count).map_err(|_| "cooked scene count exceeds u32")?;
        self.write(&count.to_le_bytes())
    }

    fn string(&mut self, text: &str) -> Result<(), String> {
        self.count(text.len(), 1)?;
        self.write(text.as_bytes())
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<(), String> {
        depth_check(depth)?;
        match value {
            Value::Null => self.write(&[NULL]),
            Value::Bool(false) => self.write(&[FALSE]),
            Value::Bool(true) => self.write(&[TRUE]),
            Value::Number(number) => {
                if let Some(i) = number.as_u64() {
                    self.write(&[UNSIGNED])?;
                    self.write(&i.to_le_bytes())
                } else if let Some(i) = number.as_i64() {
                    self.write(&[SIGNED])?;
                    self.write(&i.to_le_bytes())
                } else {
                    let f = number.as_f64().ok_or("invalid cooked scene number")?;
                    self.write(&[FLOAT])?;
                    self.write(&f.to_le_bytes())
                }
            }
            Value::String(text) => {
                self.write(&[STRING])?;
                self.string(text)
            }
            Value::Array(items) => {
                self.write(&[ARRAY])?;
                self.count(items.len(), ARRAY_ITEM)?;
                for item in items {
                    self.value(item, depth + 1)?;
                }
                Ok(())
            }
            Value::Object(fields) => {
                self.write(&[MAP])?;
                self.count(fields.len(), MAP_ITEM)?;
                for (key, item) in fields {
                    self.string(key)?;
                    self.value(item, depth + 1)?;
                }
                Ok(())
            }
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    allocation: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self
            .bytes
            .split_at_checked(count)
            .ok_or("truncated cooked scene payload")?;
        self.bytes = rest;
        Ok(head)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], String> {
        Ok(self.take(N)?.try_into().expect("fixed-size read"))
    }

    fn count(&mut self, minimum: usize, estimate: usize) -> Result<usize, String> {
        let count = u32::from_le_bytes(self.fixed()?) as usize;
        if count > self.bytes.len() / minimum {
            return Err("cooked scene count exceeds remaining payload".into());
        }
        account(&mut self.allocation, count.saturating_mul(estimate))?;
        Ok(count)
    }

    fn string(&mut self) -> Result<String, String> {
        let length = self.count(1, 1)?;
        let text =
            std::str::from_utf8(self.take(length)?).map_err(|_| "invalid UTF-8 in cooked scene")?;
        Ok(text.to_owned())
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        depth_check(depth)?;
        match self.fixed::<1>()?[0] {
            NULL => Ok(Value::Null),
            FALSE => Ok(Value::Bool(false)),
            TRUE => Ok(Value::Bool(true)),
            SIGNED => Ok(Value::Number(i64::from_le_bytes(self.fixed()?).into())),
            UNSIGNED => Ok(Value::Number(u64::from_le_bytes(self.fixed()?).into())),
            FLOAT => Number::from_f64(f64::from_le_bytes(self.fixed()?))
                .map(Value::Number)
                .ok_or_else(|| "non-finite cooked scene number".into()),
            STRING => Ok(Value::String(self.string()?)),
            ARRAY => {
                let count = self.count(1, ARRAY_ITEM)?;
                let items = (0..count)
                    .map(|_| self.value(depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Value::Array(items))
            }
            MAP => {
                let count = self.count(5, MAP_ITEM)?;
                let mut fields = Map::new();
                for _ in 0..count {
                    let key = self.string()?;
                    if fields.insert(key, self.value(depth + 1)?).is_some() {
                        return Err("duplicate field in cooked scene".into());
                    }
                }
                Ok(Value::Object(fields))
            }
            _ => Err("unknown cooked scene value tag".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Identity = Identity {
        source: [1; 32],
        settings: [2; 32],
        dependencies: [3; 32],
    };

    #[test]
    fn component_scene_round_trip() {
        let scene = ComponentScene::read_json(
            &include_bytes!("../../../examples/rot-platformer/level-1.scene.json")[..],
        )
        .unwrap();
        let bytes = encode(&scene, IDENTITY).unwrap();
        assert_eq!(*decode(&bytes).unwrap(), scene);
        assert!(verify(
            &bytes,
            Some(Identity {
                source: [4; 32],
                ..IDENTITY
            })
        )
        .is_err());
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn numeric_values_are_little_endian() {
        let value =
            serde_json::json!([0xfedc_ba98_7654_3210_u64, -0x0123_4567_89ab_cdef_i64, 1.375]);
        let mut writer = Writer {
            bytes: Vec::new(),
            allocation: 0,
        };
        writer.value(&value, 0).unwrap();
        assert_eq!(
            writer.bytes,
            [
                ARRAY, 3, 0, 0, 0, UNSIGNED, 0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe,
                SIGNED, 0x11, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe, FLOAT, 0, 0, 0, 0, 0, 0,
                0xf6, 0x3f,
            ]
        );
        let mut reader = Reader {
            bytes: &writer.bytes,
            allocation: 0,
        };
        assert_eq!(reader.value(0).unwrap(), value);
    }

    #[test]
    fn malformed_payloads_pass_checksum_and_fail_decoding() {
        let malformed = |payload: &[u8]| {
            let mut bytes = IDENTITY.header(payload.len()).to_vec();
            bytes.extend_from_slice(&[0; 32]);
            bytes.extend_from_slice(payload);
            let sum = checksum(&bytes);
            bytes[HEADER..PAYLOAD].copy_from_slice(&sum);
            assert!(verify(&bytes, None).is_ok());
            decode(&bytes).unwrap_err()
        };
        assert!(malformed(&[ARRAY, 255, 255, 255, 255]).contains("remaining payload"));
        assert!(malformed(&[STRING, 1, 0, 0, 0, 255]).contains("UTF-8"));
        assert!(
            malformed(&[MAP, 2, 0, 0, 0, 0, 0, 0, 0, NULL, 0, 0, 0, 0, TRUE])
                .contains("duplicate field")
        );
        let mut deep = [ARRAY, 1, 0, 0, 0].repeat(MAX_DEPTH + 1);
        deep.push(NULL);
        assert!(malformed(&deep).contains("depth"));
        assert!(malformed(&[NULL, NULL]).contains("trailing"));
    }
}
