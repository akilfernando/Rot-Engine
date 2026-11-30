//! Portable texture blocks with an authenticated layout and the original source pin.
use super::{
    chain_bytes, image_bytes, validate_texture, Texture, TextureFormat, TextureMip, TextureRole,
};
use crate::{
    cook_cache::{self, Artifact, CookCache},
    error, AssetError, ResourcePin,
};
use sha2::{Digest, Sha256};
use texpresso::{Format, Params};

pub const EXTENSION: &str = "rottex";
const MAGIC: &[u8; 8] = b"ROTTEX\0\x01";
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

pub(crate) fn select_format(texture: &Texture) -> Option<TextureFormat> {
    match texture.format {
        TextureFormat::Rgba8Srgb => {
            let alpha = texture.role == TextureRole::BaseColor
                && texture.mips[0]
                    .bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] != 255);
            Some(if alpha {
                TextureFormat::Bc3Srgb
            } else {
                TextureFormat::Bc1Srgb
            })
        }
        TextureFormat::R8Unorm => Some(TextureFormat::Bc4Unorm),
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
            .then_some(TextureFormat::Bc5Unorm),
        _ => None,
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

fn checksum(semantic: &[u8], blocks: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(semantic);
    hash.update(blocks);
    hash.finalize().into()
}

fn cache_key(
    source: &Texture,
    format: TextureFormat,
    generation: &[u8],
    id: Option<&str>,
) -> [u8; 32] {
    let mut key = Sha256::new();
    key.update(b"rot-texture-bc-texpresso-2.0.2-cluster-fit-v1");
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
    (layout.format == format
        && layout.width == source.width
        && layout.height == source.height
        && expected_pin.is_none_or(|pin| layout.pin == pin))
    .then_some(bytes)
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
    let layout = header(source, format, pin);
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
    let format = match bytes[9] {
        1 => TextureFormat::Bc1Srgb,
        3 => TextureFormat::Bc3Srgb,
        4 => TextureFormat::Bc4Unorm,
        5 => TextureFormat::Bc5Unorm,
        _ => return Err(invalid()),
    };
    let count = u16::from_le_bytes(bytes[10..12].try_into().unwrap());
    let width = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let height = u32::from_le_bytes(bytes[16..20].try_into().unwrap());
    if !supports_role(format, role)
        || u32::from(count) != width.max(height).checked_ilog2().map_or(0, |n| n + 1)
        || bytes.len() - HEADER != chain_bytes(width, height, format)?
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
    })
}

pub fn decode(bytes: &[u8], role: TextureRole) -> Result<Texture, AssetError> {
    let Layout {
        format,
        width,
        height,
        count,
        ..
    } = inspect(bytes, role)?;
    let (mut w, mut h) = (width, height);
    let mut blocks = &bytes[HEADER..];
    let mut mips = Vec::with_capacity(count.into());
    for _ in 0..count {
        let (level, remaining) = blocks.split_at(image_bytes(w, h, format)?);
        mips.push(TextureMip {
            width: w,
            height: h,
            bytes: level.to_vec(),
        });
        blocks = remaining;
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    Ok(Texture {
        role,
        format,
        width,
        height,
        mips,
    })
}

pub fn pin(bytes: &[u8], role: TextureRole) -> Result<ResourcePin, AssetError> {
    let layout = inspect(bytes, role)?;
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

pub const fn expanded_channels(format: TextureFormat) -> Option<usize> {
    match format {
        TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb => Some(4),
        TextureFormat::Bc4Unorm => Some(1),
        TextureFormat::Bc5Unorm => Some(2),
        _ => None,
    }
}
