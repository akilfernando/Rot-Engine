//! Line Renderer and Trail Renderer: camera-facing ribbons drawn with the
//! particle trail pipeline. A Line Renderer runs through authored points; a
//! Trail Renderer follows where its object has been. Both become
//! [`DrawTrailPoint`]s through [`push_ribbon`], the same tangent and fold
//! rule particle trails use.
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy};
use crate::particles::{
    DrawMeshSystem, DrawParticleSystem, DrawTrailPoint, ParticleBlend, ParticleFrame,
};
use crate::SceneError;
use glam::{DMat4, Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const WHITE: [f32; 4] = [1.0; 4];
const CLEAR_WHITE: [f32; 4] = [1.0, 1.0, 1.0, 0.0];
const DEFAULT_POINTS: [[f32; 3]; 2] = [[0.0; 3], [0.0, 0.0, 1.0]];

/// Ribbons drawn in one scene, lines and trails together, in object order.
pub const MAX_RIBBONS: usize = 256;
/// Widths, in scene units.
pub const WIDTH: std::ops::RangeInclusive<f32> = 0.0..=1_000.0;
/// Largest coordinate of a line point, either way.
pub const MAX_COORDINATE: f32 = 1_000_000.0;

/// A ribbon through a list of points: a beam, a rope, a path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineRenderer {
    /// 2 to 256 points, in the object's space unless `use_world_space`.
    #[serde(skip_serializing_if = "is_default_points")]
    pub points: Vec<[f32; 3]>,
    /// The points are world positions and do not move with the object.
    #[serde(skip_serializing_if = "is_false")]
    pub use_world_space: bool,
    /// Width at the first point, in scene units.
    #[serde(skip_serializing_if = "is_half")]
    pub start_width: f32,
    /// Width at the last point; between them it follows the distance along.
    #[serde(skip_serializing_if = "is_half")]
    pub end_width: f32,
    #[serde(skip_serializing_if = "is_white")]
    pub start_color: [f32; 4],
    #[serde(skip_serializing_if = "is_white")]
    pub end_color: [f32; 4],
    #[serde(skip_serializing_if = "is_alpha")]
    pub blend: ParticleBlend,
}

impl Default for LineRenderer {
    fn default() -> Self {
        Self {
            points: DEFAULT_POINTS.to_vec(),
            use_world_space: false,
            start_width: 0.5,
            end_width: 0.5,
            start_color: WHITE,
            end_color: WHITE,
            blend: ParticleBlend::Alpha,
        }
    }
}

/// A ribbon left behind a moving object over the last `time` seconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrailRenderer {
    /// How long a point stays on the trail, in seconds.
    #[serde(skip_serializing_if = "is_one")]
    pub time: f32,
    /// Width at the object, in scene units.
    #[serde(skip_serializing_if = "is_half")]
    pub start_width: f32,
    /// Width at the tail.
    #[serde(skip_serializing_if = "is_zero")]
    pub end_width: f32,
    #[serde(skip_serializing_if = "is_white")]
    pub start_color: [f32; 4],
    #[serde(skip_serializing_if = "is_clear_white")]
    pub end_color: [f32; 4],
    #[serde(skip_serializing_if = "is_alpha")]
    pub blend: ParticleBlend,
    /// New points are added while the object moves. Off, the trail shortens
    /// to nothing.
    #[serde(skip_serializing_if = "is_true")]
    pub emitting: bool,
}

impl Default for TrailRenderer {
    fn default() -> Self {
        Self {
            time: 1.0,
            start_width: 0.5,
            end_width: 0.0,
            start_color: WHITE,
            end_color: CLEAR_WHITE,
            blend: ParticleBlend::Alpha,
            emitting: true,
        }
    }
}

fn is_default_points(value: &[[f32; 3]]) -> bool {
    value == DEFAULT_POINTS
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_half(value: &f32) -> bool {
    *value == 0.5
}
fn is_one(value: &f32) -> bool {
    *value == 1.0
}
fn is_zero(value: &f32) -> bool {
    *value == 0.0
}
fn is_white(value: &[f32; 4]) -> bool {
    *value == WHITE
}
fn is_clear_white(value: &[f32; 4]) -> bool {
    *value == CLEAR_WHITE
}
fn is_alpha(value: &ParticleBlend) -> bool {
    *value == ParticleBlend::Alpha
}

fn valid_color(color: &[f32; 4]) -> bool {
    color.iter().all(|channel| (0.0..=1.0).contains(channel))
}

fn invalid(kind: &str, id: &str, field: &str) -> SceneError {
    SceneError::Invalid(format!("{kind} {id} has invalid {field}."))
}

/// A point a line can hold: finite and within [`MAX_COORDINATE`].
pub fn valid_point(point: [f32; 3]) -> bool {
    point
        .iter()
        .all(|axis| (-MAX_COORDINATE..=MAX_COORDINATE).contains(axis))
}

/// Mixes the start and end style at `share` of the way along.
fn style(
    [start_width, end_width]: [f32; 2],
    [start_color, end_color]: [[f32; 4]; 2],
    share: f32,
) -> (f32, [f32; 4]) {
    let width = start_width + (end_width - start_width) * share;
    let color = std::array::from_fn(|channel| {
        start_color[channel] + (end_color[channel] - start_color[channel]) * share
    });
    (width, color)
}

impl LineRenderer {
    /// Points a line holds.
    pub const POINTS: std::ops::RangeInclusive<usize> = 2..=256;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| invalid("Line Renderer", id, field);
        if !Self::POINTS.contains(&self.points.len())
            || !self.points.iter().all(|&point| valid_point(point))
        {
            return Err(invalid("points"));
        }
        if !WIDTH.contains(&self.start_width) {
            return Err(invalid("start width"));
        }
        if !WIDTH.contains(&self.end_width) {
            return Err(invalid("end width"));
        }
        if !valid_color(&self.start_color) {
            return Err(invalid("start color"));
        }
        if !valid_color(&self.end_color) {
            return Err(invalid("end color"));
        }
        Ok(())
    }

    /// The ribbon through `points` (the authored ones, or a script's), placed
    /// with the object's world matrix unless the line is in world space. Width
    /// and colour follow the distance along the line. Points closer than a
    /// thousandth of the width to the one before are skipped.
    pub fn ribbon(&self, points: &[[f32; 3]], world: Mat4, out: &mut Vec<RibbonPoint>) {
        out.clear();
        let widest = self.start_width.max(self.end_width);
        let near = (widest * 0.5e-3).max(1e-6);
        let mut along = Vec::with_capacity(points.len());
        let mut total = 0.0_f32;
        for &point in points {
            let mut position = Vec3::from_array(point);
            if !self.use_world_space {
                position = world.transform_point3(position);
            }
            if !position.is_finite() {
                out.clear();
                return;
            }
            if let Some(last) = out.last() {
                let step = position.distance(last.position);
                if step <= near {
                    continue;
                }
                total += step;
            }
            along.push(total);
            out.push(RibbonPoint {
                position,
                half_width: 0.0,
                fade: 1.0,
                color: WHITE,
            });
        }
        if out.len() < 2 || !total.is_finite() || total <= 0.0 {
            out.clear();
            return;
        }
        for (point, distance) in out.iter_mut().zip(along) {
            let (width, color) = style(
                [self.start_width, self.end_width],
                [self.start_color, self.end_color],
                distance / total,
            );
            point.half_width = width * 0.5;
            point.color = color;
        }
    }
}

impl TrailRenderer {
    /// Trail times, in seconds.
    pub const TIME: std::ops::RangeInclusive<f32> = 0.05..=30.0;
    /// Positions remembered for one trail, the object's own one included.
    pub const POINTS: usize = 64;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| invalid("Trail Renderer", id, field);
        if !Self::TIME.contains(&self.time) {
            return Err(invalid("time"));
        }
        if !WIDTH.contains(&self.start_width) {
            return Err(invalid("start width"));
        }
        if !WIDTH.contains(&self.end_width) {
            return Err(invalid("end width"));
        }
        if !valid_color(&self.start_color) {
            return Err(invalid("start color"));
        }
        if !valid_color(&self.end_color) {
            return Err(invalid("end color"));
        }
        Ok(())
    }

    /// Seconds between remembered positions: two fewer spaces than points,
    /// so the oldest one reaches past `time` and the tail can be placed at it.
    pub fn spacing(&self) -> f64 {
        f64::from(self.time) / (Self::POINTS - 2) as f64
    }

    /// The width and colour of a point `age` seconds old: the start style at
    /// the object, the end style at the tail.
    pub fn style_at(&self, age: f64) -> (f32, [f32; 4]) {
        let share = (age / f64::from(self.time)).clamp(0.0, 1.0) as f32;
        style(
            [self.start_width, self.end_width],
            [self.start_color, self.end_color],
            share,
        )
    }
}

/// One point of a ribbon before it is drawn, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RibbonPoint {
    pub position: Vec3,
    pub half_width: f32,
    /// Multiplies the colour's alpha.
    pub fade: f32,
    pub color: [f32; 4],
}

/// Appends one ribbon through `points`, two or more, none at the same place
/// as the one before. Each point's tangent runs along its neighbours and
/// stays on the side of the one before, so where the path turns back the
/// ribbon folds over instead of swapping its edges. The first point's width
/// is negative, so no ribbon before it joins it.
pub fn push_ribbon(points: &[RibbonPoint], out: &mut Vec<DrawTrailPoint>) {
    let count = points.len();
    if count < 2 {
        return;
    }
    let mut last = Vec3::ZERO;
    for (index, point) in points.iter().enumerate() {
        let position = point.position;
        let along = if index == 0 {
            points[0].position - points[1].position
        } else if index == count - 1 {
            points[index - 1].position - position
        } else {
            points[index - 1].position - points[index + 1].position
        };
        // Where the path doubles back, the neighbours meet: use the step
        // towards the head instead.
        let mut tangent = along
            .try_normalize()
            .or_else(|| {
                let before = points[index.checked_sub(1)?].position;
                (before - position).try_normalize()
            })
            .unwrap_or(last);
        if tangent.dot(last) < 0.0 {
            tangent = -tangent;
        }
        last = tangent;
        out.push(DrawTrailPoint {
            position: position.to_array(),
            half_width: if index == 0 {
                -point.half_width
            } else {
                point.half_width
            },
            tangent: tangent.to_array(),
            fade: point.fade,
            color: point.color,
        });
    }
}

/// Adds a ribbon to `frame` as a system of its own with no particles: one
/// draw in the blended pass, sorted by its middle point. Fewer than two
/// points add nothing.
pub fn push_ribbon_system(
    frame: &mut ParticleFrame,
    owner_id: Option<Arc<str>>,
    blend: ParticleBlend,
    points: &[RibbonPoint],
) -> bool {
    if points.len() < 2 {
        return false;
    }
    let start = frame.trail_points.len();
    push_ribbon(points, &mut frame.trail_points);
    let sum = points
        .iter()
        .fold(Vec3::ZERO, |sum, point| sum + point.position);
    frame.systems.push(DrawParticleSystem {
        owner_id,
        start: frame.particles.len(),
        count: 0,
        center: (sum / points.len() as f32).to_array(),
        texture: None,
        blend,
        looks: None,
        sheet: false,
        trail: Some(start..frame.trail_points.len()),
    });
    true
}

/// The lines a scene shows while it is edited: each enabled Line Renderer
/// on an enabled object, in object order, at most [`MAX_RIBBONS`], placed
/// with `world(owner)`. Trails draw only in Play. None without a line.
pub fn edit_lines(
    scene: &ComponentScene,
    enabled: impl Fn(usize) -> bool,
    world: impl Fn(usize) -> DMat4,
) -> Option<ParticleFrame> {
    let mut frame = ParticleFrame::default();
    let mut points = Vec::new();
    let mut count = 0;
    for (owner, object) in scene.objects.iter().enumerate() {
        if !object
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::LineRenderer(_)))
            || !enabled(owner)
        {
            continue;
        }
        let pose = world(owner).as_mat4();
        for component in &object.components {
            let Component::LineRenderer(line) = &component.kind else {
                continue;
            };
            if !component.enabled {
                continue;
            }
            if count == MAX_RIBBONS {
                return Some(frame);
            }
            count += 1;
            line.ribbon(&line.points, pose, &mut points);
            push_ribbon_system(
                &mut frame,
                Some(object.id.as_str().into()),
                line.blend,
                &points,
            );
        }
    }
    (!frame.systems.is_empty()).then_some(frame)
}

/// [`edit_lines`] at the authored poses, for a view with no poses of its own.
pub fn authored_lines(scene: &ComponentScene) -> Option<ParticleFrame> {
    let has_lines = scene.objects.iter().any(|object| {
        object
            .components
            .iter()
            .any(|component| matches!(component.kind, Component::LineRenderer(_)))
    });
    if !has_lines {
        return None;
    }
    let hierarchy = ObjectHierarchy::build(&scene.objects).ok()?;
    let local: Vec<_> = scene
        .objects
        .iter()
        .map(|object| object.transform.clone())
        .collect();
    let mut world = Vec::new();
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .ok()?;
    edit_lines(
        scene,
        |owner| hierarchy.effectively_enabled[owner],
        |owner| world[owner],
    )
}

/// Adds `extra`'s systems after `frame`'s, keeping each system's ranges.
pub fn merged(frame: &ParticleFrame, extra: &ParticleFrame) -> ParticleFrame {
    let mut merged = ParticleFrame {
        particles: frame.particles.clone(),
        systems: frame.systems.clone(),
        looks: frame.looks.clone(),
        trail_points: frame.trail_points.clone(),
        meshes: frame.meshes.clone(),
        mesh_systems: frame.mesh_systems.clone(),
        gpu: [&frame.gpu[..], &extra.gpu[..]].concat(),
    };
    let (particles, looks, points, meshes) = (
        merged.particles.len(),
        merged.looks.len(),
        merged.trail_points.len(),
        merged.meshes.len(),
    );
    merged.particles.extend_from_slice(&extra.particles);
    merged.looks.extend_from_slice(&extra.looks);
    merged.trail_points.extend_from_slice(&extra.trail_points);
    merged.systems.extend(extra.systems.iter().map(|system| {
        DrawParticleSystem {
            start: system.start + particles,
            looks: system.looks.map(|first| first + looks),
            trail: system
                .trail
                .clone()
                .map(|trail| trail.start + points..trail.end + points),
            ..system.clone()
        }
    }));
    merged.meshes.extend_from_slice(&extra.meshes);
    merged
        .mesh_systems
        .extend(extra.mesh_systems.iter().map(|system| DrawMeshSystem {
            start: system.start + meshes,
            ..system.clone()
        }));
    merged
}

#[cfg(test)]
mod tests;
