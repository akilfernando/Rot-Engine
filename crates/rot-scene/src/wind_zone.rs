//! Wind with a place: the Wind Zone component, and the one function that
//! says how the air moves at a point.
//!
//! [`WindField::at`] is the scene's Wind and every enabled Wind Zone at a
//! point and a moment, as a direction times a strength. Foliage, particles
//! and Dynamic bodies all read it: foliage in the vertex stage, which has the
//! zones as [`PlacedZone::rows`] and does the same sum (`zone_wind` in the
//! scene, surface, selection and shadow shaders), the others here. It holds
//! no state, so the same time and the same poses give the same wind in Play,
//! in the editor's preview and in a replay.
//!
//! A zone's wind at a point is
//!
//! `direction * strength * share * (1 - gusts * (1 + sin(TAU * turn)) / 2)`
//!
//! where `share` fades from the middle to the edge by Falloff, and `turn` is
//! `speed * time - along / GUST_LENGTH`, so gusts travel with the wind.
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

use crate::component_scene::{Component, ComponentScene};
use crate::wind::{sway_at, Wind};
use crate::SceneError;

/// Scene units from one gust to the next, downwind.
pub const GUST_LENGTH: f32 = 8.0;
/// How fast wind of strength 1 speeds up a body or particle whose Wind is 1,
/// in units per second squared.
pub const PUSH: f32 = 10.0;
/// The Wind of a Rigid Body or a Particle System: how much the wind pushes it.
pub const AMOUNT: std::ops::RangeInclusive<f32> = 0.0..=100.0;
/// The most the zones at a plant lean it together, in metres per metre of
/// height: as far as the scene's own Wind can.
pub const MAX_LEAN: f32 = 1.0;
/// The `vec4`s a zone takes in the shaders' matrices.
pub const ROWS: usize = 8;

/// Where a Wind Zone blows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindShape {
    /// Everywhere.
    Scene,
    /// Inside a box of `size`.
    #[default]
    Box,
    /// Inside a sphere of `radius`.
    Sphere,
}

/// Sits at its object's position and turns and scales with it. Blows along
/// the object's forward, `-Z`, or outward from its middle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindZone {
    pub shape: WindShape,
    /// Full width, height and depth of the box, before the object's scale.
    pub size: [f32; 3],
    /// Of the sphere, before the object's scale.
    pub radius: f32,
    /// Blow away from the middle instead of along the object's forward.
    pub outward: bool,
    /// As the scene's Wind Strength: 1 leans a plant a metre for each metre
    /// of its height.
    pub strength: f32,
    /// 0 to 1: how much of the strength is gone between two gusts.
    pub gusts: f32,
    /// Gusts per second.
    pub speed: f32,
    /// 0 to 1: how much the wind fades from the middle to the edge.
    pub falloff: f32,
}

impl Default for WindZone {
    fn default() -> Self {
        Self {
            shape: WindShape::Box,
            size: [4.0; 3],
            radius: 2.0,
            outward: false,
            strength: 0.5,
            gusts: 0.25,
            speed: 1.0,
            falloff: 0.5,
        }
    }
}

impl WindZone {
    pub const MAX_SIZE: f32 = 10_000.0;
    pub const MAX_STRENGTH: f32 = 10.0;
    /// Gusts per second.
    pub const MAX_SPEED: f32 = crate::wind::MAX_SPEED;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let sized = |value: f32| value > 0.0 && value <= Self::MAX_SIZE;
        let share = |value: f32| (0.0..=1.0).contains(&value);
        let checks = [
            (
                self.size.iter().all(|axis| sized(*axis)),
                "size must be above 0 and at most 10000 on each axis.",
            ),
            (
                sized(self.radius),
                "radius must be above 0 and at most 10000.",
            ),
            (
                (0.0..=Self::MAX_STRENGTH).contains(&self.strength),
                "strength must be between 0 and 10.",
            ),
            (share(self.gusts), "gusts must be between 0 and 1."),
            (
                (0.0..=Self::MAX_SPEED).contains(&self.speed),
                "speed must be between 0 and 10.",
            ),
            (share(self.falloff), "falloff must be between 0 and 1."),
        ];
        match checks.iter().find(|(holds, _)| !holds) {
            Some((_, what)) => Err(SceneError::Invalid(format!(
                "Wind Zone {component_id} {what}"
            ))),
            None => Ok(()),
        }
    }

    /// The zone at `matrix` and `time` seconds of the game's clock; none when
    /// it blows nothing there.
    pub fn placed(&self, matrix: &DMat4, time: f32) -> Option<PlacedZone> {
        if self.strength <= 0.0 {
            return None;
        }
        let forward = (-matrix.z_axis.truncate()).try_normalize();
        let direction = match self.outward {
            true => DVec3::ZERO,
            false => forward?,
        };
        let half = match self.shape {
            WindShape::Scene => None,
            WindShape::Box => Some(DVec3::from_array(self.size.map(f64::from)) * 0.5),
            WindShape::Sphere => Some(DVec3::splat(f64::from(self.radius))),
        };
        let reach = match half {
            None => [[0.0; 3]; 3],
            Some(half) => {
                // A zero scale on any axis leaves nothing to be inside.
                if !matrix.determinant().is_normal() {
                    return None;
                }
                let into = glam::DMat3::from_mat4(*matrix).inverse();
                std::array::from_fn(|axis| (into.row(axis) / half[axis]).as_vec3().to_array())
            }
        };
        let placed = PlacedZone {
            reach,
            round: self.shape != WindShape::Box,
            centre: matrix.w_axis.truncate().as_vec3().to_array(),
            direction: direction.as_vec3().to_array(),
            outward: self.outward,
            strength: self.strength,
            falloff: self.falloff,
            gusts: self.gusts,
            turns: Wind {
                speed: self.speed,
                ..Wind::default()
            }
            .turns(time),
        };
        let finite = |values: &[f32; 3]| values.iter().all(|value| value.is_finite());
        (finite(&placed.centre) && placed.reach.iter().all(finite)).then_some(placed)
    }
}

/// One zone as it blows at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedZone {
    /// Rows that take an offset from `centre` to a place in the zone, whose
    /// edge is at 1; all 0 for the whole scene.
    pub reach: [[f32; 3]; 3],
    /// The edge is a sphere, not a box.
    pub round: bool,
    pub centre: [f32; 3],
    /// Unit length; 0 when it blows outward.
    pub direction: [f32; 3],
    pub outward: bool,
    pub strength: f32,
    pub falloff: f32,
    pub gusts: f32,
    /// Gusts since the game began, less whole ones.
    pub turns: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// The strength left at `turn` of the gusts.
fn gust(gusts: f32, turn: f32) -> f32 {
    1.0 - gusts * sway_at(turn - turn.floor(), 0.0)
}

impl PlacedZone {
    /// The wind this zone adds at a point. `zone_wind` in the shaders is the
    /// same sum, term by term.
    pub fn at(&self, point: [f32; 3]) -> [f32; 3] {
        let from: [f32; 3] = std::array::from_fn(|axis| point[axis] - self.centre[axis]);
        let place = self.reach.map(|row| dot(row, from));
        let edge = if self.round {
            length(place)
        } else {
            place[0].abs().max(place[1].abs()).max(place[2].abs())
        };
        // Not a number is not inside.
        let inside = edge <= 1.0;
        if !inside {
            return [0.0; 3];
        }
        let (direction, along) = if self.outward {
            let far = length(from);
            // Outward from its very middle is no way at all.
            if far < 1e-6 {
                return [0.0; 3];
            }
            (from.map(|axis| axis / far), far)
        } else {
            (self.direction, dot(self.direction, from))
        };
        let amount = self.strength
            * (1.0 - self.falloff * edge)
            * gust(self.gusts, self.turns - along / GUST_LENGTH);
        direction.map(|axis| axis * amount)
    }

    /// The zone as the shaders read it from two matrices. `after` is how many
    /// more zones follow.
    pub fn rows(&self, after: usize) -> [[f32; 4]; ROWS] {
        let with = |[x, y, z]: [f32; 3], w: f32| [x, y, z, w];
        let flag = |on: bool| f32::from(u8::from(on));
        [
            with(self.reach[0], flag(self.round)),
            with(self.reach[1], flag(self.outward)),
            with(self.reach[2], self.falloff),
            with(self.centre, self.strength),
            with(self.direction, self.gusts),
            [self.turns, after as f32, 0.0, 0.0],
            [0.0; 4],
            [0.0; 4],
        ]
    }
}

/// The air at one moment: the scene's Wind and the zones, in scene order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindField {
    /// The scene's heading times its strength.
    scene: [f32; 2],
    heading: [f32; 2],
    turns: f32,
    zones: Vec<PlacedZone>,
}

impl WindField {
    pub fn new(wind: Wind, zones: Vec<PlacedZone>, time: f32) -> Self {
        let heading = wind.heading();
        Self {
            scene: heading.map(|axis| axis * wind.strength),
            heading,
            turns: wind.turns(time),
            zones,
        }
    }

    /// The wind at `time` seconds of the game's clock.
    pub fn over(wind: Wind, zones: &[ZoneAt], time: f32) -> Self {
        let placed = (zones.iter()).filter_map(|at| at.zone.placed(&at.world, time));
        Self::new(wind, placed.collect(), time)
    }

    pub fn is_calm(&self) -> bool {
        self.scene == [0.0; 2] && self.zones.is_empty()
    }

    /// The scene's Wind as a shader reads it: its heading times its strength
    /// and its heading, then its turns.
    pub fn scene_rows(&self) -> [[f32; 4]; 2] {
        let ([x, z], [along, across]) = (self.scene, self.heading);
        [[x, z, along, across], [self.turns, 0.0, 0.0, 0.0]]
    }

    pub fn zones(&self) -> &[PlacedZone] {
        &self.zones
    }

    /// What the zones add at a point.
    pub fn zones_at(&self, point: [f32; 3]) -> [f32; 3] {
        let mut wind = [0.0; 3];
        for zone in &self.zones {
            let adds = zone.at(point);
            for (axis, add) in wind.iter_mut().zip(adds) {
                *axis += add;
            }
        }
        wind
    }

    /// The wind at a point. The scene's Wind swells and sinks between nothing
    /// and its full strength as it does for plants, in waves that travel
    /// downwind; each plant sways to it in its own time.
    pub fn at(&self, point: [f32; 3]) -> [f32; 3] {
        let mut wind = self.zones_at(point);
        if self.scene != [0.0; 2] {
            let along = point[0] * self.heading[0] + point[2] * self.heading[1];
            let turn = self.turns - along / GUST_LENGTH;
            let sway = sway_at(turn - turn.floor(), 0.0);
            wind[0] += self.scene[0] * sway;
            wind[2] += self.scene[1] * sway;
        }
        wind
    }
}

/// How far the zones lean a plant a metre tall: their wind along the ground,
/// at most [`MAX_LEAN`]. The shaders do the same.
pub fn plant_lean(wind: [f32; 3]) -> [f32; 2] {
    let lean = [wind[0], wind[2]];
    let far = (lean[0] * lean[0] + lean[1] * lean[1]).sqrt();
    if far > MAX_LEAN {
        lean.map(|axis| axis * MAX_LEAN / far)
    } else {
        lean
    }
}

/// A Wind Zone and where its object is.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneAt {
    pub zone: WindZone,
    pub world: DMat4,
}

/// The objects of a scene that hold a Wind Zone, enabled or not, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindZones(Vec<usize>);

impl WindZones {
    pub fn of(scene: &ComponentScene) -> Self {
        let holds = |component: &crate::component_scene::ComponentInstance| {
            matches!(component.kind, Component::WindZone(_))
        };
        Self(
            (scene.objects.iter().enumerate())
                .filter(|(_, object)| object.components.iter().any(holds))
                .map(|(index, _)| index)
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The enabled zones where they are now. `scene` is the one this was made
    /// from, or one with the same objects; `enabled` and `matrices` hold a
    /// value for each.
    pub fn placed(
        &self,
        scene: &ComponentScene,
        enabled: impl Fn(usize) -> bool,
        matrices: &[DMat4],
    ) -> Vec<ZoneAt> {
        let mut placed = Vec::new();
        for &index in &self.0 {
            let (Some(object), Some(matrix)) = (scene.objects.get(index), matrices.get(index))
            else {
                continue;
            };
            if !enabled(index) {
                continue;
            }
            placed.extend(
                object
                    .components
                    .iter()
                    .filter_map(|component| match &component.kind {
                        Component::WindZone(zone) if component.enabled => Some(ZoneAt {
                            zone: zone.clone(),
                            world: *matrix,
                        }),
                        _ => None,
                    }),
            );
        }
        placed
    }
}

#[cfg(test)]
#[path = "wind_zone_tests.rs"]
mod tests;
