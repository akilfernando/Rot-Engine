//! Curl noise for the Particle System's Noise group. Three value-noise
//! fields on one lattice, from integer hashes, are a vector potential; its
//! curl is a smooth flow that neither gathers nor spreads particles. The
//! floats use only add, multiply and floor, so a run repeats exactly on every
//! machine. The shader of Simulate on GPU works out the same field.
use super::ParticleNoise;
use glam::Vec3;

/// The scroll offset wraps after this many swirls, keeping it precise.
const SCROLL_PERIOD: f64 = 4_096.0;
/// Scales the curl so its typical length is about 1, making the authored
/// strength roughly the speed a particle drifts at.
const NORMALIZE: f32 = 0.6;

/// The field for one tick of one system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseField {
    pub strength: f32,
    pub frequency: f32,
    pub scroll: Vec3,
}

impl NoiseField {
    /// `None` when the system has no noise or its strength is 0, so such a
    /// system does no noise work at all.
    pub fn new(settings: Option<ParticleNoise>, clock: f64) -> Option<Self> {
        let settings = settings.filter(|noise| noise.strength > 0.0)?;
        let scroll = (f64::from(settings.scroll_speed) * clock).rem_euclid(SCROLL_PERIOD) as f32;
        Some(Self {
            strength: settings.strength * NORMALIZE,
            frequency: settings.frequency,
            // The field moves up and a little sideways, as rising air does.
            scroll: Vec3::new(scroll * 0.5, scroll, scroll * 0.25),
        })
    }

    /// The drift at a point, in scene units per second.
    #[inline]
    pub fn drift(&self, position: Vec3) -> Vec3 {
        curl(position * self.frequency - self.scroll) * self.strength
    }
}

/// The curl of the three potentials at a point in lattice units.
#[inline]
fn curl(point: Vec3) -> Vec3 {
    let [gx, gy, gz] = potentials(point).1;
    // Component n of each is potential n's derivative along that axis.
    Vec3::new(gy.z - gz.y, gz.x - gx.z, gx.y - gy.x)
}

/// Three values in -1..1 at a lattice corner, from one hash. Each value is
/// a whole number of 2^-23 steps, so the floats are exact.
#[inline]
fn corner(x: i32, y: i32, z: i32) -> Vec3 {
    let mut hash = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    hash ^= hash >> 16;
    hash = hash.wrapping_mul(0x7feb_352d);
    hash ^= hash >> 15;
    hash = hash.wrapping_mul(0x846c_a68b);
    hash ^= hash >> 16;
    let unit = |bits: u32| (bits >> 8) as f32 * (2.0 / 16_777_216.0) - 1.0;
    Vec3::new(
        unit(hash),
        unit(hash.wrapping_mul(0x9e37_79b1)),
        unit(hash.wrapping_mul(0x85eb_ca6b)),
    )
}

/// The three smoothly blended potentials at a point, one per component, and
/// their derivatives along x, y and z.
#[inline]
fn potentials(point: Vec3) -> (Vec3, [Vec3; 3]) {
    let cell = point.floor();
    let w = point - cell;
    let u = w * w * (Vec3::splat(3.0) - w * 2.0);
    let du = w * (Vec3::ONE - w) * 6.0;
    let [x, y, z] = [cell.x as i32, cell.y as i32, cell.z as i32];
    let (x1, y1, z1) = (x.wrapping_add(1), y.wrapping_add(1), z.wrapping_add(1));
    let a = corner(x, y, z);
    let b = corner(x1, y, z);
    let c = corner(x, y1, z);
    let d = corner(x1, y1, z);
    let e = corner(x, y, z1);
    let f = corner(x1, y, z1);
    let g = corner(x, y1, z1);
    let h = corner(x1, y1, z1);
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + g;
    let k6 = a - b - e + f;
    let k7 = -a + b + c - d + e - f - g + h;
    let value = a
        + k1 * u.x
        + k2 * u.y
        + k3 * u.z
        + k4 * (u.x * u.y)
        + k5 * (u.y * u.z)
        + k6 * (u.z * u.x)
        + k7 * (u.x * u.y * u.z);
    let along_x = (k1 + k4 * u.y + k6 * u.z + k7 * (u.y * u.z)) * du.x;
    let along_y = (k2 + k5 * u.z + k4 * u.x + k7 * (u.z * u.x)) * du.y;
    let along_z = (k3 + k6 * u.x + k5 * u.y + k7 * (u.x * u.y)) * du.z;
    (value, [along_x, along_y, along_z])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_is_smooth_and_its_gradient_is_right() {
        // The analytic derivatives match finite differences, so the curl is
        // the curl of a real potential and carries no divergence.
        let mut largest_error: f32 = 0.0;
        for index in 0..200 {
            let i = index as f32;
            let point = Vec3::new(i * 0.37 - 20.0, i * 0.11 + 3.0, -i * 0.23);
            let (_, analytic) = potentials(point);
            let step = 1e-3;
            for (axis, direction) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
                let numeric = (potentials(point + direction * step).0
                    - potentials(point - direction * step).0)
                    / (2.0 * step);
                largest_error = largest_error.max((analytic[axis] - numeric).abs().max_element());
            }
        }
        assert!(largest_error < 0.02, "{largest_error}");
    }

    #[test]
    fn the_curl_neither_gathers_nor_spreads() {
        let step = 1e-2;
        for index in 0..100 {
            let i = index as f32;
            let point = Vec3::new(i * 0.53, 1.0 - i * 0.29, i * 0.17 + 5.0);
            let divergence = (curl(point + Vec3::X * step).x - curl(point - Vec3::X * step).x
                + curl(point + Vec3::Y * step).y
                - curl(point - Vec3::Y * step).y
                + curl(point + Vec3::Z * step).z
                - curl(point - Vec3::Z * step).z)
                / (2.0 * step);
            assert!(divergence.abs() < 0.05, "{point}: {divergence}");
        }
    }

    #[test]
    fn the_strength_is_about_the_drift_speed() {
        let field = NoiseField::new(Some(ParticleNoise::default()), 0.0).unwrap();
        let samples = 4_000;
        let mut total = 0.0;
        for index in 0..samples {
            let i = index as f32;
            let point = Vec3::new(i * 0.731, i * 0.377 - 50.0, 20.0 - i * 0.913);
            total += field.drift(point).length();
        }
        let mean = total / samples as f32;
        assert!((0.7..1.3).contains(&mean), "mean drift {mean}");
        // Strength 0 is no field at all, and so is no noise.
        let off = ParticleNoise {
            strength: 0.0,
            ..Default::default()
        };
        assert!(NoiseField::new(Some(off), 0.0).is_none());
        assert!(NoiseField::new(None, 0.0).is_none());
    }

    #[test]
    fn the_field_scrolls_with_its_clock() {
        let settings = Some(ParticleNoise {
            scroll_speed: 1.0,
            ..Default::default()
        });
        let point = Vec3::new(1.3, -0.4, 2.2);
        let start = NoiseField::new(settings, 0.0).unwrap().drift(point);
        let later = NoiseField::new(settings, 0.5).unwrap().drift(point);
        assert_ne!(start, later);
        // Without scroll the field holds still.
        let still = NoiseField::new(Some(ParticleNoise::default()), 9.0).unwrap();
        assert_eq!(still.drift(point), start);
    }
}
