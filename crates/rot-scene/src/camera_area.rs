//! Camera Area: a box that makes its camera the active gameplay camera, with
//! a blend, while a target object, or any object with a tag, is inside it,
//! and hands back when the target leaves. Each fixed tick tests the target's
//! committed position; no collider or physics is needed. The area's raise
//! sits above authored priorities and `host.set_active_camera`, which keep
//! writing beneath it.
use crate::audio_zone::box_distance;
use crate::component_scene::{CameraSelectionReason, Component, ComponentScene, ObjectHierarchy};
use crate::{validate_id, validate_name, SceneError};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::RangeInclusive;

/// The box sits at its object's position and turns and scales with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraArea {
    /// Full width, height and depth of the box.
    pub size: [f32; 3],
    /// The Camera component shown while the target is inside.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    /// The object whose position is tested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Instead of a target: any enabled object with this tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Where areas holding a target overlap, the highest wins.
    pub priority: i32,
    /// Seconds to blend to this area's camera on entering.
    pub blend_in: f32,
    /// Seconds to blend back to the camera beneath on leaving.
    pub blend_out: f32,
}

impl Default for CameraArea {
    fn default() -> Self {
        Self {
            size: [10.0, 5.0, 10.0],
            camera: None,
            target: None,
            tag: None,
            priority: 0,
            blend_in: 0.5,
            blend_out: 0.5,
        }
    }
}

impl CameraArea {
    pub const MAX_SIZE: f32 = 10000.0;
    pub const MAX_BLEND: f32 = 30.0;
    pub const PRIORITY: RangeInclusive<i32> = -1000..=1000;

    /// Ranges and names; the camera and target are checked against the
    /// scene by [`ComponentScene::validate`].
    pub fn validate(&self, component_id: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "Camera Area {component_id} {what}"
            )))
        };
        if self
            .size
            .iter()
            .any(|axis| !(*axis > 0.0 && *axis <= Self::MAX_SIZE))
        {
            return invalid("size must be above 0 and at most 10000 on each axis.");
        }
        if !Self::PRIORITY.contains(&self.priority) {
            return invalid("priority must be between -1000 and 1000.");
        }
        for (name, seconds) in [("blend in", self.blend_in), ("blend out", self.blend_out)] {
            if !(0.0..=Self::MAX_BLEND).contains(&seconds) {
                return invalid(&format!("{name} must be between 0 and 30 seconds."));
            }
        }
        if self.target.is_some() && self.tag.is_some() {
            return invalid("has both a target and a tag; choose one.");
        }
        for id in self.camera.iter().chain(&self.target) {
            validate_id(id)?;
        }
        if let Some(tag) = &self.tag {
            validate_name(Some(tag))?;
        }
        Ok(())
    }

    /// Whether `point` is inside the box placed by `world`.
    pub fn contains(&self, world: DMat4, point: DVec3) -> bool {
        box_distance(world, self.size, point) <= 0.0
    }
}

/// The area that wins this tick: its component ID, the camera it shows and
/// its blends.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaChoice {
    pub area: String,
    pub camera: String,
    pub blend_in: f32,
    pub blend_out: f32,
}

/// The enabled area holding its target with the highest priority; at equal
/// priority the first in Hierarchy order, then in component order. An area
/// whose camera is disabled, missing or not a gameplay camera is skipped.
/// `world` holds each object's committed world matrix.
pub fn winning_area(
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
    indices: &HashMap<String, usize>,
    world: &[DMat4],
) -> Option<AreaChoice> {
    let position = |index: usize| world.get(index).map(|matrix| matrix.w_axis.truncate());
    let eligible = |camera: &str| {
        scene
            .camera_selection_raised(hierarchy, Some(camera))
            .is_some_and(|selection| selection.reason == CameraSelectionReason::CameraArea)
    };
    let mut best: Option<(i32, usize, AreaChoice)> = None;
    for (owner, object) in scene.objects.iter().enumerate() {
        if !hierarchy.effectively_enabled[owner] {
            continue;
        }
        for component in &object.components {
            let Component::CameraArea(area) = &component.kind else {
                continue;
            };
            let Some(camera) = area.camera.as_deref().filter(|_| component.enabled) else {
                continue;
            };
            if let Some((priority, current, _)) = &best {
                // Later areas win only on a higher priority, or an equal one
                // when they come first in the Hierarchy.
                if area.priority < *priority
                    || (area.priority == *priority && !hierarchy.precedes(owner, *current))
                {
                    continue;
                }
            }
            let Some(box_world) = world.get(owner).copied() else {
                continue;
            };
            let inside = |index: usize| {
                hierarchy.effectively_enabled[index]
                    && position(index).is_some_and(|point| area.contains(box_world, point))
            };
            let held = match (&area.target, &area.tag) {
                (Some(target), _) => indices.get(target).is_some_and(|&index| inside(index)),
                (None, Some(tag)) => scene
                    .objects
                    .iter()
                    .enumerate()
                    .any(|(index, object)| object.tags.contains(tag) && inside(index)),
                (None, None) => false,
            };
            if held && eligible(camera) {
                best = Some((
                    area.priority,
                    owner,
                    AreaChoice {
                        area: component.id.clone(),
                        camera: camera.to_owned(),
                        blend_in: area.blend_in,
                        blend_out: area.blend_out,
                    },
                ));
            }
        }
    }
    best.map(|(_, _, choice)| choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::{CameraView, ComponentInstance, ObjectNode};
    use crate::Transform;

    fn object(id: &str, at: [f32; 3], components: Vec<ComponentInstance>) -> ObjectNode {
        ObjectNode {
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: at,
                ..Transform::default()
            },
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components,
        }
    }

    fn camera(id: &str) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Camera {
                view: CameraView::transform_perspective(60.0),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        }
    }

    fn area(id: &str, camera: &str, priority: i32, target: Option<&str>) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::CameraArea(CameraArea {
                size: [4.0, 4.0, 4.0],
                camera: Some(camera.into()),
                target: target.map(Into::into),
                tag: target.is_none().then(|| "player".into()),
                priority,
                blend_in: 1.0,
                blend_out: 2.0,
            }),
        }
    }

    fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
        let mut scene = ComponentScene::from_legacy(
            &crate::Session::new(crate::Scene::empty("areas")).unwrap(),
        )
        .unwrap();
        scene.objects = objects;
        scene
    }

    fn winner(scene: &ComponentScene) -> Option<String> {
        let hierarchy = scene.validate().unwrap();
        let indices = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let local: Vec<_> = scene.objects.iter().map(|o| o.transform.clone()).collect();
        let (mut world, mut rotations) = (Vec::new(), Vec::new());
        scene
            .resolve_world_matrices_and_rotations_into(
                &hierarchy,
                &local,
                &mut world,
                &mut rotations,
            )
            .unwrap();
        winning_area(scene, &hierarchy, &indices, &world).map(|choice| choice.area)
    }

    fn rooms(player_at: [f32; 3]) -> ComponentScene {
        let mut player = object("player", player_at, Vec::new());
        player.tags.push("player".into());
        scene(vec![
            object("cameras", [0.0; 3], vec![camera("main"), camera("room")]),
            // Two overlapping boxes around x 0..2: the second has the higher
            // priority. A third at x 10 finds the player by tag.
            object(
                "low",
                [0.0; 3],
                vec![area("low-area", "main", 0, Some("player"))],
            ),
            object(
                "high",
                [2.0, 0.0, 0.0],
                vec![area("high-area", "room", 5, Some("player"))],
            ),
            object(
                "far",
                [10.0, 0.0, 0.0],
                vec![area("far-area", "room", 0, None)],
            ),
            player,
        ])
    }

    #[test]
    fn the_highest_priority_area_holding_the_target_wins() {
        assert_eq!(
            winner(&rooms([-1.0, 0.0, 0.0])).as_deref(),
            Some("low-area")
        );
        assert_eq!(
            winner(&rooms([1.0, 0.0, 0.0])).as_deref(),
            Some("high-area")
        );
        assert_eq!(
            winner(&rooms([10.0, 1.0, 0.0])).as_deref(),
            Some("far-area")
        );
        assert_eq!(winner(&rooms([30.0, 0.0, 0.0])), None);
        // Equal priorities: the first in the Hierarchy.
        let mut tied = rooms([1.0, 0.0, 0.0]);
        if let Component::CameraArea(area) = &mut tied.objects[2].components[0].kind {
            area.priority = 0;
        }
        assert_eq!(winner(&tied).as_deref(), Some("low-area"));
        tied.objects.swap(1, 2);
        assert_eq!(winner(&tied).as_deref(), Some("high-area"));
    }

    #[test]
    fn disabled_areas_targets_and_cameras_do_not_count() {
        let mut scene = rooms([1.0, 0.0, 0.0]);
        scene.objects[2].components[0].enabled = false;
        assert_eq!(winner(&scene).as_deref(), Some("low-area"));
        scene.objects[0].components[0].enabled = false;
        assert_eq!(winner(&scene), None, "the low area's camera is off");
        let mut scene = rooms([1.0, 0.0, 0.0]);
        scene.objects[4].enabled = false;
        assert_eq!(winner(&scene), None, "a disabled target is not inside");
    }

    #[test]
    fn the_box_turns_and_scales_with_its_object_and_ranges_are_checked() {
        let area = CameraArea {
            size: [2.0, 2.0, 2.0],
            ..CameraArea::default()
        };
        let world = DMat4::from_scale_rotation_translation(
            DVec3::new(4.0, 1.0, 1.0),
            glam::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            DVec3::new(0.0, 0.0, 5.0),
        );
        // Scaled 4 along its own X, which now points along world -Z.
        assert!(area.contains(world, DVec3::new(0.0, 0.0, 1.5)));
        assert!(!area.contains(world, DVec3::new(3.0, 0.0, 5.0)));
        assert!(area.validate("a").is_ok());
        for broken in [
            CameraArea {
                size: [0.0, 1.0, 1.0],
                ..CameraArea::default()
            },
            CameraArea {
                blend_in: -1.0,
                ..CameraArea::default()
            },
            CameraArea {
                blend_out: 31.0,
                ..CameraArea::default()
            },
            CameraArea {
                priority: 1001,
                ..CameraArea::default()
            },
            CameraArea {
                target: Some("a".into()),
                tag: Some("b".into()),
                ..CameraArea::default()
            },
        ] {
            assert!(broken.validate("a").is_err(), "{broken:?}");
        }
    }

    #[test]
    fn saved_with_its_fields_and_read_with_defaults() {
        let area = CameraArea {
            camera: Some("room-camera".into()),
            target: Some("player".into()),
            ..CameraArea::default()
        };
        let wire = serde_json::to_value(&area).unwrap();
        assert_eq!(wire["camera"], "room-camera");
        assert!(wire.get("tag").is_none());
        let read: CameraArea = serde_json::from_value(serde_json::json!({
            "camera": "room-camera", "target": "player"
        }))
        .unwrap();
        assert_eq!(read, area);
    }
}
