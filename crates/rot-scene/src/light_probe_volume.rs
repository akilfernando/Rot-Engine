//! A Light Probe Volume: a box of baked diffuse Light Probes on a regular
//! grid. Its baked values live in a generated `.hdr` asset beside the scene,
//! so the scene file holds only the asset ID and what the bake read.
use crate::SceneError;
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};

/// Fewest and most probes along one axis.
pub const MIN_AXIS_PROBES: u32 = 2;
pub const MAX_AXIS_PROBES: u32 = 8;
/// Most probes one volume holds.
pub const MAX_VOLUME_PROBES: u32 = 256;

/// The volume sits at its object's position and turns and scales with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LightProbeVolume {
    /// Full width, height and depth of the box.
    pub size: [f32; 3],
    /// Probes along X, Y and Z, corners included.
    pub probes: [u32; 3],
    pub intensity: f32,
    /// How far outside the box its light fades to single probes or the sky.
    pub blend_distance: f32,
    /// Absent until baked. An unbaked volume lights nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baked: Option<BakedProbeVolume>,
}

impl Default for LightProbeVolume {
    fn default() -> Self {
        Self {
            size: [8.0, 3.0, 8.0],
            probes: [4, 2, 4],
            intensity: 1.0,
            blend_distance: 1.0,
            baked: None,
        }
    }
}

/// Where a volume's baked probes are, and what the bake read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BakedProbeVolume {
    /// Asset ID of the `Assets/BakedLighting/<sha>.hdr` texture.
    pub texture: String,
    /// Hex SHA-256 of the static scenery, lights, sky and probe positions
    /// the bake read. A different value means out of date.
    pub inputs: String,
}

fn invalid(message: &str) -> SceneError {
    SceneError::Invalid(format!("Light Probe Volume {message}"))
}

impl LightProbeVolume {
    pub fn validate(&self) -> Result<(), SceneError> {
        if self
            .size
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(invalid("requires a finite positive size."));
        }
        if self
            .probes
            .iter()
            .any(|count| !(MIN_AXIS_PROBES..=MAX_AXIS_PROBES).contains(count))
            || self.probe_count() > MAX_VOLUME_PROBES as usize
        {
            return Err(invalid(
                "requires 2 to 8 probes along each axis and at most 256 in all.",
            ));
        }
        if !self.intensity.is_finite() || self.intensity < 0.0 {
            return Err(invalid("requires a finite nonnegative intensity."));
        }
        if !self.blend_distance.is_finite() || self.blend_distance < 0.0 {
            return Err(invalid("requires a finite nonnegative blend distance."));
        }
        if let Some(baked) = &self.baked {
            crate::validate_id(&baked.texture)?;
            if baked.inputs.len() != 64 || !baked.inputs.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("inputs must be a SHA-256 in hex."));
            }
        }
        Ok(())
    }

    pub fn probe_count(&self) -> usize {
        self.probes.iter().map(|&count| count as usize).product()
    }

    /// Every probe's world position, X fastest, then Y, then Z: the order
    /// the baked texture stores them in.
    pub fn probe_positions(&self, world: DMat4) -> Vec<[f64; 3]> {
        let size = DVec3::from_array(self.size.map(f64::from));
        let [nx, ny, nz] = self.probes;
        let step = |index: u32, count: u32| f64::from(index) / f64::from(count.max(2) - 1);
        let mut positions = Vec::with_capacity(self.probe_count());
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let t = DVec3::new(step(x, nx), step(y, ny), step(z, nz));
                    let local = (t - DVec3::splat(0.5)) * size;
                    positions.push(world.transform_point3(local).to_array());
                }
            }
        }
        positions
    }

    pub fn resolve(&self, id: &str, world: DMat4) -> Option<ResolvedLightProbeVolume> {
        let baked = self.baked.as_ref()?;
        (world.is_finite() && world.determinant().abs() > 1e-12).then(|| ResolvedLightProbeVolume {
            id: id.into(),
            world,
            size: self.size,
            probes: self.probes,
            intensity: self.intensity,
            blend_distance: self.blend_distance,
            texture: baked.texture.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedLightProbeVolume {
    pub id: String,
    /// The owner's world transform.
    pub world: DMat4,
    pub size: [f32; 3],
    pub probes: [u32; 3],
    pub intensity: f32,
    pub blend_distance: f32,
    pub texture: String,
}

impl ResolvedLightProbeVolume {
    /// How fully the volume lights a world-space point: one inside the box,
    /// easing to zero over the blend distance outside it.
    pub fn weight_at(&self, point: [f32; 3]) -> f32 {
        let point = glam::DVec3::from_array(point.map(f64::from));
        let half = glam::DVec3::from_array(self.size.map(f64::from)) * 0.5;
        let local = self.world.inverse().transform_point3(point);
        let clamped = local.clamp(-half, half);
        if clamped == local {
            return 1.0;
        }
        let outside = self.world.transform_point3(clamped).distance(point);
        face_weight(outside as f32, self.blend_distance)
    }
}

/// The eight probes around a point at grid coordinates `cell` (0 to
/// `probes - 1` along each axis, clamped) and their trilinear weights,
/// which sum to one. Probe indices are in [`LightProbeVolume::probe_positions`]
/// order.
pub fn corner_weights(probes: [u32; 3], cell: [f32; 3]) -> [(u32, f32); 8] {
    let mut low = [0u32; 3];
    let mut fraction = [0f32; 3];
    for axis in 0..3 {
        let last = probes[axis].max(2) - 1;
        let at = cell[axis].clamp(0.0, last as f32);
        let floor = (at.floor() as u32).min(last - 1);
        low[axis] = floor;
        fraction[axis] = at - floor as f32;
    }
    let index = |x: u32, y: u32, z: u32| x + probes[0] * (y + probes[1] * z);
    std::array::from_fn(|corner| {
        let bit = |axis: usize| (corner >> axis) as u32 & 1;
        let weight = (0..3)
            .map(|axis| {
                if bit(axis) == 1 {
                    fraction[axis]
                } else {
                    1.0 - fraction[axis]
                }
            })
            .product();
        (
            index(low[0] + bit(0), low[1] + bit(1), low[2] + bit(2)),
            weight,
        )
    })
}

/// Give unusable probes' shares to the usable ones in proportion. Returns
/// false when none of the eight is usable.
pub fn skip_unusable(corners: &mut [(u32, f32); 8], usable: impl Fn(u32) -> bool) -> bool {
    let mut kept = 0.0;
    for (index, weight) in corners.iter_mut() {
        if usable(*index) {
            kept += *weight;
        } else {
            *weight = 0.0;
        }
    }
    if kept <= 1e-6 {
        // A point exactly on an unusable probe: share among usable corners.
        let usable_count = corners.iter().filter(|(index, _)| usable(*index)).count();
        if usable_count == 0 {
            return false;
        }
        for (index, weight) in corners.iter_mut() {
            *weight = if usable(*index) {
                1.0 / usable_count as f32
            } else {
                0.0
            };
        }
        return true;
    }
    for (_, weight) in corners.iter_mut() {
        *weight /= kept;
    }
    true
}

/// The volume's weight at `distance` outside its box: one inside, easing to
/// zero at `blend` outside, as a Light Probe eases out at its radius.
pub fn face_weight(distance: f32, blend: f32) -> f32 {
    if distance <= 0.0 {
        return 1.0;
    }
    if distance >= blend {
        return 0.0;
    }
    let t = 1.0 - distance / blend;
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{Component, ComponentScene};
    use crate::ComponentDrawPlan;
    use serde_json::json;

    const INPUTS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn volume_round_trips_and_unbaked_volumes_stay_short() {
        let volume = LightProbeVolume::default();
        assert_eq!(
            serde_json::to_value(&volume).unwrap(),
            json!({"size":[8.0,3.0,8.0],"probes":[4,2,4],"intensity":1.0,"blend_distance":1.0})
        );
        let baked = LightProbeVolume {
            size: [6.0, 2.5, 4.0],
            probes: [8, 4, 8],
            intensity: 2.0,
            blend_distance: 0.5,
            baked: Some(BakedProbeVolume {
                texture: "kiln-volume".into(),
                inputs: INPUTS.into(),
            }),
        };
        let text = serde_json::to_string(&Component::LightProbeVolume(baked.clone())).unwrap();
        assert!(text.contains("\"type\":\"light_probe_volume\""), "{text}");
        let back: Component = serde_json::from_str(&text).unwrap();
        assert_eq!(back, Component::LightProbeVolume(baked.clone()));
        assert!(baked.validate().is_ok());
        assert!(serde_json::from_value::<LightProbeVolume>(json!({"sh":[]})).is_err());
    }

    #[test]
    fn limits_are_refused() {
        let with = |edit: fn(&mut LightProbeVolume)| {
            let mut volume = LightProbeVolume::default();
            edit(&mut volume);
            volume.validate()
        };
        assert!(with(|v| v.probes = [8, 4, 8]).is_ok(), "256 in all");
        for edit in [
            (|v: &mut LightProbeVolume| v.probes = [1, 2, 2]) as fn(&mut LightProbeVolume),
            |v| v.probes = [9, 2, 2],
            |v| v.probes = [8, 8, 8],
            |v| v.probes = [8, 5, 8],
            |v| v.size = [0.0, 1.0, 1.0],
            |v| v.size = [f32::INFINITY, 1.0, 1.0],
            |v| v.intensity = -1.0,
            |v| v.intensity = f32::NAN,
            |v| v.blend_distance = -0.1,
            |v| {
                v.baked = Some(BakedProbeVolume {
                    texture: "kiln".into(),
                    inputs: "short".into(),
                })
            },
            |v| {
                v.baked = Some(BakedProbeVolume {
                    texture: "../kiln".into(),
                    inputs: INPUTS.into(),
                })
            },
        ] {
            assert!(with(edit).is_err());
        }
    }

    #[test]
    fn scene_resolves_only_baked_enabled_volumes_in_world_space() {
        let bytes = serde_json::to_vec(&json!({"format":"rot-scene","format_version":23,"scene":{
            "id":"room","objects":[{"id":"room","name":"Room","enabled":true,"parent":null,
                "transform":{"translation":[4,1,0],"rotation":[0,0,0],"scale":[1,1,1]},
                "components":[
                    {"type":"light_probe_volume","id":"grid","enabled":true,
                     "baked":{"texture":"grid-light","inputs":INPUTS}},
                    {"type":"light_probe_volume","id":"unbaked","enabled":true},
                    {"type":"light_probe_volume","id":"off","enabled":false,
                     "baked":{"texture":"grid-light","inputs":INPUTS}}
                ]}]
        }}))
        .unwrap();
        let scene = ComponentScene::read_json(bytes.as_slice()).unwrap();
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
        let volumes = frame.hierarchy().unwrap().light_probe_volumes();
        assert_eq!(volumes.len(), 1);
        assert_eq!(volumes[0].id, "grid");
        assert_eq!(volumes[0].texture, "grid-light");
        assert_eq!(
            volumes[0].world.w_axis.truncate(),
            DVec3::new(4.0, 1.0, 0.0)
        );
        let positions = LightProbeVolume::default().probe_positions(volumes[0].world);
        assert_eq!(positions.len(), 32);
        assert_eq!(positions[0], [0.0, -0.5, -4.0]);
        assert!(
            (positions[1][0] - 8.0 / 3.0).abs() < 1e-9,
            "{:?}",
            positions[1]
        );
        assert_eq!(positions[31], [8.0, 2.5, 4.0]);
    }

    #[test]
    fn a_probe_point_takes_that_probe_alone_and_a_cell_centre_takes_eight_equally() {
        let probes = [3, 2, 4];
        let at_probe = corner_weights(probes, [1.0, 1.0, 2.0]);
        let index = 1 + 3 * (1 + 2 * 2);
        let total: f32 = at_probe.iter().map(|(_, w)| w).sum();
        assert!((total - 1.0).abs() < 1e-6);
        for (probe, weight) in at_probe {
            let expected = if probe == index { 1.0 } else { 0.0 };
            assert!((weight - expected).abs() < 1e-6, "{at_probe:?}");
        }
        let centre = corner_weights(probes, [0.5, 0.5, 1.5]);
        let mut seen: Vec<u32> = centre.iter().map(|(probe, _)| *probe).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 8);
        assert!(centre.iter().all(|(_, w)| (w - 0.125).abs() < 1e-6));
        // Beyond the grid the nearest face holds.
        let outside = corner_weights(probes, [-3.0, 0.0, 9.0]);
        assert!(outside
            .iter()
            .all(|&(probe, w)| (w == 0.0) || (probe == 3 * 2 * 3 && w == 1.0)));
    }

    #[test]
    fn an_unusable_probes_share_goes_to_the_others() {
        let mut centre = corner_weights([2, 2, 2], [0.5, 0.5, 0.5]);
        assert!(skip_unusable(&mut centre, |probe| probe != 0));
        for (probe, weight) in centre {
            let expected = if probe == 0 { 0.0 } else { 1.0 / 7.0 };
            assert!((weight - expected).abs() < 1e-6, "{centre:?}");
        }
        // On an unusable probe, its usable neighbours share.
        let mut on = corner_weights([2, 2, 2], [0.0, 0.0, 0.0]);
        assert!(skip_unusable(&mut on, |probe| probe != 0));
        let total: f32 = on.iter().map(|(_, w)| w).sum();
        assert!((total - 1.0).abs() < 1e-6, "{on:?}");
        assert!(on
            .iter()
            .all(|&(probe, weight)| probe != 0 || weight == 0.0));
        let mut none = corner_weights([2, 2, 2], [0.5, 0.5, 0.5]);
        assert!(!skip_unusable(&mut none, |_| false));
    }

    #[test]
    fn faces_ease_out_over_the_blend_distance() {
        assert_eq!(face_weight(-1.0, 1.0), 1.0);
        assert_eq!(face_weight(0.0, 1.0), 1.0);
        assert!((face_weight(0.5, 1.0) - 0.5).abs() < 1e-6);
        assert_eq!(face_weight(1.0, 1.0), 0.0);
        assert_eq!(face_weight(0.1, 0.0), 0.0);
    }
}
