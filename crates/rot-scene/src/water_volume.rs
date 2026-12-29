//! The space a Water fills: under its waves, inside its rectangle and down
//! to its Depth. Scripts ask it with `Water:contains`, and a view asks it
//! which part of its picture is under water.
use crate::water::{Water, WAVES};
use glam::{DMat4, DVec3, DVec4};

/// The least a Water's up direction may point up, as the height of its
/// normal: one turned onto its side or upside down holds nothing.
const LEAST_UP: f64 = 0.02;

/// A Water where its object places it in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterVolume {
    pub water: Water,
    /// Rows that take a world point into the object's own space, before its
    /// scale: across the Size, up from the surface at rest, along the Size.
    rows: [DVec4; 3],
    /// The surface at rest: its height at the world's origin, and how much
    /// that height grows along X and along Z.
    rest: DVec3,
}

impl WaterVolume {
    /// None for a Water that has no space under it: scaled to nothing, or
    /// turned so its surface does not face up.
    pub fn new(water: &Water, world: DMat4) -> Option<Self> {
        let inverse = world.inverse();
        if !inverse.is_finite() {
            return None;
        }
        let rows = [inverse.row(0), inverse.row(1), inverse.row(2)];
        let up = rows[1].truncate();
        if up.y < LEAST_UP * up.length() {
            return None;
        }
        let slope = [-up.x / up.y, -up.z / up.y];
        let origin = world.w_axis;
        Some(Self {
            water: water.clone(),
            rows,
            rest: DVec3::new(
                origin.y - slope[0] * origin.x - slope[1] * origin.z,
                slope[0],
                slope[1],
            ),
        })
    }

    /// A world point in the object's own space, before its scale.
    fn local(&self, at: DVec3) -> DVec3 {
        let at = at.extend(1.0);
        DVec3::from_array(self.rows.map(|row| row.dot(at)))
    }

    /// The world height of the surface over `x`, `z` after `time` seconds of
    /// Play, as it is drawn.
    pub fn surface_at(&self, x: f64, z: f64, time: f32) -> f64 {
        let rest = self.rest.x + self.rest.y * x + self.rest.z * z;
        rest + f64::from(self.water.height_at(x as f32, z as f32, time))
    }

    /// Whether the water holds a world point after `time` seconds of Play:
    /// inside its rectangle, below its waves and above its Depth.
    pub fn contains(&self, at: DVec3, time: f32) -> bool {
        let local = self.local(at);
        let [across, along] = self.water.size.map(|side| f64::from(side) * 0.5);
        local.x.abs() <= across
            && local.z.abs() <= along
            && local.y >= -f64::from(self.water.depth)
            && at.y < self.surface_at(at.x, at.z, time)
    }

    /// Whether any of `points`, which lie within `radius` of the first, may
    /// be in the water at `time`. It may say yes for points just outside
    /// and never no for one inside.
    pub fn may_hold(&self, points: &[DVec3], radius: f64, time: f32) -> bool {
        let Some(&first) = points.first() else {
            return false;
        };
        let highest = f64::from(self.water.wave_height);
        // The waves cannot rise faster than all three at their steepest.
        let steepest: f64 = WAVES
            .iter()
            .map(|wave| {
                highest * f64::from(wave.height) * std::f64::consts::TAU
                    / f64::from(
                        (self.water.wave_length * wave.length).max(crate::water::MIN_WAVE_LENGTH),
                    )
            })
            .sum();
        let wave = f64::from((self.water).height_at(first.x as f32, first.z as f32, time));
        let wave = (wave + steepest * radius).min(highest);
        let [across, along] = self.water.size.map(|side| f64::from(side) * 0.5);
        let local: Vec<DVec3> = points.iter().map(|&at| self.local(at)).collect();
        // Some corner on the inner side of each face of the box.
        let some = |test: &dyn Fn(&DVec3) -> bool| local.iter().any(test);
        some(&|at| at.x <= across)
            && some(&|at| at.x >= -across)
            && some(&|at| at.z <= along)
            && some(&|at| at.z >= -along)
            && some(&|at| at.y >= -f64::from(self.water.depth))
            && points
                .iter()
                .any(|at| at.y < self.rest.x + self.rest.y * at.x + self.rest.z * at.z + wave)
    }

    /// Rows that take a world point to -1..1 across the Size, 0..-1 from the
    /// surface at rest down to the Depth, and -1..1 along the Size.
    pub fn box_rows(&self) -> [DVec4; 3] {
        let [across, along] = self.water.size.map(|side| f64::from(side) * 0.5);
        [
            self.rows[0] / across,
            self.rows[1] / f64::from(self.water.depth),
            self.rows[2] / along,
        ]
    }

    /// The surface at rest: its height at the world's origin and its growth
    /// along X and Z.
    pub fn rest(&self) -> DVec3 {
        self.rest
    }
}

/// Which of `waters` holds a world point after `time` seconds of Play. Where
/// several do, the one whose surface is highest there, as for buoyancy; the
/// first of equals.
pub fn water_at<'a>(
    waters: impl IntoIterator<Item = &'a WaterVolume>,
    at: DVec3,
    time: f32,
) -> Option<&'a WaterVolume> {
    let mut best: Option<(f64, &WaterVolume)> = None;
    for volume in waters {
        if !volume.contains(at, time) {
            continue;
        }
        let height = volume.surface_at(at.x, at.z, time);
        if best.is_none_or(|(found, _)| height > found) {
            best = Some((height, volume));
        }
    }
    best.map(|(_, volume)| volume)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    fn pond() -> Water {
        Water {
            size: [8.0, 4.0],
            depth: 3.0,
            wave_height: 0.4,
            ..Water::default()
        }
    }

    fn at(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z)
    }

    #[test]
    fn a_point_is_held_under_the_waves_inside_the_size_and_above_the_depth() {
        let volume =
            WaterVolume::new(&pond(), DMat4::from_translation(at(1.0, 5.0, -2.0))).unwrap();
        for step in 0..60 {
            let time = step as f32 * 0.21;
            for (x, z) in [(1.0, -2.0), (4.5, -0.5), (-2.5, -3.5)] {
                let surface = 5.0 + f64::from(volume.water.height_at(x as f32, z as f32, time));
                assert!((volume.surface_at(x, z, time) - surface).abs() < 1e-12);
                assert!(volume.contains(at(x, surface - 1e-4, z), time));
                assert!(!volume.contains(at(x, surface + 1e-4, z), time));
            }
        }
        let held = |x, y, z| volume.contains(at(x, y, z), 0.0);
        assert!(held(4.99, 4.0, -2.0) && !held(5.01, 4.0, -2.0), "Size X");
        assert!(held(1.0, 4.0, -0.01) && !held(1.0, 4.0, 0.01), "Size Z");
        assert!(held(1.0, 2.01, -2.0) && !held(1.0, 1.99, -2.0), "Depth");
        assert!(!held(1.0, f64::NAN, -2.0));
    }

    #[test]
    fn it_follows_the_objects_turn_lean_and_scale() {
        // A quarter turn swaps the sides; the parent's scale stretches the
        // rectangle and the Depth, and never the waves.
        let turned = DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 1.5, 2.0),
            DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            DVec3::ZERO,
        );
        let volume = WaterVolume::new(&pond(), turned).unwrap();
        let held = |x, y, z| volume.contains(at(x, y, z), 0.0);
        assert!(held(3.9, -1.0, 7.9) && !held(4.1, -1.0, 0.0) && !held(0.0, -1.0, 8.1));
        assert!(held(0.0, -4.49, 0.0) && !held(0.0, -4.51, 0.0));
        let crest = (0..400)
            .map(|step| volume.surface_at(0.0, 0.0, step as f32 * 0.05))
            .fold(f64::MIN, f64::max);
        assert!((0.3..=0.4).contains(&crest), "{crest}");
        // Leaning ten degrees, the surface is the plane it is drawn on.
        let slope = 10_f64.to_radians();
        let calm = Water {
            wave_height: 0.0,
            ..pond()
        };
        let leaning =
            DMat4::from_rotation_translation(DQuat::from_rotation_z(slope), at(0.0, 1.0, 0.0));
        let volume = WaterVolume::new(&calm, leaning).unwrap();
        let drawn = leaning.transform_point3(at(3.0, 0.0, 0.0));
        assert!((volume.surface_at(drawn.x, drawn.z, 0.0) - drawn.y).abs() < 1e-12);
        assert!(volume.contains(drawn - at(0.0, 0.01, 0.0), 0.0));
        assert!(!volume.contains(drawn + at(0.0, 0.01, 0.0), 0.0));
        // Mirrored water still has its space below; water on its side or
        // upside down, or scaled to nothing, has none.
        let scaled = |scale| WaterVolume::new(&calm, DMat4::from_scale(scale));
        assert!(scaled(at(-1.0, 1.0, 1.0))
            .unwrap()
            .contains(at(1.0, -1.0, 0.0), 0.0));
        assert!(scaled(at(1.0, 0.0, 1.0)).is_none());
        for turn in [90_f64, 180.0] {
            let over = DMat4::from_rotation_x(turn.to_radians());
            assert!(WaterVolume::new(&calm, over).is_none(), "{turn}");
        }
    }

    #[test]
    fn of_several_waters_the_highest_surface_holds_the_point() {
        let place = |y: f64, x: f64| {
            let calm = Water {
                wave_height: 0.0,
                ..pond()
            };
            WaterVolume::new(&calm, DMat4::from_translation(at(x, y, 0.0))).unwrap()
        };
        let waters = [place(0.0, 0.0), place(2.0, 0.0), place(0.0, 8.0)];
        let found = |point| {
            water_at(&waters, point, 0.0)
                .map(|found| waters.iter().position(|water| std::ptr::eq(water, found)))
        };
        assert_eq!(
            found(at(0.0, 1.0, 0.0)),
            Some(Some(1)),
            "only the upper one"
        );
        assert_eq!(
            found(at(0.0, -0.5, 0.0)),
            Some(Some(1)),
            "both: the highest"
        );
        assert_eq!(
            found(at(0.0, -2.0, 0.0)),
            Some(Some(0)),
            "under the upper's Depth"
        );
        assert_eq!(found(at(8.0, -0.5, 0.0)), Some(Some(2)), "beside them");
        assert_eq!(found(at(0.0, 2.5, 0.0)), None);
        assert_eq!(found(at(30.0, -0.5, 0.0)), None);
    }

    #[test]
    fn a_patch_of_points_is_never_missed() {
        let lean = DQuat::from_rotation_z(0.1) * DQuat::from_rotation_y(0.7);
        let volume = WaterVolume::new(
            &pond(),
            DMat4::from_rotation_translation(lean, at(0.5, 0.2, 0.1)),
        )
        .unwrap();
        let (mut maybe, mut inside) = (0, 0);
        // A small square, as a camera's near plane is, moved all through and
        // around the water.
        for step in 0..20_000 {
            let share = |by: f64| (f64::from(step) * by).fract() * 2.0 - 1.0;
            let middle = at(
                share(0.754_877) * 6.0,
                share(0.569_840) * 5.0,
                share(0.438_579) * 4.0,
            );
            let turn =
                DQuat::from_rotation_y(share(0.31) * 3.0) * DQuat::from_rotation_x(share(0.77));
            let corners = [
                (0.0, 0.0),
                (-1.0, -1.0),
                (1.0, -1.0),
                (-1.0, 1.0),
                (1.0, 1.0),
            ]
            .map(|(x, y)| middle + turn * at(x * 0.1, y * 0.06, 0.0));
            let time = step as f32 * 0.013;
            let holds = corners.iter().any(|&corner| volume.contains(corner, time));
            let may = volume.may_hold(&corners, 0.12, time);
            assert!(may || !holds, "step {step}");
            maybe += usize::from(may);
            inside += usize::from(holds);
        }
        assert!(
            inside > 2_000 && maybe < inside * 5 / 4,
            "{inside} of {maybe}"
        );
        assert!(!volume.may_hold(&[], 0.1, 0.0));
    }
}
