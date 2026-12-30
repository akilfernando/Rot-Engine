//! A Light Probe Volume's baked file and its per-object blend.
//!
//! The file is a Radiance HDR, published like a lighting bake: nineteen
//! texels a probe in probe order. The first is white for a usable probe and
//! black for one inside solid scenery; then the positive and the negative
//! parts of its nine irradiance coefficients, since RGBE holds no sign.
use glam::{Mat4, Vec3};
use rot_scene::{light_probe_volume, LightProbeSh, ResolvedLightProbeVolume};

/// Texels each probe takes in the baked file.
pub const TEXELS_PER_PROBE: usize = 1 + 2 * COEFFICIENTS;
const COEFFICIENTS: usize = 9;

/// One baked probe: its coefficients, or `None` inside solid scenery.
pub type BakedProbe = Option<LightProbeSh>;

/// The baked file for these probes, in probe order.
pub fn encode(probes: &[BakedProbe]) -> Vec<u8> {
    let mut texels = Vec::with_capacity(probes.len() * TEXELS_PER_PROBE);
    for probe in probes {
        match probe {
            Some(sh) => {
                texels.push([1.0; 3]);
                texels.extend(sh.iter().map(|rgb| rgb.map(|value| value.max(0.0))));
                texels.extend(sh.iter().map(|rgb| rgb.map(|value| (-value).max(0.0))));
            }
            None => texels.extend([[0.0; 3]; TEXELS_PER_PROBE]),
        }
    }
    crate::bake_inputs::encode_hdr(&texels)
}

/// What a volume's bake read: the static scenery, lights and sky
/// (`bake_inputs::Collected::inputs`) and where its probes are. A different
/// value means out of date.
pub fn inputs(scenery: &str, positions: &[[f64; 3]]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"rot light probe volume 1\0");
    hasher.update(scenery.as_bytes());
    hasher.update((positions.len() as u64).to_le_bytes());
    for position in positions {
        for value in position {
            // Millimetres: moving a probe by less changes nothing it sees.
            hasher.update(((value * 1000.0).round() as i64).to_le_bytes());
        }
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Why a baked volume lights nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileProblem {
    /// The texture is not in the project, or not imported yet.
    Missing,
    /// It does not hold this volume's probes.
    Damaged,
}

/// Read `count` probes from the imported texture of a baked file.
pub fn decode(
    texture: Option<&rot_assets::Texture>,
    count: usize,
) -> Result<Vec<BakedProbe>, FileProblem> {
    let texture = texture.ok_or(FileProblem::Missing)?;
    let bytes = texture
        .mips
        .first()
        .filter(|_| texture.format == rot_assets::TextureFormat::Rgba16Float)
        .map(|mip| mip.bytes.as_slice())
        .ok_or(FileProblem::Damaged)?;
    if bytes.len() < count * TEXELS_PER_PROBE * 8 {
        return Err(FileProblem::Damaged);
    }
    let texel = |index: usize| -> [f32; 3] {
        let at = index * 8;
        std::array::from_fn(|channel| {
            half::f16::from_le_bytes([bytes[at + 2 * channel], bytes[at + 2 * channel + 1]])
                .to_f32()
        })
    };
    let mut probes = Vec::with_capacity(count);
    for probe in 0..count {
        let first = probe * TEXELS_PER_PROBE;
        let usable = texel(first);
        if usable.iter().any(|value| !value.is_finite()) {
            return Err(FileProblem::Damaged);
        }
        if usable[0] < 0.5 {
            probes.push(None);
            continue;
        }
        let mut sh = [[0.0; 3]; COEFFICIENTS];
        for (coefficient, rgb) in sh.iter_mut().enumerate() {
            let positive = texel(first + 1 + coefficient);
            let negative = texel(first + 1 + COEFFICIENTS + coefficient);
            *rgb = std::array::from_fn(|channel| positive[channel] - negative[channel]);
        }
        if sh.iter().flatten().any(|value| !value.is_finite()) {
            return Err(FileProblem::Damaged);
        }
        probes.push(Some(sh));
    }
    Ok(probes)
}

/// A baked volume as the frame blends it.
pub(super) struct Volume {
    to_local: Mat4,
    world: Mat4,
    half: Vec3,
    /// Grid cells per unit along each local axis.
    cells: Vec3,
    probes: [u32; 3],
    blend: f32,
    /// Coefficients times intensity, `None` for an unusable probe.
    sh: Vec<Option<[[f32; 4]; COEFFICIENTS]>>,
}

impl Volume {
    /// What a kept image compares (`still_image`).
    pub(super) fn sum(&self, sum: &mut crate::still_image::Sum) {
        sum.bytes(&self.to_local.to_cols_array());
        sum.bytes(&self.world.to_cols_array());
        sum.bytes(&self.half.to_array());
        sum.bytes(&self.cells.to_array());
        sum.add(self.probes);
        sum.add(self.blend.to_bits());
        for probe in &self.sh {
            sum.add(probe.is_some());
            if let Some(coefficients) = probe {
                sum.bytes(coefficients);
            }
        }
    }

    pub(super) fn new(
        volume: &ResolvedLightProbeVolume,
        texture: Option<&rot_assets::Texture>,
    ) -> Result<Self, FileProblem> {
        let count = volume.probes.iter().map(|&n| n as usize).product();
        let baked = decode(texture, count)?;
        let world = volume.world.as_mat4();
        let size = Vec3::from_array(volume.size);
        let steps = Vec3::from_array(volume.probes.map(|n| n.max(2) as f32 - 1.0));
        Ok(Self {
            to_local: world.inverse(),
            world,
            half: size * 0.5,
            cells: steps / size,
            probes: volume.probes,
            blend: volume.blend_distance,
            sh: baked
                .into_iter()
                .map(|probe| {
                    probe.map(|sh| sh.map(|[r, g, b]| [r, g, b, 0.0].map(|v| v * volume.intensity)))
                })
                .collect(),
        })
    }

    /// The volume's weight at `point`, and its blend of the eight probes
    /// around it added to `into` at that weight. Allocates nothing.
    pub(super) fn add(&self, point: Vec3, scale: f32, into: &mut [[f32; 4]; COEFFICIENTS]) -> f32 {
        let local = self.to_local.transform_point3(point);
        let clamped = local.clamp(-self.half, self.half);
        let outside = if clamped == local {
            0.0
        } else {
            self.world.transform_point3(clamped).distance(point)
        };
        let weight = light_probe_volume::face_weight(outside, self.blend) * scale;
        if weight <= 0.0 {
            return 0.0;
        }
        let cell = ((clamped + self.half) * self.cells).to_array();
        let mut corners = light_probe_volume::corner_weights(self.probes, cell);
        if !light_probe_volume::skip_unusable(&mut corners, |probe| {
            self.sh.get(probe as usize).is_some_and(Option::is_some)
        }) {
            return 0.0;
        }
        for (probe, share) in corners {
            if share <= 0.0 {
                continue;
            }
            let Some(Some(sh)) = self.sh.get(probe as usize) else {
                continue;
            };
            for (row, value) in into.iter_mut().zip(sh) {
                for channel in 0..3 {
                    row[channel] += value[channel] * share * weight;
                }
            }
        }
        weight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(level: f32) -> LightProbeSh {
        let mut sh = [[0.0; 3]; COEFFICIENTS];
        sh[0] = [level, level * 0.5, 0.25];
        sh[2] = [-0.6, 0.1, -level];
        sh[8] = [0.03, -0.004, 0.0];
        sh
    }

    fn import(bytes: &[u8]) -> rot_assets::Texture {
        rot_assets::decode_texture_source(
            rot_assets::TextureSourceFormat::Hdr,
            bytes,
            rot_assets::TextureRole::BaseColor,
        )
        .unwrap()
    }

    #[test]
    fn baked_file_is_written_and_read_with_signs_and_unusable_probes() {
        let probes = vec![Some(sh(1.0)), None, Some(sh(3.0)), Some([[0.0; 3]; 9])];
        let bytes = encode(&probes);
        assert!(bytes.starts_with(b"#?RADIANCE"));
        let read = decode(Some(&import(&bytes)), probes.len()).unwrap();
        assert_eq!(read[1], None, "a probe in a wall stays unusable");
        assert_eq!(
            read[3],
            Some([[0.0; 3]; 9]),
            "black is usable, not unusable"
        );
        for (wrote, read) in probes.iter().zip(&read) {
            let (Some(wrote), Some(read)) = (wrote, read) else {
                continue;
            };
            for (a, b) in wrote.iter().zip(read) {
                let peak = a.iter().fold(0.0f32, |peak, v| peak.max(v.abs()));
                for (a, b) in a.iter().zip(b) {
                    assert!((a - b).abs() <= peak * 0.01 + 1e-4, "{wrote:?} {read:?}");
                }
            }
        }
    }

    #[test]
    fn a_missing_or_damaged_file_is_unbaked() {
        assert_eq!(decode(None, 4), Err(FileProblem::Missing));
        let short = import(&encode(&[Some(sh(1.0))]));
        assert_eq!(decode(Some(&short), 300), Err(FileProblem::Damaged));
        let mut png = short.clone();
        png.format = rot_assets::TextureFormat::Rgba8Srgb;
        assert_eq!(decode(Some(&png), 1), Err(FileProblem::Damaged));
    }
}
