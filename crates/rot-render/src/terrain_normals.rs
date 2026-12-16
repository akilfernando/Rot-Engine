//! Painted terrain layers' normal maps. Material binding 4 is a 2D array:
//! every material binds its Normal map there as a one-layer array. A
//! terrain material with layer normal maps binds a four-layer stack built
//! here instead: the Normal map, then layers 1 to 3's normal maps, at one
//! size in RGBA8 with full mip chains. A missing map is a flat layer.
use rot_assets::{cooked_texture, Texture, TextureFormat, TextureRole};
use std::sync::Arc;

/// The largest side of a stack. Larger sources are resampled down to it.
pub(super) const MAX_STACK_SIDE: u32 = 2048;
const FLAT: [u8; 4] = [128, 128, 255, 255];

/// A built stack: four layers, each a full mip chain of RGBA8 unit normals.
pub(super) struct Stack {
    pub width: u32,
    pub height: u32,
    /// `layers[layer][level]` holds that mip's tight RGBA8 rows.
    pub layers: [Vec<Vec<u8>>; 4],
}

/// Whether a stack can read `source` as a normal map.
pub(super) fn usable(source: &Texture) -> bool {
    source.role == TextureRole::Normal
        && matches!(
            source.format,
            TextureFormat::Rgba8Unorm | TextureFormat::Bc5Unorm
        )
        && rot_assets::validate_texture(source).is_ok()
}

fn levels(width: u32, height: u32) -> usize {
    (32 - width.max(height).leading_zeros()) as usize
}

fn level_size(width: u32, height: u32, level: usize) -> (u32, u32) {
    ((width >> level).max(1), (height >> level).max(1))
}

/// Build the stack of the base Normal map and three layer normal maps.
/// Sources that cannot be read are flat; every layer takes the largest
/// width and height present, capped at [`MAX_STACK_SIDE`].
pub(super) fn build(sources: [Option<&Arc<Texture>>; 4]) -> Stack {
    let sources = sources.map(|source| source.filter(|source| usable(source)));
    let width = sources
        .iter()
        .flatten()
        .map(|source| source.width)
        .max()
        .unwrap_or(1)
        .min(MAX_STACK_SIDE);
    let height = sources
        .iter()
        .flatten()
        .map(|source| source.height)
        .max()
        .unwrap_or(1)
        .min(MAX_STACK_SIDE);
    let count = levels(width, height);
    let layers = sources.map(|source| match source {
        None => (0..count)
            .map(|level| {
                let (w, h) = level_size(width, height, level);
                FLAT.repeat((w * h) as usize)
            })
            .collect(),
        // An RGB normal map already at the stack's size keeps its own mips.
        Some(source)
            if source.format == TextureFormat::Rgba8Unorm
                && source.width == width
                && source.height == height
                && source.mips.len() == count =>
        {
            source.mips.iter().map(|mip| mip.bytes.clone()).collect()
        }
        Some(source) => chain(
            resample(&decode(source), source.width, source.height, width, height),
            width,
            height,
            count,
        ),
    });
    Stack {
        width,
        height,
        layers,
    }
}

/// Level 0's unit normals of a usable source.
fn decode(source: &Texture) -> Vec<[f32; 3]> {
    let mip = &source.mips[0];
    let unit = |byte: u8| f32::from(byte) * (2.0 / 255.0) - 1.0;
    match source.format {
        TextureFormat::Bc5Unorm => {
            let pixels = cooked_texture::expand_mip(source.format, mip).unwrap_or_default();
            pixels
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[r, g]| {
                    let (x, y) = (unit(r), unit(g));
                    [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()]
                })
                .collect()
        }
        _ => mip
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, _]| [unit(r), unit(g), unit(b)])
            .collect(),
    }
}

/// Bilinear resampling that wraps at the edges, as the map repeats.
fn resample(texels: &[[f32; 3]], from_w: u32, from_h: u32, to_w: u32, to_h: u32) -> Vec<[f32; 3]> {
    if texels.len() != (from_w * from_h) as usize {
        return vec![[0.0, 0.0, 1.0]; (to_w * to_h) as usize];
    }
    if (from_w, from_h) == (to_w, to_h) {
        return texels.to_vec();
    }
    let at = |x: i64, y: i64| {
        let x = x.rem_euclid(i64::from(from_w)) as usize;
        let y = y.rem_euclid(i64::from(from_h)) as usize;
        texels[y * from_w as usize + x]
    };
    let mut out = Vec::with_capacity((to_w * to_h) as usize);
    for y in 0..to_h {
        let fy = (y as f32 + 0.5) * from_h as f32 / to_h as f32 - 0.5;
        let (y0, ty) = (fy.floor() as i64, fy - fy.floor());
        for x in 0..to_w {
            let fx = (x as f32 + 0.5) * from_w as f32 / to_w as f32 - 0.5;
            let (x0, tx) = (fx.floor() as i64, fx - fx.floor());
            let mut sum = [0.0; 3];
            for (dx, dy, weight) in [
                (0, 0, (1.0 - tx) * (1.0 - ty)),
                (1, 0, tx * (1.0 - ty)),
                (0, 1, (1.0 - tx) * ty),
                (1, 1, tx * ty),
            ] {
                let texel = at(x0 + dx, y0 + dy);
                for (value, part) in sum.iter_mut().zip(texel) {
                    *value += part * weight;
                }
            }
            out.push(sum);
        }
    }
    out
}

fn encode(normal: [f32; 3]) -> [u8; 4] {
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let unit = if length > 1e-6 && length.is_finite() {
        normal.map(|value| value / length)
    } else {
        [0.0, 0.0, 1.0]
    };
    let [x, y, z] = unit.map(|value| ((value * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
    [x, y, z, 255]
}

/// Level 0 and its box-filtered mips down to one texel, renormalized as
/// imported normal maps are.
fn chain(level0: Vec<[f32; 3]>, width: u32, height: u32, count: usize) -> Vec<Vec<u8>> {
    let mut levels = Vec::with_capacity(count);
    let mut current = level0;
    let (mut w, mut h) = (width, height);
    for level in 0..count {
        levels.push(current.iter().flat_map(|&normal| encode(normal)).collect());
        if level + 1 == count {
            break;
        }
        let (next_w, next_h) = level_size(width, height, level + 1);
        let mut next = Vec::with_capacity((next_w * next_h) as usize);
        for y in 0..next_h {
            for x in 0..next_w {
                let mut sum = [0.0; 3];
                for (sx, sy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let px = (x * 2 + sx).min(w - 1);
                    let py = (y * 2 + sy).min(h - 1);
                    let texel = current[(py * w + px) as usize];
                    for (value, part) in sum.iter_mut().zip(texel) {
                        *value += part;
                    }
                }
                next.push(sum);
            }
        }
        current = next;
        (w, h) = (next_w, next_h);
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_assets::TextureMip;

    fn normal_map(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Arc<Texture> {
        let mut mips = Vec::new();
        let (mut w, mut h) = (width, height);
        loop {
            let bytes = (0..h)
                .flat_map(|y| (0..w).flat_map(|x| texel(x, y)).collect::<Vec<_>>())
                .collect();
            mips.push(TextureMip {
                width: w,
                height: h,
                bytes,
            });
            if w == 1 && h == 1 {
                break;
            }
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        Arc::new(Texture {
            sampling: Default::default(),
            role: TextureRole::Normal,
            format: TextureFormat::Rgba8Unorm,
            width,
            height,
            mips,
        })
    }

    #[test]
    fn a_stack_keeps_a_matching_map_and_flattens_missing_layers() {
        let base = normal_map(4, 4, |x, _| [100 + x as u8, 128, 250, 255]);
        let stack = build([Some(&base), None, None, None]);
        assert_eq!((stack.width, stack.height), (4, 4));
        assert_eq!(stack.layers[0].len(), 3, "4, 2 and 1 texels wide");
        let source: Vec<_> = base.mips.iter().map(|mip| mip.bytes.clone()).collect();
        assert_eq!(
            stack.layers[0], source,
            "the base map's own texels and mips"
        );
        for layer in &stack.layers[1..] {
            assert!(layer
                .iter()
                .all(|mip| mip.chunks(4).all(|texel| texel == FLAT)));
        }
    }

    #[test]
    fn smaller_maps_are_resampled_to_the_largest_and_wrong_roles_are_flat() {
        let base = normal_map(8, 2, |_, _| [128, 128, 255, 255]);
        let ridge = normal_map(2, 2, |x, _| {
            if x == 0 {
                [218, 128, 218, 255]
            } else {
                [38, 128, 218, 255]
            }
        });
        let mut colour = (*ridge).clone();
        colour.role = TextureRole::BaseColor;
        let colour = Arc::new(colour);
        let stack = build([Some(&base), Some(&ridge), Some(&colour), None]);
        assert_eq!((stack.width, stack.height), (8, 2));
        assert_eq!(stack.layers[1].len(), 4, "8, 4, 2 and 1 texels wide");
        let row: Vec<_> = stack.layers[1][0]
            .chunks(4)
            .take(8)
            .map(|texel| texel[0])
            .collect();
        assert!(
            row.iter().any(|&red| red > 170) && row.iter().any(|&red| red < 86),
            "{row:?}"
        );
        assert!(stack.layers[2]
            .iter()
            .all(|mip| mip.chunks(4).all(|texel| texel == FLAT)));
        // The last mip of a ridge that averages to flat stays a unit normal.
        assert_eq!(stack.layers[1][3], vec![128, 128, 255, 255]);
    }
}
