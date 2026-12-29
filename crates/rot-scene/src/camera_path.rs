//! A Transform camera on a Path: it sits at Position along the path, or
//! keeps level with a target by moving to the place on the path nearest
//! it. It never leaves the path. Without Look At it faces along the path.
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3};
use serde::{Deserialize, Serialize};

use crate::path::{Path, PathCache, PathTable};
use crate::SceneError;

/// The Path part of a Transform camera view.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraPath {
    /// The object holding the Path component.
    pub object: String,
    /// Where the camera sits without a target, in world units from the
    /// path's start. A closed path wraps it; an open one holds it to its
    /// ends.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub position: f32,
    /// An object to keep level with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// World units along the path ahead of (or, below 0, behind) the place
    /// nearest the target.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f32,
    /// Seconds to cover most of the way when the target moves; 0 keeps up
    /// at once.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damping: f32,
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// Where a camera on a path was at the committed tick: its eased distance
/// along the path and the distance of the place nearest its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathTrack {
    pub distance: f64,
    /// `None` while the camera has no target and sits at Position.
    pub nearest: Option<f64>,
}

impl CameraPath {
    pub const MAX_POSITION: f32 = 1_000_000.0;
    pub const MAX_OFFSET: f32 = 10_000.0;
    pub const MAX_DAMPING: f32 = 10.0;

    pub fn new(object: String) -> Self {
        Self {
            object,
            position: 0.0,
            target: None,
            offset: 0.0,
            damping: 0.0,
        }
    }

    pub fn validate(&self, camera: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| Err(SceneError::Invalid(format!("Camera {camera} Path {what}")));
        if crate::validate_id(&self.object).is_err() {
            return invalid("must name an object.");
        }
        if self
            .target
            .as_deref()
            .is_some_and(|target| crate::validate_id(target).is_err())
        {
            return invalid("target must name an object.");
        }
        if !(-Self::MAX_POSITION..=Self::MAX_POSITION).contains(&self.position) {
            return invalid("position must be within ±1000000.");
        }
        if !(-Self::MAX_OFFSET..=Self::MAX_OFFSET).contains(&self.offset) {
            return invalid("offset must be within ±10000.");
        }
        if !(0.0..=Self::MAX_DAMPING).contains(&self.damping) {
            return invalid("damping must be 0 to 10 seconds.");
        }
        Ok(())
    }

    /// How far toward its goal the camera moves in `dt` seconds: all of the
    /// way without damping, 95% of the way after `damping` seconds.
    pub fn blend(&self, dt: f64) -> f64 {
        if self.damping <= 0.0 {
            1.0
        } else {
            1.0 - (-3.0 * dt / f64::from(self.damping)).exp()
        }
    }

    /// How far either way of the last nearest place the camera looks for
    /// its target: a quarter of the path.
    pub fn reach(table: &PathTable) -> f64 {
        table.length() * 0.25
    }

    /// Where the camera goes for a target at `target`: the nearest place
    /// plus the offset. With `last`, the search stays near the last
    /// nearest place.
    pub fn goal(&self, table: &PathTable, target: DVec3, last: Option<f64>) -> (f64, f64) {
        let nearest = match last {
            Some(last) => table.nearest_around(target, last, Self::reach(table)),
            None => table.nearest(target),
        };
        (nearest, table.hold(nearest + f64::from(self.offset)))
    }

    /// The next tick's place: toward the goal, the short way round a
    /// closed path, by `blend`.
    pub fn step(&self, table: &PathTable, from: f64, goal: f64, dt: f64) -> f64 {
        table.hold(from + table.toward(from, goal) * self.blend(dt))
    }

    /// Outside Play the camera is at its goal at once: the place nearest
    /// its target, or Position.
    pub fn stopped(&self, table: &PathTable, target: Option<DVec3>, position: f32) -> PathTrack {
        match target {
            Some(target) => {
                let (nearest, goal) = self.goal(table, target, None);
                PathTrack {
                    distance: goal,
                    nearest: Some(nearest),
                }
            }
            None => PathTrack {
                distance: table.hold(f64::from(position)),
                nearest: None,
            },
        }
    }
}

/// A Path in a draw plan: its object, its points in Hierarchy order (the
/// enabled children when the plan was made) and its table's cache.
#[derive(Clone, Debug)]
pub struct PlannedPath {
    pub id: Arc<str>,
    pub owner_index: usize,
    pub points: Vec<usize>,
    pub path: Path,
    pub cache: Arc<PathCache>,
}

impl PlannedPath {
    /// The path's table from its points' world positions, measured again
    /// only when one moved.
    pub fn table(&self, world: &[DMat4]) -> Option<Arc<PathTable>> {
        self.cache.table_of(
            self.points
                .iter()
                .map(|&index| world[index].w_axis.truncate()),
            self.path,
        )
    }
}

/// A Transform camera with a Path part in a draw plan.
#[derive(Clone, Debug)]
pub struct PlannedPathCamera {
    pub id: Arc<str>,
    pub owner_index: usize,
    pub enabled: bool,
    /// The path object's ID, and its Path in the plan's list; `None` when
    /// the object holds no enabled Path.
    pub path_id: Arc<str>,
    pub path: Option<usize>,
    /// The target's ID and index, when it has one in the scene.
    pub target: Option<(Arc<str>, usize)>,
    pub settings: CameraPath,
}

/// The Paths and path cameras of a scene, for a draw plan.
pub(crate) fn plan(
    scene: &crate::component_scene::ComponentScene,
    hierarchy: &crate::component_scene::ObjectHierarchy,
    indices: &std::collections::HashMap<String, usize>,
) -> (Vec<PlannedPath>, Vec<PlannedPathCamera>) {
    use crate::component_scene::{CameraView, Component};
    let mut paths = Vec::new();
    let mut cameras = Vec::new();
    for (index, object) in scene.objects.iter().enumerate() {
        for component in &object.components {
            match &component.kind {
                Component::Path(path) if component.enabled => paths.push(PlannedPath {
                    id: Arc::from(component.id.as_str()),
                    owner_index: index,
                    points: crate::path::point_indices(
                        index,
                        &hierarchy.parents,
                        &hierarchy.effectively_enabled,
                    ),
                    path: *path,
                    cache: Arc::default(),
                }),
                Component::Camera {
                    view: CameraView::Transform(lens),
                    ..
                } => {
                    if let Some(settings) = lens.path() {
                        cameras.push(PlannedPathCamera {
                            id: Arc::from(component.id.as_str()),
                            owner_index: index,
                            enabled: component.enabled,
                            path_id: Arc::from(settings.object.as_str()),
                            path: None,
                            target: settings.target.as_deref().and_then(|target| {
                                Some((Arc::from(target), *indices.get(target)?))
                            }),
                            settings: settings.clone(),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    for camera in &mut cameras {
        camera.path = indices
            .get(camera.path_id.as_ref())
            .and_then(|&owner| paths.iter().position(|path| path.owner_index == owner));
    }
    (paths, cameras)
}

/// The eye and the rotation facing along the path at a distance, upright.
/// `hint` gives the up when the path runs straight up or down.
pub fn pose_at(table: &PathTable, distance: f64, hint: DQuat) -> (DVec3, DQuat) {
    let eye = table.position_at(distance);
    let along = table.direction_at(distance);
    let rotation = crate::camera_look_at::aim(eye, eye + along, hint).unwrap_or(hint);
    (eye, rotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_only_when_set_and_refused_out_of_range() {
        let path = CameraPath::new("rail".into());
        assert_eq!(
            serde_json::to_value(&path).unwrap(),
            serde_json::json!({"object": "rail"})
        );
        assert!(path.validate("lens").is_ok());
        for bad in [
            CameraPath {
                damping: -1.0,
                ..path.clone()
            },
            CameraPath {
                damping: 11.0,
                ..path.clone()
            },
            CameraPath {
                offset: f32::NAN,
                ..path.clone()
            },
            CameraPath {
                position: 2.0e6,
                ..path.clone()
            },
            CameraPath {
                target: Some(String::new()),
                ..path.clone()
            },
            CameraPath::new(String::new()),
        ] {
            assert!(bad.validate("lens").is_err(), "{bad:?}");
        }
        assert!(serde_json::from_value::<CameraPath>(
            serde_json::json!({"object": "rail", "speed": 1})
        )
        .is_err());
    }

    #[test]
    fn a_closed_path_goes_the_short_way_round_and_damping_covers_most_of_the_gap() {
        let square = [
            DVec3::ZERO,
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(10.0, 0.0, 10.0),
            DVec3::new(0.0, 0.0, 10.0),
        ];
        let table = PathTable::build(
            &square,
            Path {
                smooth: false,
                closed: true,
            },
        )
        .unwrap();
        let mut path = CameraPath::new("rail".into());
        // From 38 to 2 is 4 forward over the join, not 36 back.
        assert!((table.toward(38.0, 2.0) - 4.0).abs() < 1e-9);
        assert!((path.step(&table, 38.0, 2.0, 1.0 / 60.0) - 2.0).abs() < 1e-9);
        path.damping = 0.5;
        let mut at = 38.0;
        for _ in 0..30 {
            at = path.step(&table, at, 2.0, 1.0 / 60.0);
        }
        // 95% of the four units after the damping time, over the join.
        let covered = table.toward(38.0, at);
        assert!((covered - 3.8).abs() < 0.01, "{covered}");
    }
}
