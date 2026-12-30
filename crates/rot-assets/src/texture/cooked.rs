//! Portable texture blocks with a checksummed layout and the original source pin.
use super::{
    chain_bytes, image_bytes, validate_texture, Texture, TextureFormat, TextureMip, TextureRole,
};
use crate::{
    cook_cache::{self, Artifact, CookCache},
    error, AssetError, ResourcePin,
};
use flate2::{bufread::ZlibDecoder, write::ZlibEncoder, Compression};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use texpresso::{Format, Params};

pub const EXTENSION: &str = "rottex";
const MAGIC: &[u8; 8] = b"ROTTEX\0\x02";
const WRAPPED: u8 = 0x80;
const SEMANTIC: usize = 52;
const HEADER: usize = SEMANTIC + 32;
pub const MAX_BYTES: usize = super::MAX_TEXTURE_BYTES + HEADER;

pub fn has_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

fn codec(format: TextureFormat) -> Option<Format> {
    match format {
        TextureFormat::Bc1Srgb => Some(Format::Bc1),
        TextureFormat::Bc3Srgb => Some(Format::Bc3),
        TextureFormat::Bc4Unorm => Some(Format::Bc4),
        TextureFormat::Bc5Unorm => Some(Format::Bc5),
        _ => None,
    }
}

pub(super) fn supports_role(format: TextureFormat, role: TextureRole) -> bool {
    match format {
        TextureFormat::Bc1Srgb => role.is_srgb(),
        TextureFormat::Bc3Srgb => role == TextureRole::BaseColor,
        TextureFormat::Bc4Unorm => role.is_scalar_linear(),
        TextureFormat::Bc5Unorm => role == TextureRole::Normal,
        _ => false,
    }
}

/// The block format a build cooks for an imported texture under Automatic.
pub(crate) fn select_format(texture: &Texture) -> Option<TextureFormat> {
    automatic_format(texture)
        .ok()
        .filter(|_| texture.format.block_bytes().is_none())
}

/// Why a build keeps a texture's pixels uncompressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Uncompressed {
    /// The texture's Compression is None.
    Chosen,
    /// A Data texture keeps its four channels exactly as authored.
    Data,
    /// HDR pixels have no block format here.
    Hdr,
    /// A normal map whose texels are not all unit length cannot be rebuilt
    /// from two channels.
    NormalNotUnitLength,
}

/// What a build does with one imported texture and what it costs on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureBuildCost {
    /// The block format a build cooks; `Err` says why it ships the source.
    pub format: Result<TextureFormat, Uncompressed>,
    /// GPU bytes of the whole mip chain when the device takes the blocks
    /// directly: the cooked file's block payload, or `uncompressed_bytes`
    /// when nothing is compressed.
    pub gpu_bytes: usize,
    /// GPU bytes when the blocks are expanded in software instead.
    pub uncompressed_bytes: usize,
    /// The base size is a multiple of 4, so a device with block support can
    /// take the blocks directly; otherwise the renderer always expands.
    pub block_aligned: bool,
}

/// The build format and GPU size of an imported texture under its settings.
/// The texture is the one import produced, with Max Size already applied.
/// A Base Color or normal map is scanned once, so callers keep the result.
pub fn texture_build_cost(
    texture: &Texture,
    settings: &super::TextureImportSettings,
) -> TextureBuildCost {
    let format = match settings.compression {
        super::TextureCompression::None => Err(Uncompressed::Chosen),
        super::TextureCompression::Automatic => automatic_format(texture),
    };
    let chain = |bytes: &dyn Fn(u32, u32) -> usize| -> usize {
        texture
            .mips
            .iter()
            .map(|mip| bytes(mip.width, mip.height))
            .sum()
    };
    let uncompressed_bytes = match format.ok().and_then(expanded_channels) {
        Some(channels) => chain(&|width, height| width as usize * height as usize * channels),
        None => texture.payload_bytes(),
    };
    let gpu_bytes = match format {
        Ok(format) if format != texture.format => {
            chain(&|width, height| image_bytes(width, height, format).unwrap_or(0))
        }
        _ => texture.payload_bytes(),
    };
    TextureBuildCost {
        format,
        gpu_bytes,
        uncompressed_bytes,
        block_aligned: texture.width.is_multiple_of(4) && texture.height.is_multiple_of(4),
    }
}

fn automatic_format(texture: &Texture) -> Result<TextureFormat, Uncompressed> {
    match texture.format {
        TextureFormat::Rgba8Srgb => {
            let alpha = texture.role == TextureRole::BaseColor
                && texture.mips[0]
                    .bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] != 255);
            Ok(if alpha {
                TextureFormat::Bc3Srgb
            } else {
                TextureFormat::Bc1Srgb
            })
        }
        TextureFormat::R8Unorm => Ok(TextureFormat::Bc4Unorm),
        // Data keeps its four channels exactly as authored.
        TextureFormat::Rgba8Unorm if texture.role != TextureRole::Normal => Err(Uncompressed::Data),
        TextureFormat::Rgba8Unorm => texture
            .mips
            .iter()
            .all(|mip| {
                mip.bytes.as_chunks::<4>().0.iter().all(|p| {
                    let [x, y, z] = normal_components(*p);
                    // Preserve the original encoded source if its XYZ direction
                    // cannot be recovered from a unit vector's XY at 8-bit precision.
                    z >= 0.0 && (0.97..=1.03).contains(&(x * x + y * y + z * z))
                })
            })
            .then_some(TextureFormat::Bc5Unorm)
            .ok_or(Uncompressed::NormalNotUnitLength),
        TextureFormat::Rgba16Float => Err(Uncompressed::Hdr),
        // Already blocks; import never makes these.
        TextureFormat::Bc1Srgb
        | TextureFormat::Bc3Srgb
        | TextureFormat::Bc4Unorm
        | TextureFormat::Bc5Unorm => Ok(texture.format),
    }
}

fn normal_components(pixel: [u8; 4]) -> [f32; 3] {
    [pixel[0], pixel[1], pixel[2]].map(|c| f32::from(c) * (2.0 / 255.0) - 1.0)
}

fn normalized_xy(pixel: [u8; 4]) -> [u8; 4] {
    let [x, y, z] = normal_components(pixel);
    let scale = 127.5 / x.hypot(y).hypot(z);
    [
        (x * scale + 127.5).round() as u8,
        (y * scale + 127.5).round() as u8,
        0,
        255,
    ]
}

fn header(source: &Texture, format: TextureFormat, pin: [u8; 32]) -> [u8; SEMANTIC] {
    let mut header = [0; SEMANTIC];
    header[..8].copy_from_slice(MAGIC);
    header[8] = source.role.cache_version() as u8;
    header[9] = match format {
        TextureFormat::Bc1Srgb => 1,
        TextureFormat::Bc3Srgb => 3,
        TextureFormat::Bc4Unorm => 4,
        TextureFormat::Bc5Unorm => 5,
        _ => unreachable!(),
    };
    header[10..12].copy_from_slice(&(source.mips.len() as u16).to_le_bytes());
    header[12..16].copy_from_slice(&source.width.to_le_bytes());
    header[16..20].copy_from_slice(&source.height.to_le_bytes());
    header[20..].copy_from_slice(&pin);
    header
}

fn checksum(semantic: &[u8], stored: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(semantic);
    hash.update(stored);
    hash.finalize().into()
}

fn cache_key(
    source: &Texture,
    format: TextureFormat,
    generation: &[u8],
    id: Option<&str>,
) -> [u8; 32] {
    let mut key = Sha256::new();
    key.update(b"rot-texture-bc-texpresso-2.0.2-cluster-fit-v2");
    cook_cache::field(&mut key, generation);
    cook_cache::field(&mut key, id.unwrap_or_default().as_bytes());
    key.update(header(source, format, [0; 32]));
    for mip in &source.mips {
        key.update(mip.width.to_le_bytes());
        key.update(mip.height.to_le_bytes());
    }
    key.finalize().into()
}

pub(crate) fn cached(
    cache: &CookCache<'_>,
    source: &Texture,
    format: TextureFormat,
    generation: &[u8],
    id: Option<&str>,
    expected_pin: Option<[u8; 32]>,
) -> Option<Vec<u8>> {
    let key = cache_key(source, format, generation, id);
    let bytes = cache.read(Artifact::Texture, key, MAX_BYTES)?;
    let layout = inspect(&bytes, source.role).ok()?;
    if layout.format != format
        || layout.width != source.width
        || layout.height != source.height
        || expected_pin.is_some_and(|pin| layout.pin != pin)
    {
        return None;
    }
    verify_wrapper(&bytes[HEADER..], &layout).ok()?;
    Some(bytes)
}

pub(crate) fn cook(
    cache: &CookCache<'_>,
    source: &Texture,
    format: TextureFormat,
    generation: &[u8],
    id: Option<&str>,
    pin: [u8; 32],
) -> Result<Vec<u8>, AssetError> {
    validate_texture(source)?;
    let encoded = encode(source, format, pin)?;
    cache.write(
        Artifact::Texture,
        cache_key(source, format, generation, id),
        &encoded,
    );
    Ok(encoded)
}

fn encode(source: &Texture, format: TextureFormat, pin: [u8; 32]) -> Result<Vec<u8>, AssetError> {
    let mut layout = header(source, format, pin);
    let mut bytes = Vec::with_capacity(HEADER + chain_bytes(source.width, source.height, format)?);
    bytes.extend(layout);
    bytes.extend([0; 32]);
    let codec = codec(format).expect("chosen block format");
    let params = Params::default();
    for mip in &source.mips {
        let width = mip.width as usize;
        let height = mip.height as usize;
        let start = bytes.len();
        bytes.resize(start + codec.compressed_size(width, height), 0);
        let blocks_wide = width.div_ceil(4);
        for (block_index, output) in bytes[start..]
            .chunks_exact_mut(codec.block_size())
            .enumerate()
        {
            let x = block_index % blocks_wide * 4;
            let y = block_index / blocks_wide * 4;
            let mut rgba = [[0; 4]; 16];
            let mut mask = 0;
            for row in 0..(height - y).min(4) {
                for col in 0..(width - x).min(4) {
                    let local = row * 4 + col;
                    let index = (y + row) * width + x + col;
                    rgba[local] = if format == TextureFormat::Bc4Unorm {
                        [mip.bytes[index], 0, 0, 255]
                    } else {
                        let pixel = mip.bytes.as_chunks::<4>().0[index];
                        if format == TextureFormat::Bc5Unorm {
                            normalized_xy(pixel)
                        } else {
                            pixel
                        }
                    };
                    mask |= 1 << local;
                }
            }
            codec.compress_block_masked(rgba, mask, params, output);
        }
    }
    // Use a storage wrapper only when it shrinks the complete block chain.
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&bytes[HEADER..])?;
    let compressed = encoder.finish()?;
    if compressed.len() < bytes.len() - HEADER {
        layout[9] |= WRAPPED;
        bytes = Vec::with_capacity(HEADER + compressed.len());
        bytes.extend(layout);
        bytes.extend([0; 32]);
        bytes.extend(compressed);
    }
    let hash = checksum(&layout, &bytes[HEADER..]);
    bytes[SEMANTIC..HEADER].copy_from_slice(&hash);
    Ok(bytes)
}

struct Layout {
    format: TextureFormat,
    width: u32,
    height: u32,
    count: u16,
    pin: [u8; 32],
    chain_bytes: usize,
    wrapped: bool,
}

fn inspect(bytes: &[u8], role: TextureRole) -> Result<Layout, AssetError> {
    let invalid = || error("invalid cooked texture header, role or mip chain");
    if bytes.len() < HEADER
        || bytes.len() > MAX_BYTES
        || !has_magic(bytes)
        || bytes[8] != role.cache_version() as u8
    {
        return Err(invalid());
    }
    let wrapped = bytes[9] & WRAPPED != 0;
    let format = match bytes[9] & !WRAPPED {
        1 => TextureFormat::Bc1Srgb,
        3 => TextureFormat::Bc3Srgb,
        4 => TextureFormat::Bc4Unorm,
        5 => TextureFormat::Bc5Unorm,
        _ => return Err(invalid()),
    };
    let count = u16::from_le_bytes(bytes[10..12].try_into().unwrap());
    let width = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    let chain_bytes = chain_bytes(width, height, format)?;
    let stored_len = bytes.len() - HEADER;
    if !supports_role(format, role)
        || u32::from(count) != width.max(height).checked_ilog2().map_or(0, |n| n + 1)
        || (wrapped && stored_len >= chain_bytes)
        || (!wrapped && stored_len != chain_bytes)
    {
        return Err(invalid());
    }
    if bytes[SEMANTIC..HEADER] != checksum(&bytes[..SEMANTIC], &bytes[HEADER..]) {
        return Err(error("cooked texture checksum mismatch"));
    }
    Ok(Layout {
        format,
        width,
        height,
        count,
        pin: bytes[20..SEMANTIC].try_into().unwrap(),
        chain_bytes,
        wrapped,
    })
}

fn check_wrapper_end(
    decoder: &mut ZlibDecoder<&[u8]>,
    chain_bytes: usize,
) -> Result<(), AssetError> {
    if decoder.total_out() != chain_bytes as u64
        || decoder.read(&mut [0])? != 0
        || !decoder.get_ref().is_empty()
    {
        return Err(error(
            "cooked texture wrapper has the wrong length or trailing data",
        ));
    }
    Ok(())
}

fn verify_wrapper(stored: &[u8], layout: &Layout) -> Result<(), AssetError> {
    if layout.wrapped {
        let mut decoder = ZlibDecoder::new(stored);
        // Recover the pin and validate cached artifacts without allocating a mip.
        io::copy(
            &mut decoder.by_ref().take(layout.chain_bytes as u64),
            &mut io::sink(),
        )?;
        check_wrapper_end(&mut decoder, layout.chain_bytes)?;
    }
    Ok(())
}

pub fn decode(bytes: &[u8], role: TextureRole) -> Result<Texture, AssetError> {
    let layout = inspect(bytes, role)?;
    let Layout {
        format,
        width,
        height,
        count,
        ..
    } = layout;
    let (mut w, mut h) = (width, height);
    let mut stored = &bytes[HEADER..];
    let mut decoder = layout.wrapped.then(|| ZlibDecoder::new(stored));
    let blocks: &mut dyn Read = match decoder.as_mut() {
        Some(decoder) => decoder,
        None => &mut stored,
    };
    let mut mips = Vec::with_capacity(count.into());
    for _ in 0..count {
        let mut bytes = vec![0; image_bytes(w, h, format)?];
        blocks.read_exact(&mut bytes)?;
        mips.push(TextureMip {
            width: w,
            height: h,
            bytes,
        });
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    if let Some(mut decoder) = decoder {
        check_wrapper_end(&mut decoder, layout.chain_bytes)?;
    }
    Ok(Texture {
        sampling: Default::default(),
        role,
        format,
        width,
        height,
        mips,
    })
}

pub fn pin(bytes: &[u8], role: TextureRole) -> Result<ResourcePin, AssetError> {
    let layout = inspect(bytes, role)?;
    verify_wrapper(&bytes[HEADER..], &layout)?;
    Ok(ResourcePin::texture_from_hash(layout.pin, role))
}

/// Tight rows of RGBA (sRGB), R (linear scalar) or RG (linear normal XY).
pub fn expand_mip(format: TextureFormat, mip: &TextureMip) -> Option<Vec<u8>> {
    let codec = codec(format)?;
    if image_bytes(mip.width, mip.height, format).ok()? != mip.bytes.len() {
        return None;
    }
    let width = mip.width as usize;
    let height = mip.height as usize;
    let channels = expanded_channels(format)?;
    let mut pixels = vec![0; width * height * channels];
    let blocks_wide = width.div_ceil(4);
    for (index, block) in mip.bytes.chunks_exact(codec.block_size()).enumerate() {
        let x = index % blocks_wide * 4;
        let y = index / blocks_wide * 4;
        let decoded = codec.decompress_block(block);
        for row in 0..(height - y).min(4) {
            for col in 0..(width - x).min(4) {
                let index = ((y + row) * width + x + col) * channels;
                pixels[index..index + channels]
                    .copy_from_slice(&decoded[row * 4 + col][..channels]);
            }
        }
    }
    Some(pixels)
}

/// The picture as block compression leaves it, in RGBA.
#[cfg(test)]
pub(crate) fn through_blocks(source: &Texture, format: TextureFormat) -> Texture {
    let cooked = decode(&encode(source, format, [0; 32]).unwrap(), source.role).unwrap();
    let mut shown = source.clone();
    for (to, from) in shown.mips.iter_mut().zip(&cooked.mips) {
        to.bytes = expand_mip(format, from).unwrap();
    }
    shown
}

pub const fn expanded_channels(format: TextureFormat) -> Option<usize> {
    match format {
        TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb => Some(4),
        TextureFormat::Bc4Unorm => Some(1),
        TextureFormat::Bc5Unorm => Some(2),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetStore, ExportPayload};
    use std::{collections::BTreeSet, fs};

    #[test]
    fn wrapper_preserves_blocks_and_rejects_wrong_stream_lengths() {
        let role = TextureRole::BaseColor;
        let auth =
            super::super::build_texture(role, 64, 64, [40, 60, 80, 255].repeat(4096)).unwrap();
        let source_pin = [25; 32];
        let valid = encode(&auth, TextureFormat::Bc1Srgb, source_pin).unwrap();
        assert_ne!(valid[9] & WRAPPED, 0);
        let texture = decode(&valid, role).unwrap();
        assert_eq!(texture.payload_bytes(), 2744);
        assert!(valid.len() < HEADER + texture.payload_bytes());
        assert_eq!(pin(&valid, role).unwrap().source_sha256(), source_pin);

        let checksum_body = |bytes: &mut [u8]| {
            let sum = checksum(&bytes[..SEMANTIC], &bytes[HEADER..]);
            bytes[SEMANTIC..HEADER].copy_from_slice(&sum);
        };
        let mut raw = valid[..HEADER].to_vec();
        raw[9] &= !WRAPPED;
        raw.extend(
            texture
                .mips
                .iter()
                .flat_map(|mip| mip.bytes.iter().copied()),
        );
        checksum_body(&mut raw);
        assert_eq!(decode(&raw, role).unwrap(), texture);
        assert_eq!(pin(&raw, role).unwrap().source_sha256(), source_pin);

        let mut trailing = valid.clone();
        trailing.push(0);
        let mut truncated = valid.clone();
        truncated.pop();
        let mut inflated_short = valid.clone();
        inflated_short[12..16].copy_from_slice(&65u32.to_le_bytes());
        let mut inflated_long = valid;
        inflated_long[16..20].copy_from_slice(&60u32.to_le_bytes());
        for mut invalid in [trailing, truncated, inflated_short, inflated_long] {
            // Check the wrapper independently from the outer digest.
            checksum_body(&mut invalid);
            assert!(inspect(&invalid, role).is_ok());
            assert!(decode(&invalid, role).is_err());
            assert!(pin(&invalid, role).is_err());
        }
    }

    #[test]
    fn a_data_texture_imports_linear_and_builds_without_compression() {
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        // A mid grey that would also pass as a unit normal if it were one.
        let source = super::super::tests::png(
            4,
            4,
            png::ColorType::Rgba,
            png::BitDepth::Eight,
            &[218, 128, 218, 255].repeat(16),
        );
        fs::write(root.path().join("noise.png"), &source).unwrap();
        store
            .import_texture("noise", "noise.png", TextureRole::Data)
            .unwrap();
        assert_eq!(
            store.asset_info("noise").and_then(|info| info.texture_role),
            Some(TextureRole::Data)
        );
        let texture = store.texture("noise").unwrap();
        assert_eq!(texture.role, TextureRole::Data);
        assert_eq!(texture.format, TextureFormat::Rgba8Unorm);
        assert_eq!(&texture.mips[0].bytes[..4], &[218, 128, 218, 255]);
        assert_eq!(select_format(texture), None, "data is never BC5");
        // Reopening reads the same role back from the catalog.
        drop(store);
        let store = AssetStore::open(root.path()).unwrap();
        assert_eq!(
            store.asset_info("noise").and_then(|info| info.texture_role),
            Some(TextureRole::Data)
        );
        let snapshot = store
            .export_snapshot(&BTreeSet::from(["noise".into()]))
            .unwrap();
        let mut packaged = Vec::new();
        let mut visit = |_: &str, payload| {
            let ExportPayload::Bytes(bytes) = payload else {
                unreachable!()
            };
            packaged.push(bytes);
            Ok(())
        };
        snapshot
            .read_verified_build_payloads(&CookCache(root.path()), &mut visit)
            .unwrap();
        assert_eq!(packaged, [source], "the source travels as authored");
    }

    #[test]
    fn texture_build_checks_pinned_source_before_cache_and_keeps_incompatible_normals() {
        let root = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let make = |pixel: [u8; 4]| {
            super::super::tests::png(
                4,
                4,
                png::ColorType::Rgba,
                png::BitDepth::Eight,
                &pixel.repeat(16),
            )
        };
        let normals = make([174, 89, 240, 255]); // unit +Z; XY tilt on both axes
        let incompatible = make([174, 89, 15, 255]); // same XY but negative Z
        fs::write(root.path().join("normal.png"), &normals).unwrap();
        fs::write(root.path().join("reverse.png"), &incompatible).unwrap();
        for id in ["normal", "reverse"] {
            store
                .import_texture(id, &format!("{id}.png"), TextureRole::Normal)
                .unwrap();
        }
        let snapshot = store
            .export_snapshot(&BTreeSet::from(["normal".into(), "reverse".into()]))
            .unwrap();
        let cache = CookCache(root.path());
        let mut packaged = Vec::new();
        let mut visit = |id: &str, payload| {
            let ExportPayload::Bytes(bytes) = payload else {
                unreachable!()
            };
            if id == "normal" {
                let cooked = decode(&bytes, TextureRole::Normal)?;
                assert_eq!(cooked.format, TextureFormat::Bc5Unorm);
                assert_eq!(cooked.payload_bytes(), 48);
                assert_eq!(cooked.fallback_upload_bytes(), 42);
                assert_eq!(
                    pin(&bytes, TextureRole::Normal)?.source_sha256(),
                    Sha256::digest(&normals).as_slice()
                );
                packaged.push(bytes);
            } else {
                assert_eq!(bytes, incompatible);
            }
            Ok(())
        };
        snapshot
            .read_verified_build_payloads(&cache, &mut visit)
            .unwrap();
        let cook_dir = root.path().join(".rot-cache/cook");
        let cooked = fs::read_dir(&cook_dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::write(cooked, b"corrupt cache").unwrap();
        snapshot
            .read_verified_build_payloads(&cache, &mut visit)
            .unwrap();
        snapshot
            .read_verified_build_payloads(&cache, &mut visit)
            .unwrap();
        let mut replaced = normals.clone();
        let last = replaced.len() - 1;
        replaced[last] ^= 1;
        fs::write(root.path().join("normal.png"), replaced).unwrap();
        assert!(snapshot
            .read_verified_build_payloads(&cache, &mut visit)
            .unwrap_err()
            .0
            .contains("source changed"));
        assert!(packaged.windows(2).all(|pair| pair[0] == pair[1]));

        let valid = &packaged[0];
        assert!(decode(valid, TextureRole::BaseColor).is_err());
        assert!(decode(&valid[..valid.len() - 1], TextureRole::Normal).is_err());
        let mut trailing = valid.clone();
        trailing.push(0);
        assert!(decode(&trailing, TextureRole::Normal).is_err());
        for offset in [0, 9, 10, 12, 20, HEADER, valid.len() - 1] {
            let mut bad = valid.clone();
            bad[offset] ^= 1;
            assert!(pin(&bad, TextureRole::Normal).is_err());
        }
        let mut invalid_shape = valid.clone();
        invalid_shape[12..20].fill(0);
        let hash = checksum(&invalid_shape[..SEMANTIC], &invalid_shape[HEADER..]);
        invalid_shape[SEMANTIC..HEADER].copy_from_slice(&hash);
        assert!(decode(&invalid_shape, TextureRole::Normal).is_err());
    }
}
