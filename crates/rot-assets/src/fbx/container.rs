//! Binary FBX 7000–7700 bytes to a bounded node tree.
//!
//! Every length read from the file is checked against the bytes that remain
//! and against the limits below before anything is allocated.
use super::super::{error, AssetError};
use std::io::Read;

const MAGIC: &[u8; 21] = b"Kaydara FBX Binary  \0";
const HEADER_BYTES: usize = 27;
pub(super) const MIN_VERSION: u32 = 7000;
pub(super) const MAX_VERSION: u32 = 7700;
/// Records nested deeper than this are refused.
const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 1 << 20;
const MAX_PROPERTIES: usize = 1 << 22;
/// One decoded array, and all arrays in a file together.
const MAX_ARRAY_BYTES: usize = 128 * 1024 * 1024;
const MAX_TOTAL_ARRAY_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Property {
    Bool(bool),
    I16(i16),
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    /// FBX strings are bytes; object names embed `\0\x01` separators.
    Str(Vec<u8>),
    Raw(Vec<u8>),
    F32s(Vec<f32>),
    F64s(Vec<f64>),
    I32s(Vec<i32>),
    I64s(Vec<i64>),
    Bools(Vec<bool>),
}

impl Property {
    pub(super) fn as_f64(&self) -> Option<f64> {
        match *self {
            Self::Bool(value) => Some(f64::from(u8::from(value))),
            Self::I16(value) => Some(f64::from(value)),
            Self::I32(value) => Some(f64::from(value)),
            Self::I64(value) => Some(value as f64),
            Self::F32(value) => Some(f64::from(value)),
            Self::F64(value) => Some(value),
            _ => None,
        }
    }

    pub(super) fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Bool(value) => Some(i64::from(value)),
            Self::I16(value) => Some(i64::from(value)),
            Self::I32(value) => Some(i64::from(value)),
            Self::I64(value) => Some(value),
            _ => None,
        }
    }

    pub(super) fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Str(bytes) | Self::Raw(bytes) => Some(bytes),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Node {
    pub name: String,
    pub properties: Vec<Property>,
    pub children: Vec<Node>,
}

impl Node {
    pub(super) fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    pub(super) fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |child| child.name == name)
    }

    pub(super) fn property(&self, index: usize) -> Option<&Property> {
        self.properties.get(index)
    }
}

#[derive(Debug)]
pub(super) struct Document {
    pub nodes: Vec<Node>,
}

impl Document {
    pub(super) fn node(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.name == name)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
    wide: bool,
    nodes: usize,
    properties: usize,
    array_bytes: usize,
}

fn truncated() -> AssetError {
    error("FBX file is truncated or a record length is out of range")
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], AssetError> {
        let end = self.position.checked_add(length).ok_or_else(truncated)?;
        let slice = self.bytes.get(self.position..end).ok_or_else(truncated)?;
        self.position = end;
        Ok(slice)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], AssetError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, AssetError> {
        Ok(self.array::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, AssetError> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// A record header field: 32-bit before 7500, 64-bit from it.
    fn width(&mut self) -> Result<u64, AssetError> {
        if self.wide {
            Ok(u64::from_le_bytes(self.array()?))
        } else {
            Ok(u64::from(self.u32()?))
        }
    }

    fn length(&mut self) -> Result<usize, AssetError> {
        usize::try_from(self.u32()?).map_err(|_| truncated())
    }

    /// Parse records until a null record or `end`. Returns the records and
    /// whether a null record ended the list.
    fn records(&mut self, end: usize, depth: usize) -> Result<(Vec<Node>, bool), AssetError> {
        if depth > MAX_DEPTH {
            return Err(error(format!(
                "FBX records nest deeper than {MAX_DEPTH} levels"
            )));
        }
        let mut nodes = Vec::new();
        while self.position < end {
            let start = self.position;
            let end_offset = self.width()?;
            let property_count = self.width()?;
            let property_bytes = self.width()?;
            let name_length = usize::from(self.u8()?);
            if end_offset == 0 && property_count == 0 && property_bytes == 0 && name_length == 0 {
                return Ok((nodes, true));
            }
            let record_end = usize::try_from(end_offset).map_err(|_| truncated())?;
            if record_end <= start || record_end > end {
                return Err(error(format!(
                    "FBX record at byte {start} ends outside its parent"
                )));
            }
            self.nodes += 1;
            if self.nodes > MAX_NODES {
                return Err(error(format!("FBX file has more than {MAX_NODES} records")));
            }
            let name = String::from_utf8_lossy(self.take(name_length)?).into_owned();
            let property_bytes = usize::try_from(property_bytes).map_err(|_| truncated())?;
            let properties_end = self
                .position
                .checked_add(property_bytes)
                .filter(|&value| value <= record_end)
                .ok_or_else(truncated)?;
            let property_count = usize::try_from(property_count).map_err(|_| truncated())?;
            // Each property takes at least two bytes, which bounds the count.
            if property_count > property_bytes / 2 {
                return Err(error(format!(
                    "FBX record {name:?} declares more properties than its bytes hold"
                )));
            }
            self.properties = self
                .properties
                .checked_add(property_count)
                .filter(|&count| count <= MAX_PROPERTIES)
                .ok_or_else(|| {
                    error(format!(
                        "FBX file has more than {MAX_PROPERTIES} properties"
                    ))
                })?;
            let mut properties = Vec::with_capacity(property_count);
            for _ in 0..property_count {
                properties.push(self.property(properties_end)?);
            }
            if self.position != properties_end {
                return Err(error(format!(
                    "FBX record {name:?} property list length does not match its properties"
                )));
            }
            let children = if self.position < record_end {
                self.records(record_end, depth + 1)?.0
            } else {
                Vec::new()
            };
            if self.position != record_end {
                return Err(error(format!(
                    "FBX record {name:?} nested list does not end at its end offset"
                )));
            }
            nodes.push(Node {
                name,
                properties,
                children,
            });
        }
        if self.position != end {
            return Err(truncated());
        }
        Ok((nodes, false))
    }

    fn property(&mut self, end: usize) -> Result<Property, AssetError> {
        if self.position >= end {
            return Err(truncated());
        }
        let code = self.u8()?;
        let property = match code {
            b'C' => Property::Bool(self.u8()? != 0),
            b'Y' => Property::I16(i16::from_le_bytes(self.array()?)),
            b'I' => Property::I32(i32::from_le_bytes(self.array()?)),
            b'L' => Property::I64(i64::from_le_bytes(self.array()?)),
            b'F' => Property::F32(f32::from_le_bytes(self.array()?)),
            b'D' => Property::F64(f64::from_le_bytes(self.array()?)),
            b'S' | b'R' => {
                let length = self.length()?;
                let bytes = self.take(length)?.to_vec();
                if code == b'S' {
                    Property::Str(bytes)
                } else {
                    Property::Raw(bytes)
                }
            }
            b'f' => Property::F32s(
                self.array_of(4)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| f32::from_le_bytes(*c))
                    .collect(),
            ),
            b'd' => Property::F64s(
                self.array_of(8)?
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|c| f64::from_le_bytes(*c))
                    .collect(),
            ),
            b'i' => Property::I32s(
                self.array_of(4)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| i32::from_le_bytes(*c))
                    .collect(),
            ),
            b'l' => Property::I64s(
                self.array_of(8)?
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|c| i64::from_le_bytes(*c))
                    .collect(),
            ),
            b'b' => Property::Bools(self.array_of(1)?.iter().map(|&b| b != 0).collect()),
            other => {
                return Err(error(format!(
                    "FBX property type {:?} is unknown",
                    char::from(other)
                )))
            }
        };
        if self.position > end {
            return Err(truncated());
        }
        Ok(property)
    }

    /// Decoded element bytes of one array property.
    fn array_of(&mut self, element: usize) -> Result<Vec<u8>, AssetError> {
        let count = self.length()?;
        let encoding = self.u32()?;
        let stored = self.length()?;
        let decoded = count
            .checked_mul(element)
            .filter(|&bytes| bytes <= MAX_ARRAY_BYTES)
            .ok_or_else(|| error("FBX array exceeds the 128 MiB element limit"))?;
        self.array_bytes = self
            .array_bytes
            .checked_add(decoded)
            .filter(|&total| total <= MAX_TOTAL_ARRAY_BYTES)
            .ok_or_else(|| error("FBX arrays exceed the 256 MiB decoded limit"))?;
        let data = self.take(stored)?;
        match encoding {
            0 => {
                if stored != decoded {
                    return Err(error("FBX raw array length does not match its count"));
                }
                Ok(data.to_vec())
            }
            1 => {
                let mut out = Vec::new();
                out.try_reserve_exact(decoded)
                    .map_err(|_| error("FBX array does not fit in memory"))?;
                flate2::read::ZlibDecoder::new(data)
                    .take(decoded as u64 + 1)
                    .read_to_end(&mut out)
                    .map_err(|e| error(format!("FBX compressed array is invalid: {e}")))?;
                if out.len() != decoded {
                    return Err(error(
                        "FBX compressed array length does not match its count",
                    ));
                }
                Ok(out)
            }
            other => Err(error(format!("FBX array encoding {other} is unknown"))),
        }
    }
}

/// Parse a binary FBX file. Text FBX and versions outside 7000–7700 fail by name.
pub(super) fn parse(bytes: &[u8]) -> Result<Document, AssetError> {
    if !bytes.starts_with(MAGIC) {
        let text = bytes
            .iter()
            .take(1024)
            .all(|&b| b.is_ascii_graphic() || b.is_ascii_whitespace())
            && bytes.windows(3).take(4096).any(|w| w == b"FBX");
        return Err(error(if text {
            "text (ASCII) FBX is not supported yet; export binary FBX"
        } else {
            "file is not a binary FBX (missing the Kaydara header)"
        }));
    }
    let version = bytes
        .get(23..HEADER_BYTES)
        .map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
        .ok_or_else(truncated)?;
    if version < MIN_VERSION {
        return Err(error(format!(
            "FBX version {version} predates 7000 and is not supported; re-export as FBX 7.4 or later"
        )));
    }
    if version > MAX_VERSION {
        return Err(error(format!(
            "FBX version {version} is newer than 7700 and is not supported"
        )));
    }
    let mut reader = Reader {
        bytes,
        position: HEADER_BYTES,
        wide: version >= 7500,
        nodes: 0,
        properties: 0,
        array_bytes: 0,
    };
    let nodes = reader.top_level()?;
    Ok(Document { nodes })
}

impl Reader<'_> {
    /// Top-level records end with a null record followed by a footer that
    /// carries nothing this reader needs.
    fn top_level(&mut self) -> Result<Vec<Node>, AssetError> {
        let end = self.bytes.len();
        let (nodes, terminated) = self.records(end, 0)?;
        if !terminated {
            return Err(truncated());
        }
        if nodes.is_empty() {
            return Err(error("FBX file has no records"));
        }
        Ok(nodes)
    }
}
