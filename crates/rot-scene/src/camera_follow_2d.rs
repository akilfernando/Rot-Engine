//! 2D follow: an orthographic Transform camera that keeps a target in view
//! by sliding in its own view plane, along its right and up axes (world X
//! and Y for a camera facing -Z). Each fixed tick the view's centre heads
//! for the target plus an offset and a look-ahead, stays still while the
//! target is inside the dead zone, closes most of the remaining gap over the
//! damping time and keeps the view inside the level bounds.
use glam::{DMat4, DQuat, DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::component_scene::TransformOrthographic;
use crate::SceneError;

/// Follow an object with an orthographic Transform camera.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraFollow2d {
    /// The object kept in view.
    pub target: String,
    /// Added to the target's position, along the camera's right and up.
    #[serde(default, skip_serializing_if = "is_zero2")]
    pub offset: [f32; 2],
    /// Width and height of a box around the view's centre inside which the
    /// target moves without moving the camera.
    #[serde(default, skip_serializing_if = "is_zero2")]
    pub dead_zone: [f32; 2],
    /// Seconds, across and up, for the camera to cover 95% of a step; 0
    /// keeps up at once.
    #[serde(default, skip_serializing_if = "is_zero2")]
    pub damping: [f32; 2],
    /// Seconds of the target's velocity to lead it by.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub look_ahead: f32,
    /// A rectangle, in the camera's right and up coordinates, that the view
    /// stays inside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<FollowBounds>,
    /// When the target is a Target Group, change the vertical size to keep
    /// every member in view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<crate::camera_fit::GroupFit>,
}

/// The lower-left and upper-right corners of the level, along the camera's
/// right and up axes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FollowBounds {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

fn is_zero2(value: &[f32; 2]) -> bool {
    *value == [0.0; 2]
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

/// Where a following camera's view was and where its target was, at the
/// last committed tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FollowTrack {
    pub centre: DVec2,
    pub target: DVec2,
}

/// A camera's view plane: its right and up axes and its depth along its
/// forward axis, which following never changes.
#[derive(Clone, Copy, Debug)]
pub struct FollowPlane {
    right: DVec3,
    up: DVec3,
    forward: DVec3,
    depth: f64,
}

impl FollowPlane {
    pub fn new(camera: DMat4, rotation: DQuat) -> Self {
        let forward = rotation * -DVec3::Z;
        Self {
            right: rotation * DVec3::X,
            up: rotation * DVec3::Y,
            forward,
            depth: camera.w_axis.truncate().dot(forward),
        }
    }

    /// A world point's coordinates along the camera's right and up.
    pub fn project(&self, point: DVec3) -> DVec2 {
        DVec2::new(point.dot(self.right), point.dot(self.up))
    }

    /// The camera's position with its view centred on `centre`.
    pub fn eye(&self, centre: DVec2) -> DVec3 {
        self.right * centre.x + self.up * centre.y + self.forward * self.depth
    }
}

/// Half the view's width and height, for bounds. `None` under Viewport
/// Adaptive, whose width depends on the window: bounds then hold the
/// centre only.
pub fn half_view(lens: &TransformOrthographic) -> Option<DVec2> {
    let ratio = f64::from(lens.aspect_ratio?);
    let half_height = f64::from(lens.vertical_size) * 0.5;
    Some(DVec2::new(half_height * ratio, half_height))
}

/// Outside Play: the camera's matrix moved so its view is centred on the
/// target at once, inside the bounds.
pub fn stopped_placement(
    lens: &TransformOrthographic,
    follow: &CameraFollow2d,
    camera: DMat4,
    rotation: DQuat,
    target: DVec3,
) -> DMat4 {
    let plane = FollowPlane::new(camera, rotation);
    let goal = follow.goal(plane.project(target), DVec2::ZERO);
    let centre = follow.start(goal, half_view(lens));
    let mut placed = camera;
    placed.w_axis = plane.eye(centre).extend(1.0);
    placed
}

impl CameraFollow2d {
    pub const MAX_OFFSET: f32 = 10_000.0;
    pub const MAX_DAMPING: f32 = 10.0;
    pub const MAX_LOOK_AHEAD: f32 = 10.0;

    pub fn new(target: String) -> Self {
        Self {
            target,
            offset: [0.0; 2],
            dead_zone: [0.0; 2],
            damping: [0.0; 2],
            look_ahead: 0.0,
            bounds: None,
            fit: None,
        }
    }

    pub fn validate(&self, camera: &str) -> Result<(), SceneError> {
        let invalid = |what: &str| {
            Err(SceneError::Invalid(format!(
                "Camera {camera} Follow {what}"
            )))
        };
        crate::validate_id(&self.target).map_err(|error| {
            SceneError::Invalid(format!("Camera {camera} Follow target: {error}"))
        })?;
        let within = |values: &[f32], low: f32, high: f32| {
            values
                .iter()
                .all(|value| value.is_finite() && (low..=high).contains(value))
        };
        if !within(&self.offset, -Self::MAX_OFFSET, Self::MAX_OFFSET) {
            return invalid("offset must be within ±10000.");
        }
        if !within(&self.dead_zone, 0.0, Self::MAX_OFFSET) {
            return invalid("dead zone must be 0 to 10000 wide and high.");
        }
        if !within(&self.damping, 0.0, Self::MAX_DAMPING) {
            return invalid("damping must be 0 to 10 seconds.");
        }
        if !within(&[self.look_ahead], 0.0, Self::MAX_LOOK_AHEAD) {
            return invalid("look-ahead must be 0 to 10 seconds.");
        }
        if let Some(bounds) = self.bounds {
            let corners = [bounds.min, bounds.max].concat();
            if !within(&corners, -Self::MAX_OFFSET, Self::MAX_OFFSET)
                || bounds.min[0] >= bounds.max[0]
                || bounds.min[1] >= bounds.max[1]
            {
                return invalid("bounds need min below max on both axes, within ±10000.");
            }
        }
        if let Some(fit) = &self.fit {
            fit.validate(camera, crate::camera_fit::GroupFit::SIZE)?;
        }
        Ok(())
    }

    /// Where the view's centre heads: the target, plus the offset, plus the
    /// look-ahead's share of its velocity.
    pub fn goal(&self, target: DVec2, velocity: DVec2) -> DVec2 {
        target
            + DVec2::from_array(self.offset.map(f64::from))
            + velocity * f64::from(self.look_ahead)
    }

    /// The first centre, at the goal and inside the bounds.
    pub fn start(&self, goal: DVec2, half_view: Option<DVec2>) -> DVec2 {
        self.clamp(goal, half_view)
    }

    /// One fixed tick of `dt` seconds from `centre`: the dead zone, then
    /// damping on each axis, then the bounds.
    pub fn step(&self, centre: DVec2, goal: DVec2, dt: f64, half_view: Option<DVec2>) -> DVec2 {
        let half_dead = DVec2::from_array(self.dead_zone.map(f64::from)) * 0.5;
        let gap = goal - centre;
        // The smallest move that brings the goal back to the dead zone's edge.
        let wanted = DVec2::new(
            gap.x - gap.x.clamp(-half_dead.x, half_dead.x),
            gap.y - gap.y.clamp(-half_dead.y, half_dead.y),
        );
        let share = |damping: f32| {
            if damping <= 0.0 {
                1.0
            } else {
                1.0 - (-3.0 * dt / f64::from(damping)).exp()
            }
        };
        let moved = DVec2::new(
            wanted.x * share(self.damping[0]),
            wanted.y * share(self.damping[1]),
        );
        self.clamp(centre + moved, half_view)
    }

    /// The centre moved so the view stays inside the bounds; a view wider
    /// or taller than them is centred on them. Without `half_view` only the
    /// centre is held inside.
    pub fn clamp(&self, centre: DVec2, half_view: Option<DVec2>) -> DVec2 {
        let Some(bounds) = self.bounds else {
            return centre;
        };
        let half = half_view.unwrap_or(DVec2::ZERO);
        let min = DVec2::from_array(bounds.min.map(f64::from)) + half;
        let max = DVec2::from_array(bounds.max.map(f64::from)) - half;
        let axis = |value: f64, low: f64, high: f64| {
            if low > high {
                (low + high) * 0.5
            } else {
                value.clamp(low, high)
            }
        };
        DVec2::new(axis(centre.x, min.x, max.x), axis(centre.y, min.y, max.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn follow() -> CameraFollow2d {
        CameraFollow2d::new("runner".into())
    }

    #[test]
    fn the_camera_holds_still_while_the_target_stays_in_the_dead_zone() {
        let follow = CameraFollow2d {
            dead_zone: [4.0, 2.0],
            ..follow()
        };
        let centre = DVec2::new(1.0, 1.0);
        for goal in [[2.9, 1.9], [-0.9, 0.1], [1.0, 1.0]] {
            let goal = DVec2::from_array(goal);
            assert_eq!(follow.step(centre, goal, DT, None), centre);
        }
        // Past the edge, it moves just enough to bring the goal back to it.
        let moved = follow.step(centre, DVec2::new(5.0, 1.0), DT, None);
        assert!((moved - DVec2::new(3.0, 1.0)).length() < 1e-12, "{moved}");
    }

    #[test]
    fn damping_covers_95_percent_of_a_step_in_its_time_on_each_axis() {
        let follow = CameraFollow2d {
            damping: [0.5, 1.0],
            ..follow()
        };
        let goal = DVec2::new(10.0, -4.0);
        let mut centre = DVec2::ZERO;
        for _ in 0..30 {
            centre = follow.step(centre, goal, DT, None);
        }
        // Half a second: 95% across, and about 78% of the way up.
        assert!((centre.x / 10.0 - 0.9502).abs() < 1e-3, "{centre}");
        assert!((centre.y / -4.0 - 0.7769).abs() < 1e-3, "{centre}");
        for _ in 0..30 {
            centre = follow.step(centre, goal, DT, None);
        }
        assert!((centre.y / -4.0 - 0.9502).abs() < 1e-3, "{centre}");
        // Without damping it keeps up at once.
        assert_eq!(
            CameraFollow2d::new("runner".into()).step(DVec2::ZERO, goal, DT, None),
            goal
        );
    }

    #[test]
    fn bounds_keep_the_view_inside_or_only_the_centre_under_viewport_adaptive() {
        let follow = CameraFollow2d {
            bounds: Some(FollowBounds {
                min: [-10.0, -5.0],
                max: [30.0, 5.0],
            }),
            ..follow()
        };
        let mut lens = TransformOrthographic::new(
            6.0,
            Some(2.0),
            crate::component_scene::OrthographicClip {
                near: 0.1,
                far: 100.0,
            },
        );
        // 6 high at 2:1 is 12 wide.
        let half = half_view(&lens);
        assert_eq!(half, Some(DVec2::new(6.0, 3.0)));
        let held = follow.start(DVec2::new(-20.0, 9.0), half);
        assert_eq!(held, DVec2::new(-4.0, 2.0));
        let held = follow.step(DVec2::ZERO, DVec2::new(40.0, -9.0), DT, half);
        assert_eq!(held, DVec2::new(24.0, -2.0));
        // A view taller than the level is centred on it.
        lens.vertical_size = 20.0;
        let tall = follow.start(DVec2::new(3.0, 4.0), half_view(&lens));
        assert_eq!(tall.y, 0.0);
        // Viewport Adaptive: the centre only.
        lens.aspect_ratio = None;
        assert_eq!(half_view(&lens), None);
        assert_eq!(
            follow.start(DVec2::new(-20.0, 9.0), None),
            DVec2::new(-10.0, 5.0)
        );
    }

    #[test]
    fn look_ahead_leads_by_the_velocity_and_the_plane_keeps_the_depth() {
        let follow = CameraFollow2d {
            offset: [0.0, 1.5],
            look_ahead: 0.5,
            ..follow()
        };
        let goal = follow.goal(DVec2::new(2.0, 0.0), DVec2::new(6.0, 0.0));
        assert_eq!(goal, DVec2::new(5.0, 1.5));
        let plane = FollowPlane::new(
            DMat4::from_translation(DVec3::new(1.0, 2.0, 10.0)),
            DQuat::IDENTITY,
        );
        assert_eq!(
            plane.project(DVec3::new(4.0, -3.0, 0.0)),
            DVec2::new(4.0, -3.0)
        );
        assert_eq!(plane.eye(goal), DVec3::new(5.0, 1.5, 10.0));
    }

    #[test]
    fn ranges_are_checked_and_defaults_are_not_written() {
        assert!(follow().validate("c").is_ok());
        for broken in [
            CameraFollow2d {
                damping: [-1.0, 0.0],
                ..follow()
            },
            CameraFollow2d {
                look_ahead: 11.0,
                ..follow()
            },
            CameraFollow2d {
                dead_zone: [f32::NAN, 0.0],
                ..follow()
            },
            CameraFollow2d {
                bounds: Some(FollowBounds {
                    min: [0.0, 0.0],
                    max: [0.0, 1.0],
                }),
                ..follow()
            },
        ] {
            assert!(broken.validate("c").is_err(), "{broken:?}");
        }
        assert_eq!(
            serde_json::to_value(follow()).unwrap(),
            serde_json::json!({"target": "runner"})
        );
    }
}
