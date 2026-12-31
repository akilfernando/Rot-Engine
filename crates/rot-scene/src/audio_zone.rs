//! Audio Reverb Zone: a box or sphere that sets a bus's reverb while the
//! listener is inside it, blending to the bus's own amount over a distance
//! outside it.
use crate::audio_mixer::{AudioMixerState, MASTER_BUS, SFX_BUS};
use crate::{validate_id, SceneError};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneShape {
    #[default]
    Box,
    Sphere,
}

/// The zone sits at its object's position and turns and scales with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioReverbZone {
    pub shape: ZoneShape,
    /// Full width, height and depth of a box.
    pub size: [f32; 3],
    /// Radius of a sphere.
    pub radius: f32,
    /// The bus whose reverb the zone sets. Not Master.
    pub bus: String,
    /// The reverb amount inside, 0 to 1.
    pub reverb: f32,
    /// How far outside the shape the amount blends back to the bus's own.
    pub blend_distance: f32,
    /// Where zones overlap, the highest wins, then the nearest centre.
    pub priority: i32,
}

impl Default for AudioReverbZone {
    fn default() -> Self {
        Self {
            shape: ZoneShape::Box,
            size: [10.0, 5.0, 10.0],
            radius: 5.0,
            bus: SFX_BUS.into(),
            reverb: 0.5,
            blend_distance: 2.0,
            priority: 0,
        }
    }
}

impl AudioReverbZone {
    pub const MAX_SIZE: f32 = 10_000.0;
    pub const MAX_BLEND: f32 = 1_000.0;
    pub const PRIORITY: std::ops::RangeInclusive<i32> = -1000..=1000;

    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "Audio Reverb Zone {component_id} {what}"
            )))
        };
        if self
            .size
            .iter()
            .any(|axis| !(*axis > 0.0 && *axis <= Self::MAX_SIZE))
        {
            return invalid("size must be above 0 and at most 10000 on each axis.");
        }
        if !(self.radius > 0.0 && self.radius <= Self::MAX_SIZE) {
            return invalid("radius must be above 0 and at most 10000.");
        }
        if !(0.0..=1.0).contains(&self.reverb) {
            return invalid("reverb must be between 0 and 1.");
        }
        if !(0.0..=Self::MAX_BLEND).contains(&self.blend_distance) {
            return invalid("blend distance must be between 0 and 1000.");
        }
        if !Self::PRIORITY.contains(&self.priority) {
            return invalid("priority must be between -1000 and 1000.");
        }
        validate_id(&self.bus)?;
        if self.bus == MASTER_BUS {
            return invalid("cannot use Master; Master has no reverb.");
        }
        Ok(())
    }
}

/// A zone as one frame places it.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneFrame {
    pub zone: AudioReverbZone,
    /// The object's world transform.
    pub world: DMat4,
}

impl ZoneFrame {
    fn centre(&self) -> DVec3 {
        self.world.w_axis.truncate()
    }

    /// Distance from `point` to the shape in world units; 0 inside.
    pub fn distance(&self, point: DVec3) -> f64 {
        match self.zone.shape {
            ZoneShape::Box => box_distance(self.world, self.zone.size, point),
            ZoneShape::Sphere => shape_distance(self.world, point, |local| {
                let radius = f64::from(self.zone.radius);
                if local.length() <= radius {
                    local
                } else {
                    local.normalize_or_zero() * radius
                }
            }),
        }
    }

    /// 1 inside, falling to 0 at the blend distance outside.
    pub fn weight(&self, point: DVec3) -> f64 {
        blend_weight(self.distance(point), self.zone.blend_distance)
    }
}

/// Distance in world units from `point` to a shape placed by `world`, given
/// the shape's nearest point to a local position; 0 inside.
fn shape_distance(world: DMat4, point: DVec3, nearest: impl FnOnce(DVec3) -> DVec3) -> f64 {
    let local = world.inverse().transform_point3(point);
    let nearest = nearest(local);
    if nearest == local {
        return 0.0;
    }
    world.transform_point3(nearest).distance(point)
}

/// Distance in world units from `point` to a box of full `size`, centred on
/// and turning and scaling with `world`; 0 inside. Audio Reverb Zones and
/// Post Process Volumes share it.
pub fn box_distance(world: DMat4, size: [f32; 3], point: DVec3) -> f64 {
    let half = DVec3::from_array(size.map(f64::from)) * 0.5;
    shape_distance(world, point, |local| local.clamp(-half, half))
}

/// 1 at distance 0, falling linearly to 0 at `blend_distance`.
pub fn blend_weight(distance: f64, blend_distance: f32) -> f64 {
    if distance <= 0.0 {
        1.0
    } else if blend_distance <= 0.0 {
        0.0
    } else {
        (1.0 - distance / f64::from(blend_distance)).max(0.0)
    }
}

/// The reverb a bus has with the listener at `listener`: the bus's own
/// amount (Project Settings, or `set_bus_reverb`) moved toward each zone's
/// by that zone's weight. Zones apply lowest priority first and, at equal
/// priority, farthest centre first, so the highest priority, then the
/// nearest centre, has the last word and fully inside it sets the amount.
pub fn zone_reverb(base: f32, bus: &str, zones: &[ZoneFrame], listener: DVec3) -> f32 {
    let mut reaching: Vec<(i32, f64, f64, f32)> = zones
        .iter()
        .filter(|zone| zone.zone.bus == bus)
        .filter_map(|zone| {
            let weight = zone.weight(listener);
            (weight > 0.0).then(|| {
                (
                    zone.zone.priority,
                    zone.centre().distance(listener),
                    weight,
                    zone.zone.reverb,
                )
            })
        })
        .collect();
    reaching.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
    reaching
        .into_iter()
        .fold(base, |amount, (_, _, weight, reverb)| {
            amount + (reverb - amount) * weight as f32
        })
}

/// Every bus's reverb with the zones applied, for buses a zone reaches.
pub fn zone_reverbs(
    mixer: &AudioMixerState,
    zones: &[ZoneFrame],
    listener: Option<[f32; 3]>,
) -> std::collections::BTreeMap<String, f32> {
    let Some(listener) = listener else {
        return Default::default();
    };
    let listener = DVec3::from_array(listener.map(f64::from));
    mixer
        .settings
        .buses
        .iter()
        .filter(|bus| {
            let reaches = |zone: &ZoneFrame| zone.zone.bus == bus.id && zone.weight(listener) > 0.0;
            bus.id != MASTER_BUS && zones.iter().any(reaches)
        })
        .map(|bus| {
            (
                bus.id.clone(),
                zone_reverb(mixer.effects(&bus.id).reverb, &bus.id, zones, listener),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat;

    fn zone(shape: ZoneShape, at: [f64; 3], reverb: f32, priority: i32) -> ZoneFrame {
        ZoneFrame {
            zone: AudioReverbZone {
                shape,
                size: [4.0, 4.0, 4.0],
                radius: 2.0,
                reverb,
                blend_distance: 2.0,
                priority,
                ..AudioReverbZone::default()
            },
            world: DMat4::from_translation(DVec3::from_array(at)),
        }
    }

    #[test]
    fn a_zone_sets_its_amount_inside_and_blends_back_over_its_distance() {
        let room = [zone(ZoneShape::Box, [0.0; 3], 0.8, 0)];
        let at = |x: f64| zone_reverb(0.1, SFX_BUS, &room, DVec3::new(x, 0.0, 0.0));
        assert_eq!(at(0.0), 0.8);
        assert_eq!(at(2.0), 0.8);
        assert!((at(3.0) - 0.45).abs() < 1e-6, "{}", at(3.0));
        assert_eq!(at(4.0), 0.1);
        assert_eq!(at(9.0), 0.1);
        // Another bus is not touched.
        assert_eq!(zone_reverb(0.3, "music", &room, DVec3::ZERO), 0.3);
        let ball = [zone(ZoneShape::Sphere, [0.0; 3], 0.8, 0)];
        let diagonal = DVec3::splat(3.0_f64 / 3.0_f64.sqrt());
        assert!((zone_reverb(0.0, SFX_BUS, &ball, diagonal) - 0.4).abs() < 1e-6);
    }

    #[test]
    fn overlaps_go_to_the_highest_priority_then_the_nearest_centre() {
        let low = zone(ZoneShape::Box, [0.0; 3], 0.2, 0);
        let high = zone(ZoneShape::Box, [1.0, 0.0, 0.0], 0.9, 5);
        let point = DVec3::new(0.5, 0.0, 0.0);
        assert_eq!(
            zone_reverb(0.0, SFX_BUS, &[low.clone(), high.clone()], point),
            0.9
        );
        assert_eq!(zone_reverb(0.0, SFX_BUS, &[high, low.clone()], point), 0.9);
        let near = zone(ZoneShape::Box, [0.6, 0.0, 0.0], 0.7, 0);
        assert_eq!(
            zone_reverb(0.0, SFX_BUS, &[near.clone(), low.clone()], point),
            0.7
        );
        assert_eq!(zone_reverb(0.0, SFX_BUS, &[low, near], point), 0.7);
    }

    #[test]
    fn a_turned_and_scaled_box_measures_in_world_units() {
        let turned = ZoneFrame {
            world: DMat4::from_scale_rotation_translation(
                DVec3::new(2.0, 1.0, 1.0),
                DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
                DVec3::ZERO,
            ),
            ..zone(ZoneShape::Box, [0.0; 3], 1.0, 0)
        };
        // Local X (4 wide, scaled to 8) now lies along world Z.
        assert_eq!(turned.distance(DVec3::new(0.0, 0.0, 3.9)), 0.0);
        assert!((turned.distance(DVec3::new(0.0, 0.0, 5.0)) - 1.0).abs() < 1e-9);
        assert!((turned.distance(DVec3::new(3.0, 0.0, 0.0)) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn zones_refuse_master_and_values_out_of_range() {
        assert!(AudioReverbZone::default().validate("z").is_ok());
        for (zone, message) in [
            (
                AudioReverbZone {
                    bus: MASTER_BUS.into(),
                    ..Default::default()
                },
                "cannot use Master",
            ),
            (
                AudioReverbZone {
                    reverb: 1.5,
                    ..Default::default()
                },
                "reverb must be",
            ),
            (
                AudioReverbZone {
                    radius: 0.0,
                    ..Default::default()
                },
                "radius must be",
            ),
            (
                AudioReverbZone {
                    size: [1.0, -1.0, 1.0],
                    ..Default::default()
                },
                "size must be",
            ),
            (
                AudioReverbZone {
                    blend_distance: f32::NAN,
                    ..Default::default()
                },
                "blend distance",
            ),
            (
                AudioReverbZone {
                    priority: 5000,
                    ..Default::default()
                },
                "priority must be",
            ),
        ] {
            let error = zone.validate("z").unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
        let saved = serde_json::to_value(AudioReverbZone::default()).unwrap();
        assert_eq!(saved["shape"], "box");
    }
}
