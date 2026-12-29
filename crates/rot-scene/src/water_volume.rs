//! The space a Water fills: under its waves, inside its rectangle and down
//! to its Depth. Scripts ask it with `Water:contains`, and a view asks it
//! which part of its picture is under water.
use crate::water::{Water, WAVES};
use glam::{DMat4, DVec3, DVec4};

/// The least a Water's up direction may point up, as the height of its
/// normal: one turned onto its side or upside down holds nothing.
const LEAST_UP: f64 = 0.02;

/// A Water a view may be under: Underwater is on, and its object's ID.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawWater {
    pub owner_id: std::sync::Arc<str>,
    pub volume: WaterVolume,
}

impl DrawWater {
    /// None for a Water with Underwater off, or with no space under it.
    pub fn resolve(owner_id: &str, water: &Water, world: DMat4) -> Option<Self> {
        water
            .underwater
            .then(|| WaterVolume::new(water, world))?
            .map(|volume| Self {
                owner_id: owner_id.into(),
                volume,
            })
    }
}

/// A Water where its object places it in the world.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterVolume {
    pub water: Water,
    world: DMat4,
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
            world,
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
    /// Play, with the waves `height_at` gives.
    pub fn surface_at(&self, x: f64, z: f64, time: f32) -> f64 {
        let rest = self.rest.x + self.rest.y * x + self.rest.z * z;
        rest + f64::from(self.water.height_at(x as f32, z as f32, time))
    }

    /// The grid the surface is drawn on: rows that take a world X and Z (and
    /// 1) to its columns and to its rows, and how many it has of each.
    pub fn cells(&self) -> ([DVec3; 2], [u32; 2]) {
        let counts = self.water.grid_cells().unwrap_or([1, 1]);
        // `water::grid` counts its rows from the far side.
        let sides = [(self.rows[0], 1.0), (self.rows[2], -1.0)];
        let rows = std::array::from_fn(|side| {
            let (row, way) = sides[side];
            let scale = way * f64::from(counts[side]) / f64::from(self.water.size[side]);
            // A point of the surface at rest is as high as `rest` says.
            DVec3::new(
                (row.x + row.y * self.rest.y) * scale,
                (row.z + row.y * self.rest.z) * scale,
                (row.w + row.y * self.rest.x) * scale + 0.5 * f64::from(counts[side]),
            )
        });
        (rows, counts)
    }

    /// The world height of the drawn surface over `x`, `z` after `time`
    /// seconds of Play: flat triangles between [`Self::surface_at`] at the
    /// grid's corners.
    pub fn drawn_at(&self, x: f64, z: f64, time: f32) -> f64 {
        let (rows, counts) = self.cells();
        let [column, row] = rows.map(|row| row.dot(DVec3::new(x, z, 1.0)));
        let first = [column, row];
        let first: [f64; 2] =
            std::array::from_fn(|i| first[i].floor().clamp(0.0, f64::from(counts[i]) - 1.0));
        let to_world = glam::DMat2::from_cols(rows[0].truncate(), rows[1].truncate())
            .transpose()
            .inverse();
        let corner = |right: f64, up: f64| {
            let moved = to_world * glam::dvec2(first[0] + right - column, first[1] + up - row);
            self.surface_at(x + moved.x, z + moved.y, time)
        };
        let (right, up) = (column - first[0], row - first[1]);
        let (near, far) = (corner(0.0, 0.0), corner(1.0, 1.0));
        if right >= up {
            let side = corner(1.0, 0.0);
            near + right * (side - near) + up * (far - side)
        } else {
            let side = corner(0.0, 1.0);
            near + up * (side - near) + right * (far - side)
        }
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

    /// How far a world point is from the water at rest; 0 inside it.
    pub fn distance(&self, at: DVec3) -> f64 {
        let [across, along] = self.water.size.map(|side| f64::from(side) * 0.5);
        let nearest = self.local(at).clamp(
            DVec3::new(-across, -f64::from(self.water.depth), -along),
            DVec3::new(across, 0.0, along),
        );
        self.world.transform_point3(nearest).distance(at)
    }

    /// Whether any of `points`, which lie within `radius` of the first, may
    /// be in the water at `time`, by its waves or as it is drawn. It may say yes for points just outside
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
        // A drawn point is as high as corners up to one cell away.
        let (rows, _) = self.cells();
        let cell: f64 = rows.iter().map(|row| 1.0 / row.truncate().length()).sum();
        let radius = radius + cell;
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

    /// Whether all of `points`, and so all between them, are in the water and
    /// at least `below` under its lowest trough.
    pub fn holds_deep(&self, points: &[DVec3], below: f64) -> bool {
        let [across, along] = self.water.size.map(|side| f64::from(side) * 0.5);
        let lowest = f64::from(self.water.wave_height) + below;
        points.iter().all(|&at| {
            let local = self.local(at);
            local.x.abs() <= across
                && local.z.abs() <= along
                && local.y >= -f64::from(self.water.depth)
                && at.y < self.rest.x + self.rest.y * at.x + self.rest.z * at.z - lowest
        })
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
        assert_eq!(volume.distance(at(2.0, 4.0, -2.0)), 0.0);
        assert!((volume.distance(at(8.0, 9.0, -2.0)) - 5.0).abs() < 1e-12);
    }

    /// `drawn_at` is the mesh the surface draws, moved as its shader moves it.
    #[test]
    fn the_drawn_height_is_the_height_of_the_grids_triangles() {
        let placed = DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 1.0, 1.5),
            DQuat::from_rotation_z(0.1) * DQuat::from_rotation_y(0.7),
            at(3.0, 5.0, -2.0),
        );
        let (volume, time) = (WaterVolume::new(&pond(), placed).unwrap(), 1.7);
        let mesh = volume.water.surface_mesh().unwrap();
        let corners: Vec<DVec3> = (mesh.vertices.iter())
            .map(|vertex| {
                let [x, _, z] = vertex.position.map(f64::from);
                let mut world = placed.transform_point3(at(x * 0.8, 0.0, z * 0.4));
                world.y += f64::from(volume.water.height_at(world.x as f32, world.z as f32, time));
                world
            })
            .collect();
        let mut coarse: f64 = 0.0;
        for triangle in mesh.indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|i| corners[triangle[i] as usize]);
            for [i, j, k] in [[0.98, 0.01, 0.01], [0.3, 0.3, 0.4], [0.1, 0.8, 0.1]] {
                let point = a * i + b * j + c * k;
                let drawn = volume.drawn_at(point.x, point.z, time);
                assert!((drawn - point.y).abs() < 1e-5, "{drawn} {point}");
                coarse = coarse.max((volume.surface_at(point.x, point.z, time) - drawn).abs());
            }
        }
        // Its triangles cut across the waves, but by little.
        assert!((0.005..0.15).contains(&coarse), "{coarse}");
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

    #[test]
    fn points_are_deep_only_when_all_are_below_every_trough() {
        let volume = WaterVolume::new(&pond(), DMat4::IDENTITY).unwrap();
        let deep = |points: &[DVec3]| volume.holds_deep(points, 0.1);
        assert!(deep(&[at(0.0, -0.51, 0.0), at(3.9, -2.9, 1.9)]));
        assert!(
            !deep(&[at(0.0, -0.49, 0.0), at(0.0, -1.0, 0.0)]),
            "a trough"
        );
        assert!(!deep(&[at(0.0, -1.0, 0.0), at(4.1, -1.0, 0.0)]), "Size");
        assert!(!deep(&[at(0.0, -1.0, 0.0), at(0.0, -3.1, 0.0)]), "Depth");
    }

    /// A frame lists the waters a camera can be under, where their objects
    /// are, and none that is off or has Underwater off.
    #[test]
    fn a_frame_lists_the_waters_that_show_from_below() {
        let object = |id: &str, underwater: bool, on: bool, parent: Option<&str>| {
            serde_json::json!({"id":id, "name":id, "enabled":true, "parent":parent,
                "transform":{"translation":[1.0, 2.0, 0.0], "rotation":[0.0, 0.0, 0.0],
                    "scale":[1.0, 1.0, 1.0]},
                "components":[{"id":format!("{id}-water"), "enabled":on, "type":"water",
                    "wave_height":0.0, "underwater":underwater}]})
        };
        let file = serde_json::json!({"format":"rot-scene", "format_version":23, "scene":{
        "id":"waters", "objects":[
            object("sea", true, true, None),
            object("pool", true, true, Some("sea")),
            object("plain", false, true, None),
            object("off", true, false, None),
        ]}});
        let scene =
            crate::component_scene::ComponentScene::read_json(file.to_string().as_bytes()).unwrap();
        let frame =
            crate::ComponentDrawPlan::build_initial_frame(&scene, 1, &Default::default()).unwrap();
        let found: Vec<_> = (frame.hierarchy().unwrap().waters().iter())
            .map(|water| (&*water.owner_id, water.volume.surface_at(0.0, 0.0, 0.0)))
            .collect();
        assert_eq!(found, [("sea", 2.0), ("pool", 4.0)]);
    }
}
