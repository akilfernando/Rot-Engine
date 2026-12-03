use super::*;
use half::f16;
use image::{
    codecs::{hdr::HdrDecoder, tga::TgaDecoder},
    ColorType, ImageDecoder,
};
use std::borrow::Cow;

const MAX_HDR_HEADER_BYTES: usize = 64 * 1024;
const MAX_HDR_SCRATCH_BYTES: usize = 384 * 1024 * 1024;

pub fn decode_texture_source(
    source: TextureSourceFormat,
    bytes: &[u8],
    role: TextureRole,
) -> Result<Texture, AssetError> {
    if bytes.len() > source.source_limit() {
        return Err(error(format!(
            "{} exceeds {} MiB source limit",
            source.extension().to_ascii_uppercase(),
            source.source_limit() / (1024 * 1024)
        )));
    }
    match source {
        TextureSourceFormat::Png => decode_png_with_role(bytes, role),
        TextureSourceFormat::Jpeg => decode_jpeg_texture(bytes, role, source.source_limit(), 0),
        TextureSourceFormat::Tga => decode_tga(bytes, role),
        TextureSourceFormat::Hdr => decode_hdr(bytes, role),
    }
}

fn decode_tga(bytes: &[u8], role: TextureRole) -> Result<Texture, AssetError> {
    let header = bytes
        .get(..18)
        .ok_or_else(|| error("truncated TGA header"))?;
    if !matches!(header[2], 1..=3 | 9..=11) || header[1] > 1 {
        return Err(error("unsupported TGA image type"));
    }
    if header[17] & 0xc0 != 0 {
        return Err(error("interleaved TGA is unsupported"));
    }
    let (pixel_window, stores_alpha) = tga_pixel_window(bytes, header[17] & 0xf == 8)?;
    let width = u32::from(u16::from_le_bytes([header[12], header[13]]));
    let height = u32::from(u16::from_le_bytes([header[14], header[15]]));
    let format = TextureFormat::for_role(role);
    chain_bytes(width, height, format)?;
    validate_tga_pixel_extent(pixel_window, header, width as usize * height as usize)?;
    let decoder =
        TgaDecoder::new(Cursor::new(bytes)).map_err(|e| error(format!("TGA header: {e}")))?;
    let color = decoder.color_type();
    let channels = match color {
        ColorType::L8 => 1,
        ColorType::La8 => 2,
        ColorType::Rgb8 => 3,
        ColorType::Rgba8 => 4,
        _ => return Err(error("unsupported TGA pixel format")),
    };
    if role == TextureRole::Normal && channels < 3 {
        return Err(error("TGA normal maps need RGB channels"));
    }
    let scratch_bytes = image_bytes(width, height, TextureFormat::Rgba8Unorm)?;
    let raw_bytes = usize::try_from(decoder.total_bytes())
        .ok()
        .filter(|&size| {
            size <= scratch_bytes && size == width as usize * height as usize * channels
        })
        .ok_or_else(|| error("TGA decoded size does not match checked dimensions"))?;
    let mut raw = vec![0; raw_bytes];
    decoder
        .read_image(&mut raw)
        .map_err(|e| error(format!("TGA pixels: {e}")))?;
    let with_alpha = stores_alpha && role.keeps_alpha();
    let pixels = if channels == 4 && with_alpha || channels == 1 && role.is_scalar_linear() {
        raw
    } else if channels == 4 && !role.is_scalar_linear() {
        for pixel in raw.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        raw
    } else {
        let mut pixels = Vec::with_capacity(image_bytes(width, height, format)?);
        for pixel in raw.chunks_exact(channels) {
            if role.is_scalar_linear() {
                pixels.push(pixel[0]);
            } else {
                let [r, g, b] = if channels >= 3 {
                    [pixel[0], pixel[1], pixel[2]]
                } else {
                    [pixel[0]; 3]
                };
                let alpha = if channels == 2 && with_alpha {
                    pixel[1]
                } else {
                    255
                };
                pixels.extend_from_slice(&[r, g, b, alpha]);
            }
        }
        pixels
    };
    build_texture(role, width, height, pixels)
}

fn validate_tga_pixel_extent(
    bytes: &[u8],
    header: &[u8],
    mut pixels: usize,
) -> Result<(), AssetError> {
    let pixel_bytes = usize::from(header[16]).div_ceil(8);
    let palette_bytes = if header[1] == 1 {
        usize::from(u16::from_le_bytes([header[5], header[6]])) * usize::from(header[7]).div_ceil(8)
    } else {
        0
    };
    let truncated = || error("truncated TGA pixels");
    let mut body = bytes
        .get(18 + usize::from(header[0]) + palette_bytes..)
        .ok_or_else(truncated)?;
    if header[2] < 9 {
        return body
            .get(..pixel_bytes * pixels)
            .map(|_| ())
            .ok_or_else(truncated);
    }
    while pixels > 0 {
        let (&packet, rest) = body.split_first().ok_or_else(truncated)?;
        let count = usize::from(packet & 0x7f) + 1;
        if count > pixels {
            return Err(error("TGA run-length packet exceeds checked dimensions"));
        }
        let stored = if packet & 0x80 == 0 { count } else { 1 };
        body = rest.get(stored * pixel_bytes..).ok_or_else(truncated)?;
        pixels -= count;
    }
    Ok(())
}

fn tga_pixel_window(bytes: &[u8], descriptor_alpha: bool) -> Result<(&[u8], bool), AssetError> {
    let Some(start) = bytes.len().checked_sub(26) else {
        return Ok((bytes, descriptor_alpha));
    };
    let (body, footer) = bytes.split_at(start);
    if &footer[8..] != b"TRUEVISION-XFILE.\0" {
        return Ok((bytes, descriptor_alpha));
    }
    let offset =
        |field: &[u8]| u32::from_le_bytes(field.try_into().expect("TGA footer offset")) as usize;
    let developer = offset(&footer[4..8]);
    let mut pixel_end = start;
    if developer != 0 {
        let directory = body
            .get(developer..)
            .filter(|directory| directory.len() >= 2 && developer >= 18)
            .ok_or_else(|| error("invalid TGA developer directory"))?;
        let entries = usize::from(u16::from_le_bytes([directory[0], directory[1]]));
        if directory.len() < 2 + entries * 10 {
            return Err(error("invalid TGA developer directory"));
        }
        pixel_end = developer;
    }

    let extension = offset(&footer[..4]);
    let alpha = if extension == 0 {
        descriptor_alpha
    } else {
        let data = body
            .get(extension..extension.saturating_add(495))
            .filter(|data| extension >= 18 && data[..2] == 495u16.to_le_bytes())
            .ok_or_else(|| error("invalid TGA extension area"))?;
        pixel_end = pixel_end.min(extension);
        match data[494] {
            0 | 1 => false,
            2 | 3 => descriptor_alpha,
            4 => {
                return Err(error(
                    "premultiplied TGA alpha is unsupported; export straight alpha",
                ))
            }
            _ => return Err(error("unsupported TGA alpha interpretation")),
        }
    };
    Ok((&body[..pixel_end], alpha))
}

fn decode_hdr(bytes: &[u8], role: TextureRole) -> Result<Texture, AssetError> {
    let format = TextureFormat::Rgba16Float;
    format.cache_version(role)?;
    // Limit and normalize the text header without copying the binary body.
    let prefix = &bytes[..bytes.len().min(MAX_HDR_HEADER_BYTES)];
    let mut lines = prefix.split_inclusive(|&byte| byte == b'\n');
    let signature = lines.next().unwrap_or_default();
    if !matches!(hdr_line(signature), Some(b"#?RADIANCE" | b"#?RGBE")) {
        return Err(error("expected Radiance HDR signature"));
    }
    let mut header = b"#?RADIANCE\n".to_vec();
    let mut consumed = signature.len();
    for raw in &mut lines {
        let line =
            hdr_line(raw).ok_or_else(|| error("HDR header is truncated or exceeds 64 KiB"))?;
        header.extend_from_slice(line);
        header.push(b'\n');
        consumed += raw.len();
        if line.is_empty() {
            break;
        }
    }
    let raw = lines
        .next()
        .ok_or_else(|| error("HDR header is truncated or exceeds 64 KiB"))?;
    let dimensions =
        hdr_line(raw).ok_or_else(|| error("HDR dimensions are truncated or exceed 64 KiB"))?;
    header.extend_from_slice(dimensions);
    header.push(b'\n');
    consumed += raw.len();
    use std::io::Read;
    let decoder = HdrDecoder::new(Cursor::new(header).chain(&bytes[consumed..]))
        .map_err(|e| error(format!("HDR header: {e}")))?;
    let (width, height) = decoder.dimensions();
    chain_bytes(width, height, format)?;
    let scratch_bytes = usize::try_from(decoder.total_bytes())
        .ok()
        .filter(|&size| size <= MAX_HDR_SCRATCH_BYTES)
        .ok_or_else(|| error("HDR decoded RGB32F buffer exceeds 384 MiB"))?;
    let mut raw = vec![0; scratch_bytes];
    decoder
        .read_image(&mut raw)
        .map_err(|e| error(format!("HDR pixels: {e}")))?;
    let mut pixels = Vec::with_capacity(image_bytes(width, height, format)?);
    for pixel in raw.as_chunks::<12>().0 {
        let mut rgb = [0.0; 3];
        for (value, bytes) in rgb.iter_mut().zip(pixel.as_chunks::<4>().0) {
            *value = f32::from_ne_bytes(*bytes);
            if !value.is_finite() || !(0.0..=f16::MAX.to_f32()).contains(value) {
                return Err(error("HDR sample exceeds finite RGBA16F range"));
            }
        }
        append_hdr(&mut pixels, rgb);
    }
    drop(raw);
    build_texture_with_format(role, format, width, height, pixels)
}

fn hdr_line(raw: &[u8]) -> Option<&[u8]> {
    let line = raw.strip_suffix(b"\n")?;
    Some(line.strip_suffix(b"\r").unwrap_or(line))
}

fn append_hdr(out: &mut Vec<u8>, rgb: [f32; 3]) {
    for value in rgb {
        out.extend_from_slice(&f16::from_f32(value).to_le_bytes());
    }
    out.extend_from_slice(&f16::ONE.to_le_bytes());
}

fn hdr_rgb(pixel: &[u8]) -> [f32; 3] {
    std::array::from_fn(|i| f16::from_le_bytes([pixel[2 * i], pixel[2 * i + 1]]).to_f32())
}

pub(super) fn downsample_hdr(source: &TextureMip) -> TextureMip {
    let width = (source.width / 2).max(1);
    let height = (source.height / 2).max(1);
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 8);
    for y in 0..height {
        let y0 = f64::from(y) * f64::from(source.height) / f64::from(height);
        let y1 = if y + 1 == height {
            f64::from(source.height)
        } else {
            f64::from(y + 1) * f64::from(source.height) / f64::from(height)
        };
        let sy_start = (y0.floor() as u32).min(source.height - 1);
        let sy_end = (y1.ceil() as u32).min(source.height);
        for x in 0..width {
            let x0 = f64::from(x) * f64::from(source.width) / f64::from(width);
            let x1 = if x + 1 == width {
                f64::from(source.width)
            } else {
                f64::from(x + 1) * f64::from(source.width) / f64::from(width)
            };
            let sx_start = (x0.floor() as u32).min(source.width - 1);
            let sx_end = (x1.ceil() as u32).min(source.width);
            let mut sum = [0.0_f64; 3];
            let mut total_weight = 0.0_f64;
            for sy in sy_start..sy_end {
                let wy = (y1.min(f64::from(sy + 1)) - y0.max(f64::from(sy))).max(0.0);
                for sx in sx_start..sx_end {
                    let wx = (x1.min(f64::from(sx + 1)) - x0.max(f64::from(sx))).max(0.0);
                    let weight = wy * wx;
                    if weight == 0.0 {
                        continue;
                    }
                    total_weight += weight;
                    let i = (sy as usize * source.width as usize + sx as usize) * 8;
                    for (sum, channel) in sum.iter_mut().zip(hdr_rgb(&source.bytes[i..i + 8])) {
                        *sum += f64::from(channel) * weight;
                    }
                }
            }
            let denom = if total_weight > 0.0 {
                total_weight
            } else {
                (x1 - x0) * (y1 - y0)
            };
            append_hdr(&mut bytes, sum.map(|sum| (sum / denom) as f32));
        }
    }
    TextureMip {
        width,
        height,
        bytes,
    }
}

/// Return one color mip for an sRGB display surface. Linear HDR is tone-mapped
/// here for 2D UI only. Scene materials upload the original radiance.
pub fn display_rgba8(format: TextureFormat, mip: &TextureMip) -> Option<Cow<'_, [u8]>> {
    match format {
        TextureFormat::Rgba8Srgb => Some(Cow::Borrowed(&mip.bytes)),
        TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb => {
            super::cooked::expand_mip(format, mip).map(Cow::Owned)
        }
        TextureFormat::Rgba16Float => {
            let mut rgba = Vec::with_capacity(mip.bytes.len() / 2);
            for pixel in mip.bytes.as_chunks::<8>().0 {
                rgba.extend(hdr_rgb(pixel).map(|v| from_linear(f64::from(v / (1.0 + v)))));
                rgba.push(255);
            }
            Some(Cow::Owned(rgba))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetStatus, AssetStore};
    use std::{collections::BTreeSet, fs, path::PathBuf, sync::Arc};

    #[test]
    fn tga_normalizes_origins_and_retains_declared_alpha() {
        let rgba = [
            [12, 30, 255, 15],
            [60, 30, 21, 0],
            [50, 95, 92, 255],
            [35, 40, 60, 127],
        ];
        for origin in [0x00, 0x10, 0x20, 0x30] {
            let mut bytes = vec![
                0,
                0,
                10,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                2,
                0,
                2,
                0,
                32,
                origin | 8,
            ];
            bytes.push(3); // One raw packet of four pixels in a run-length encoded image.
            let origin_x = usize::from(origin & 0x10 != 0);
            let origin_y = usize::from(origin & 0x20 == 0);
            for i in 0..4 {
                let [r, g, b, a] = rgba[((i / 2) ^ origin_y) * 2 + ((i % 2) ^ origin_x)];
                bytes.extend([b, g, r, a]);
            }
            let color =
                decode_texture_source(TextureSourceFormat::Tga, &bytes, TextureRole::BaseColor)
                    .unwrap();
            assert_eq!(color.mips[0].bytes.as_slice(), rgba.as_flattened());
            assert_eq!(color.format, TextureFormat::Rgba8Srgb);
            assert_eq!(color.mips[1].bytes[3], 99);
            let data =
                decode_texture_source(TextureSourceFormat::Tga, &bytes, TextureRole::Roughness)
                    .unwrap();
            assert_eq!(data.mips[0].bytes, [12, 60, 50, 35]);
            let mut malformed = bytes.clone();
            malformed[18] = 4; // Packet declares five pixels for a four-pixel image.
            assert!(decode_texture_source(
                TextureSourceFormat::Tga,
                &malformed,
                TextureRole::BaseColor
            )
            .unwrap_err()
            .to_string()
            .contains("packet exceeds checked dimensions"));
            bytes[17] &= 0xf0;
            let opaque =
                decode_texture_source(TextureSourceFormat::Tga, &bytes, TextureRole::BaseColor)
                    .unwrap();
            assert!(opaque.mips[0]
                .bytes
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255));
        }
    }

    #[test]
    fn tga_footer_and_extension_cannot_complete_truncated_pixels() {
        for (extension, developer) in [(false, false), (true, false), (false, true)] {
            let mut bytes = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 32, 0x28];
            bytes.extend([30, 20, 10, 255]); // Only one pixel for the two-pixel header.
            let extra_start = bytes.len() as u32;
            if extension {
                bytes.extend(495u16.to_le_bytes());
                bytes.extend([0; 492]);
                bytes.push(3); // Straight alpha.
            }
            if developer {
                bytes.extend([0; 2]); // No directory entries.
            }
            bytes.extend((if extension { extra_start } else { 0 }).to_le_bytes());
            bytes.extend((if developer { extra_start } else { 0 }).to_le_bytes());
            bytes.extend(b"TRUEVISION-XFILE.\0");
            let error =
                decode_texture_source(TextureSourceFormat::Tga, &bytes, TextureRole::BaseColor)
                    .unwrap_err();
            assert!(
                error.to_string().contains("truncated TGA pixels"),
                "{error}"
            );
        }
    }

    fn hdr(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let mut bytes =
            format!("#?RGBE\r\nFORMAT=32-bit_rle_rgbe\r\n\r\n-Y {height} +X {width}\r\n")
                .into_bytes();
        bytes.extend_from_slice(pixels.as_flattened());
        bytes
    }

    #[test]
    fn hdr_linear_levels_and_cache_survive_failed_project_refresh() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("Assets")).unwrap();
        let source = PathBuf::from("Assets/radiance.HDR");
        let path = root.path().join(&source);
        let inputs = [[128, 32, 16, 132], [128, 64, 0, 129], [128, 64, 0, 130]];
        fs::write(&path, hdr(3, 1, &inputs)).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        let changed = BTreeSet::from([source.clone()]);
        assert!(store.reconcile_project_files(&changed, || true).is_empty());
        let info = store.infos().next().unwrap();
        let id = info.id.clone();
        let first = store.texture_snapshots()[&id].clone();
        assert_eq!(first.format, TextureFormat::Rgba16Float);
        assert_eq!(hdr_rgb(&first.mips[0].bytes[..8]), [8., 2., 1.]);
        let last = hdr_rgb(&first.mips[1].bytes);
        assert!((last[0] - 11. / 3.).abs() < 0.002);
        assert!((last[1] - 3.5 / 3.).abs() < 0.001);
        assert!((last[2] - 1. / 3.).abs() < 0.001);
        let sidecar = fs::read(root.path().join("Assets/radiance.HDR.rotmeta")).unwrap();

        let next = hdr(1, 1, &[[128, 0, 0, 131]]);
        fs::write(&path, &next).unwrap();
        assert!(store.reconcile_project_files(&changed, || true).is_empty());
        let good = store.texture_snapshots()[&id].clone();
        assert_eq!(hdr_rgb(&good.mips[0].bytes), [4., 0., 0.]);
        assert_eq!(
            fs::read(root.path().join("Assets/radiance.HDR.rotmeta")).unwrap(),
            sidecar
        );

        fs::write(&path, hdr(8192, 8192, &[])).unwrap();
        assert!(!store.reconcile_project_files(&changed, || true).is_empty());
        assert!(Arc::ptr_eq(&good, &store.texture_snapshots()[&id]));
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(
            reopened.asset_info(&id).unwrap().status,
            AssetStatus::Invalid
        );
        assert_eq!(reopened.texture(&id).unwrap(), good.as_ref());
        assert!(reopened
            .export_snapshot(&BTreeSet::from([id.clone()]))
            .unwrap()
            .read_sources()
            .is_err());
        fs::write(&path, &next).unwrap();
        let reopened = AssetStore::open(root.path()).unwrap();
        assert_eq!(reopened.asset_info(&id).unwrap().status, AssetStatus::Ready);
        let export = reopened
            .export_snapshot(&BTreeSet::from([id.clone()]))
            .unwrap();
        assert_eq!(export.texture_package_extension(&id), Some("hdr"));
        assert_eq!(export.read_sources().unwrap()[&id], next);
        export
            .read_verified_build_payloads(
                &crate::cook_cache::CookCache(root.path()),
                |id, payload| {
                    let crate::ExportPayload::Bytes(bytes) = payload else {
                        unreachable!()
                    };
                    assert_eq!(bytes, next, "{id} must retain its encoded HDR");
                    assert_eq!(
                        decode_texture_source(
                            TextureSourceFormat::Hdr,
                            &bytes,
                            TextureRole::BaseColor
                        )?,
                        *good
                    );
                    Ok(())
                },
            )
            .unwrap();
        assert!(
            decode_texture_source(TextureSourceFormat::Hdr, &next, TextureRole::Normal).is_err()
        );
    }

    #[test]
    fn hdr_cache_checks_version_and_channels_before_publishing() {
        let encoded = hdr(1, 1, &[[128, 32, 16, 132]]);
        let texture =
            decode_texture_source(TextureSourceFormat::Hdr, &encoded, TextureRole::Emissive)
                .unwrap();
        let hash = crate::digest(&encoded);
        let mut bytes = encode_cache(&hash, &texture).unwrap();
        assert_eq!(bytes[8..12], 8u32.to_le_bytes());
        let read = |bytes: &[u8], role| {
            read_cache(
                bytes,
                bytes.len() as u64,
                &hash,
                role,
                TextureFormat::Rgba16Float,
            )
        };
        assert_eq!(read(&bytes, TextureRole::Emissive).unwrap(), texture);
        assert!(read(&bytes, TextureRole::BaseColor).is_err());
        // A freshly checksummed infinity is still invalid texture data.
        bytes[CACHE_HEADER + 12..CACHE_HEADER + 14].copy_from_slice(&0x7c00u16.to_le_bytes());
        let sum = checksum(&bytes);
        bytes[CACHE_HASH..CACHE_HEADER].copy_from_slice(&sum);
        assert!(read(&bytes, TextureRole::Emissive).is_err());
    }

    #[test]
    fn encoded_and_decoded_texture_limits_are_independent() {
        assert_eq!(
            chain_bytes(8192, 8192, TextureFormat::Rgba8Srgb).unwrap(),
            357_913_940
        );
        let excessive_hdr = hdr(8192, 8192, &[]);
        assert!(decode_texture_source(
            TextureSourceFormat::Hdr,
            &excessive_hdr,
            TextureRole::BaseColor
        )
        .unwrap_err()
        .to_string()
        .contains("mip payload"));
        let excessive_scratch = hdr(8192, 4097, &[]);
        assert!(decode_texture_source(
            TextureSourceFormat::Hdr,
            &excessive_scratch,
            TextureRole::BaseColor
        )
        .unwrap_err()
        .to_string()
        .contains("RGB32F buffer"));
        let excessive_dimension = hdr(8193, 1, &[]);
        assert!(decode_texture_source(
            TextureSourceFormat::Hdr,
            &excessive_dimension,
            TextureRole::BaseColor
        )
        .unwrap_err()
        .to_string()
        .contains("dimensions"));
        let overflowing_light = hdr(1, 1, &[[128, 0, 0, 145]]);
        assert!(decode_texture_source(
            TextureSourceFormat::Hdr,
            &overflowing_light,
            TextureRole::Emissive
        )
        .unwrap_err()
        .to_string()
        .contains("finite RGBA16F range"));

        let valid_hdr = hdr(1, 1, &[[128, 0, 0, 131]]);
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("small.hdr");
        fs::write(&path, &valid_hdr).unwrap();
        let mut store = AssetStore::open(root.path()).unwrap();
        store.import("small", "small.hdr").unwrap();
        let hash = store.asset_info("small").unwrap().hash.clone();
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(TextureSourceFormat::Hdr.source_limit() as u64 + 1)
            .unwrap();
        assert!(store
            .refresh("small")
            .unwrap_err()
            .to_string()
            .contains("byte limit"));
        assert_eq!(store.asset_info("small").unwrap().hash, hash);
        assert_eq!(
            hdr_rgb(&store.texture("small").unwrap().mips[0].bytes),
            [4., 0., 0.]
        );
    }

    #[test]
    fn hdr_mip_downsample_odd_and_narrow_edges_stay_in_bounds_and_accurate() {
        // 5795 is the smallest valid odd dimension <= MAX_TEXTURE_EDGE where
        // f32 `(width - 1 + 1) * source / width` rounds above `source`
        // (2897.0f32 * 5795.0f32 / 2897.0f32 = 5795.0005), causing an OOB panic
        // on the last column or row without clamping / f64 endpoints.
        let make_mip = |width: u32, height: u32, pixel_fn: &dyn Fn(u32, u32) -> [f32; 3]| {
            let mut bytes = Vec::with_capacity(width as usize * height as usize * 8);
            for y in 0..height {
                for x in 0..width {
                    append_hdr(&mut bytes, pixel_fn(x, y));
                }
            }
            TextureMip {
                width,
                height,
                bytes,
            }
        };

        // 5795 x 1 (wide skinny) and 1 x 5795 (tall skinny), full mip chain to 1x1,
        // with distinct radiance on the last pixel so final-edge weighting is verified.
        for (w, h) in [(5795_u32, 1_u32), (1_u32, 5795_u32), (5795_u32, 3_u32)] {
            let mut mip = make_mip(w, h, &|x, y| {
                if (w > 1 && x + 1 == w) || (h > 1 && y + 1 == h) {
                    [8.0, 4.0, 2.0]
                } else {
                    [2.0, 1.0, 0.5]
                }
            });
            // Check exact first-level final pixel weight on the 5795 axis.
            let next = downsample_hdr(&mip);
            assert_eq!(next.width, (w / 2).max(1));
            assert_eq!(next.height, (h / 2).max(1));
            let last_idx =
                ((next.height - 1) as usize * next.width as usize + (next.width - 1) as usize) * 8;
            let last_rgb = hdr_rgb(&next.bytes[last_idx..last_idx + 8]);
            if w == 5795 && h == 1 {
                // Span for x=2896 is [5792.999655, 5795.0]: pixel 5794 (last) has
                // weight 1.0, pixel 5793 has weight 1.0, pixel 5792 has ~0.000345.
                // Expected R ~= (1.0 * 8.0 + 1.000345 * 2.0) / 2.000345 ~= 4.9995.
                assert!((last_rgb[0] - 5.0).abs() < 0.02, "{last_rgb:?}");
                assert!((last_rgb[1] - 2.5).abs() < 0.02, "{last_rgb:?}");
                assert!((last_rgb[2] - 1.25).abs() < 0.02, "{last_rgb:?}");
            } else if w == 1 && h == 5795 {
                assert!((last_rgb[0] - 5.0).abs() < 0.02, "{last_rgb:?}");
                assert!((last_rgb[1] - 2.5).abs() < 0.02, "{last_rgb:?}");
                assert!((last_rgb[2] - 1.25).abs() < 0.02, "{last_rgb:?}");
            } else {
                // 5795 x 3 -> 2897 x 1: rows 0, 1 have edge at x=5794 ([8,4,2]) and
                // non-edge ([2,1,0.5]); row 2 is all [8,4,2]. Average of the 3 rows
                // at the final column is (5.0 + 5.0 + 8.0) / 3 = 6.0.
                assert!((last_rgb[0] - 6.0).abs() < 0.03, "{last_rgb:?}");
                assert!((last_rgb[1] - 3.0).abs() < 0.03, "{last_rgb:?}");
                assert!((last_rgb[2] - 1.5).abs() < 0.03, "{last_rgb:?}");
            }
            // Walk the entire mip chain down to 1x1; uniform regions must stay finite and bounded.
            mip = next;
            while mip.width > 1 || mip.height > 1 {
                mip = downsample_hdr(&mip);
                let tail =
                    ((mip.height - 1) as usize * mip.width as usize + (mip.width - 1) as usize) * 8;
                let rgb = hdr_rgb(&mip.bytes[tail..tail + 8]);
                assert!(
                    rgb.iter().all(|v| v.is_finite() && *v >= 0.5 && *v <= 8.0),
                    "{}x{}: {rgb:?}",
                    mip.width,
                    mip.height
                );
            }
        }

        // Small odd 5x3 texture with exact analytic check of the final row & column.
        let small = make_mip(5, 3, &|x, y| {
            [
                (x + 1) as f32,
                (y + 1) as f32 * 2.0,
                if x == 4 && y == 2 { 10.0 } else { 0.0 },
            ]
        });
        let level1 = downsample_hdr(&small);
        assert_eq!((level1.width, level1.height), (2, 1));
        // x=1 spans [2.5, 5.0]: weights 0.5 for x=2 (3.0), 1.0 for x=3 (4.0), 1.0 for x=4 (5.0) -> mean 4.2.
        // y=0 spans [0.0, 3.0]: weights 1.0 for y=0 (2.0), y=1 (4.0), y=2 (6.0) -> mean 4.0.
        // B channel: only (4, 2) has 10.0 with weight 1.0*1.0 over area 2.5*3.0=7.5 -> 10/7.5 = 4/3.
        let right = hdr_rgb(&level1.bytes[8..16]);
        assert!((right[0] - 4.2).abs() < 0.01, "{right:?}");
        assert!((right[1] - 4.0).abs() < 0.01, "{right:?}");
        assert!((right[2] - (10.0 / 7.5)).abs() < 0.01, "{right:?}");

        // End-to-end Radiance HDR decode of a 5795x1 image builds all 13 mips cleanly.
        let mut inputs = vec![[128, 64, 32, 130]; 5795];
        inputs[5794] = [128, 128, 128, 132];
        let decoded = decode_texture_source(
            TextureSourceFormat::Hdr,
            &hdr(5795, 1, &inputs),
            TextureRole::BaseColor,
        )
        .expect("5795x1 HDR decodes cleanly");
        assert_eq!(decoded.mips.len(), 13);
        assert_eq!(
            (
                decoded.mips.last().unwrap().width,
                decoded.mips.last().unwrap().height
            ),
            (1, 1)
        );
    }
}
