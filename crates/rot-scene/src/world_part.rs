//! World Part: a saved scene that is in the game while the active camera, or
//! a chosen object, is near its box. Its objects stand under the World
//! Part's object, as `host.load_additive` places a scene.
//!
//! Each part's objects have the same IDs every time it is placed and in
//! every run, so a save can name them.
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::component_scene::{Component, ComponentInstance};
use crate::{validate_id, SceneError};

/// The largest box side and distance, in world units.
pub const MAX_WORLD_PART_REACH: f32 = 20_000.0;
/// Fixed ticks from the tick that finds a part near to the one that places
/// it. A constant, so that a slow disk or processor changes nothing: the
/// tick that needs a part not ready yet waits for it.
pub const ARRIVAL_TICKS: u64 = 60;

/// A scene placed while something is near its box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldPart {
    /// The scene file; none places nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// The box around the part, in the object's own space.
    pub center: [f32; 3],
    pub size: [f32; 3],
    /// The part is placed within this distance of its box, in world units,
    /// and taken away beyond `unload_distance`.
    pub load_distance: f32,
    pub unload_distance: f32,
    /// The object the distance is measured from; none is the active camera.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

impl Default for WorldPart {
    fn default() -> Self {
        Self {
            scene: None,
            center: [0.0; 3],
            size: [100.0; 3],
            load_distance: 100.0,
            unload_distance: 150.0,
            from: None,
        }
    }
}

impl WorldPart {
    pub fn validate(&self, component: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "World Part {component} {what}"
            )))
        };
        if let Some(scene) = &self.scene {
            crate::authoring::validate_scene_file(scene)?;
        }
        if let Some(from) = &self.from {
            validate_id(from)?;
        }
        if !self
            .center
            .iter()
            .all(|axis| (-MAX_WORLD_PART_REACH..=MAX_WORLD_PART_REACH).contains(axis))
        {
            return invalid("needs a box centre within 20000.");
        }
        if !self
            .size
            .iter()
            .all(|side| *side > 0.0 && *side <= MAX_WORLD_PART_REACH)
        {
            return invalid("needs a box size above 0 and at most 20000.");
        }
        if !(0.0..=MAX_WORLD_PART_REACH).contains(&self.load_distance) {
            return invalid("needs a load distance from 0 to 20000.");
        }
        if !(self.unload_distance > self.load_distance
            && self.unload_distance <= MAX_WORLD_PART_REACH)
        {
            return invalid("needs an unload distance above its load distance, at most 20000.");
        }
        Ok(())
    }

    /// How far `point` is from the box of a part whose object stands at
    /// `world`, in world units; 0 inside.
    pub fn distance(&self, world: &DMat4, point: DVec3) -> f64 {
        if world.determinant().abs() < 1.0e-18 {
            return (point - world.w_axis.truncate()).length();
        }
        let center = DVec3::from_array(self.center.map(f64::from));
        let half = DVec3::from_array(self.size.map(f64::from)) * 0.5;
        let local = world.inverse().transform_point3(point);
        let nearest = local.clamp(center - half, center + half);
        if nearest == local {
            return 0.0;
        }
        (world.transform_point3(nearest) - point).length()
    }
}

/// The ID of the root a World Part places, from its component's ID.
pub fn world_part_root(component: &str) -> String {
    format!("world-part-{:x}", Sha256::digest(component.as_bytes()))[..43].to_owned()
}

/// The one World Part an object may hold.
pub fn part_of(components: &[ComponentInstance]) -> Option<(&ComponentInstance, &WorldPart)> {
    components
        .iter()
        .find_map(|component| match &component.kind {
            Component::WorldPart(part) => Some((component, part)),
            _ => None,
        })
}

pub(crate) fn validate_owner(
    object: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut parts = components
        .iter()
        .filter(|component| matches!(component.kind, Component::WorldPart(_)));
    if parts.next().is_some() && parts.next().is_some() {
        return Err(SceneError::Invalid(format!(
            "Object {object} can hold one World Part."
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_is_from_the_box_in_world_units_and_turns_with_the_object() {
        let part = WorldPart {
            center: [0.0, 5.0, 0.0],
            size: [20.0, 10.0, 40.0],
            ..WorldPart::default()
        };
        let at = |world: DMat4, x, y, z| part.distance(&world, DVec3::new(x, y, z));
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1.0e-9, "{a} is not {b}");
        near(at(DMat4::IDENTITY, 9.0, 1.0, -19.0), 0.0);
        near(at(DMat4::IDENTITY, 13.0, 14.0, 0.0), 5.0);
        let turned = DMat4::from_rotation_y(std::f64::consts::FRAC_PI_2);
        near(at(turned, 25.0, 5.0, 0.0), 5.0);
        // Twice the size reaches twice as far; the distance stays metres.
        near(
            at(DMat4::from_scale(DVec3::splat(2.0)), 25.0, 5.0, 0.0),
            5.0,
        );
        near(at(DMat4::from_scale(DVec3::ZERO), 3.0, 4.0, 0.0), 5.0);
    }

    #[test]
    fn a_part_needs_a_box_and_distances_that_leave_room_between() {
        assert!(WorldPart::default().validate("part").is_ok());
        let refused = |edit: fn(&mut WorldPart)| {
            let mut part = WorldPart::default();
            edit(&mut part);
            part.validate("part").unwrap_err().to_string()
        };
        assert!(
            refused(|part| part.unload_distance = part.load_distance).contains("above its load")
        );
        assert!(refused(|part| part.size[1] = 0.0).contains("box size"));
        assert!(refused(|part| part.center[0] = f32::NAN).contains("box centre"));
        assert!(refused(|part| part.load_distance = -1.0).contains("load distance"));
        assert!(refused(|part| part.scene = Some("../x.scene.json".into())).contains("scene"));
    }

    #[test]
    fn a_root_id_is_stable_valid_and_its_own() {
        let root = world_part_root("north");
        assert_eq!(root, world_part_root("north"));
        assert_ne!(root, world_part_root("south"));
        validate_id(&root).unwrap();
    }
}
