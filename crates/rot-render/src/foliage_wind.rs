//! Foliage wind in the vertex stage.
//!
//! A Foliage instance with a Wind Response above 0 carries a tag in its
//! instance's `color`, which no built-in shader otherwise reads:
//! `[response, lowest mesh Y, zones, -1]`. The tag is fixed, so a swaying field
//! uploads no instance data from frame to frame. Each view's camera uniform
//! (and each shadow pass's parameters) carries the wind now:
//! `[lean X, lean Z, turns, _]`, the scene's heading times its Strength and
//! the sways completed by the game's clock. `foliage_sway` in the scene,
//! surface, selection and shadow shaders adds
//! `lean * response * sway(turns, phase) * height` to each vertex, where
//! height is the vertex's world height above the mesh's lowest point and
//! the phase comes from the plant's world X and Z. [`offset`] is the same
//! sum on the CPU, for tests.
//!
//! In a scene with Wind Zones the tag's `zones` is one more than the place of
//! the first one in the view's matrices, where each takes two after the bones
//! ([`Zones`]). `zone_lean` in the shaders adds their wind at the plant's
//! base, times response and height. Without a zone `zones` is 0, no matrix
//! is added and the shaders end where they did.
use glam::Mat4;
use rot_scene::wind::Wind;
use rot_scene::wind_zone::{WindField, ZoneAt, MAX_LEAN};

/// `color.w` of an instance that carries a wind tag.
pub(crate) const TAG: f32 = -1.0;

/// The instance tag for a plant with `response` whose mesh's lowest point
/// is `lowest_y` in mesh space, in a view with `zones`.
pub(crate) fn tag(response: f32, lowest_y: f32, zones: &Zones) -> [f32; 4] {
    // A float holds a place exactly up to 2^24 matrices, a gigabyte.
    let first = zones.first.map_or(0.0, |first| (first + 1) as f32);
    [response, lowest_y, first, TAG]
}

/// The Wind Zones as one view's foliage reads them.
#[derive(Default)]
pub(crate) struct Zones {
    /// The first one's place in the view's matrices.
    first: Option<usize>,
    /// Two for each zone, which follow the view's bones.
    pub rows: Vec<Mat4>,
    /// The most they lean a plant, in metres per metre of height.
    lean: f32,
}

impl Zones {
    /// `zones` at `time`, placed after `bones` matrices.
    pub fn new(zones: &[ZoneAt], time: f32, bones: usize) -> Self {
        if zones.is_empty() {
            return Self::default();
        }
        let field = WindField::over(Wind::default(), zones, time);
        let placed = field.zones();
        let rows: Vec<Mat4> = (placed.iter().enumerate())
            .flat_map(|(index, zone)| {
                let [a, b, c, d, e, f, g, h] = zone.rows(placed.len() - index - 1);
                [[a, b, c, d], [e, f, g, h]].map(|columns| Mat4::from_cols_array_2d(&columns))
            })
            .collect();
        Self {
            first: (!rows.is_empty()).then_some(bones),
            rows,
            lean: most_lean(zones),
        }
    }
}

/// The most `zones` lean a plant, in metres per metre of height.
pub(crate) fn most_lean(zones: &[ZoneAt]) -> f32 {
    let all: f32 = zones.iter().map(|at| at.zone.strength).sum();
    all.min(MAX_LEAN)
}

/// The wind a view's shaders read at `time` seconds of the game's clock.
pub(crate) fn uniform(wind: Wind, time: f32) -> [f32; 4] {
    if wind.is_calm() {
        return [0.0; 4];
    }
    let [x, z] = wind.heading();
    [x * wind.strength, z * wind.strength, wind.turns(time), 0.0]
}

/// How far, in world units, a plant `height` tall can lean under `wind` and
/// `zones` with `response`: the most its box grows sideways.
pub(crate) fn reach(wind: Wind, zones: &Zones, response: f32, height: f32) -> f32 {
    (wind.strength + zones.lean) * response * height.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Mat4, Vec3, Vec4};
    use rot_scene::wind;

    /// The world offset `foliage_sway` adds to a vertex at `local` (mesh space)
    /// of an instance with `tag` and `model`, under the view `wind`.
    fn offset(tag: [f32; 4], model: Mat4, local: Vec3, wind: [f32; 4]) -> Vec3 {
        if tag[3] > -0.5 {
            return Vec3::ZERO;
        }
        let height = (model * Vec4::new(0.0, local.y - tag[1], 0.0, 0.0))
            .y
            .max(0.0);
        let base = model.w_axis;
        let sway = wind::sway_at(wind[2], wind::phase(base.x, base.z));
        Vec3::new(wind[0], 0.0, wind[1]) * (tag[0] * sway * height)
    }

    fn breeze() -> Wind {
        Wind {
            direction: 0.0,
            strength: 0.5,
            speed: 0.5,
        }
    }

    #[test]
    fn displacement_is_zero_at_the_base_and_rises_with_height() {
        let model = Mat4::from_translation(Vec3::new(3.0, 0.0, -2.0))
            * Mat4::from_scale(Vec3::new(1.0, 2.0, 1.0));
        let tag = tag(0.8, -0.5, &Zones::default());
        let wind = uniform(breeze(), 0.3);
        assert_eq!(
            offset(tag, model, Vec3::new(0.2, -0.5, 0.1), wind),
            Vec3::ZERO
        );
        let low = offset(tag, model, Vec3::new(0.0, 0.0, 0.0), wind);
        let high = offset(tag, model, Vec3::new(0.0, 0.5, 0.0), wind);
        assert!(low.x > 0.0 && high.x > low.x, "{low} {high}");
        // Linear in height, along the wind (+X), and never vertical.
        assert!((high.x - 2.0 * low.x).abs() < 1e-5);
        assert_eq!((high.y, high.z), (0.0, 0.0));
        // Untagged instances, calm wind and a zero response never move.
        assert_eq!(
            offset(model.x_axis.to_array(), model, Vec3::Y, wind),
            Vec3::ZERO
        );
        assert_eq!(
            offset(tag, model, Vec3::Y, uniform(Wind::default(), 0.3)),
            Vec3::ZERO
        );
        assert_eq!(
            offset(
                super::tag(0.0, -0.5, &Zones::default()),
                model,
                Vec3::Y,
                wind
            ),
            Vec3::ZERO
        );
        // Direction 90 blows toward +Z.
        let north = uniform(
            Wind {
                direction: 90.0,
                ..breeze()
            },
            0.3,
        );
        let moved = offset(tag, model, Vec3::Y, north);
        assert!(moved.z > 0.0 && moved.x.abs() < 1e-6, "{moved}");
    }

    #[test]
    fn plants_sway_out_of_step_and_the_same_time_gives_the_same_pose() {
        let tag = tag(1.0, 0.0, &Zones::default());
        let wind = uniform(breeze(), 1.1);
        let tops: Vec<f32> = (0..8)
            .map(|i| {
                let model = Mat4::from_translation(Vec3::new(i as f32 * 0.37, 0.0, 1.5));
                offset(tag, model, Vec3::Y, wind).x
            })
            .collect();
        let spread = tops.iter().cloned().fold(f32::MIN, f32::max)
            - tops.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread > 0.1, "neighbours sway apart: {tops:?}");
        // Paused: the game's clock does not move, so neither does a plant.
        // Replay: the same clock gives the same offsets.
        let model = Mat4::from_translation(Vec3::new(0.4, 0.0, 1.5));
        let at = |time: f32| offset(tag, model, Vec3::Y, uniform(breeze(), time));
        assert_eq!(at(7.25), at(7.25));
        assert_ne!(at(7.25), at(7.75));
        // One sway takes 1 / speed seconds.
        assert!((at(0.4) - at(2.4)).length() < 1e-5);
        // The renderer's sway agrees with the scene's lean.
        let lean = breeze().lean(1.0, 1.1, wind::phase(0.4, 1.5));
        assert!((at(1.1).x - lean[0]).abs() < 1e-5, "{} {:?}", at(1.1), lean);
    }
}
