//! Which plants of a Foliage group with a Draw Distance one view draws.
//!
//! The group's placements are bucketed once into cells
//! (`rot_scene::foliage_cells`). Each frame this tests each cell, not each
//! plant: a cell is drawn when the nearest point of the box around its
//! plants' bases is closer to the camera than the Draw Distance. The main
//! view and the shadow passes draw the same rows, so a plant that is drawn
//! casts its shadow and one that is not casts none. A group without a Draw
//! Distance is not passed through here and draws every plant as before.
//!
//! Over the last quarter of the distance a cell thins out: each plant has
//! a fixed threshold from its own position, plants are ordered by it, and
//! a cell that keeps a fraction draws the prefix below it. Plants near
//! their threshold shrink toward their base first. Nothing is blended or
//! sorted.
use glam::{Mat4, Vec3};
use rot_scene::foliage::{FoliageRow, FADE_FRACTION, SHRINK_BAND};

use crate::frustum::{self, Frustum};

/// The camera a view culls plants from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FoliageView {
    pub eye: Vec3,
    pub frustum: Option<Frustum>,
    /// Plants outside the view still cast shadows into it.
    pub casts_shadows: bool,
    /// Multiplies every Draw Distance: the quality level's LOD Bias.
    pub distance_scale: f32,
    /// The most of a cell's plants drawn: the LOD Bias, at most 1. It
    /// thins by the same thresholds as the fade.
    pub density: f32,
    /// The scene's wind Strength: plants lean up to this times their
    /// Wind Response per metre of height, so the view test widens by it.
    pub wind_strength: f32,
}

impl FoliageView {
    /// `eye_mode` is the camera's `[x, y, z, perspective]`; an orthographic
    /// camera carries its direction instead, so its eye is the middle of the
    /// near plane.
    /// `lod_bias` is the view's quality level LOD Bias; 1 at Default and
    /// High draws as without quality levels.
    pub(crate) fn new(
        view_projection: Mat4,
        eye_mode: [f32; 4],
        casts_shadows: bool,
        lod_bias: f32,
    ) -> Self {
        let eye = if eye_mode[3] > 0.5 {
            Vec3::from_slice(&eye_mode[..3])
        } else {
            let inverse = view_projection.inverse();
            inverse.project_point3(Vec3::ZERO)
        };
        Self {
            eye,
            frustum: Frustum::from_view_projection(view_projection),
            casts_shadows,
            distance_scale: lod_bias,
            density: lod_bias.min(1.0),
            wind_strength: 0.0,
        }
    }
}

/// The distance from `eye` to the nearest point of a box.
pub(crate) fn box_distance(eye: Vec3, center: Vec3, extents: Vec3) -> f32 {
    ((eye - center).abs() - extents).max(Vec3::ZERO).length()
}

/// How much of a cell is kept at `distance` from the camera with a Draw
/// Distance of `limit`: 1 before the fade, falling to 0 at the limit over
/// its last [`FADE_FRACTION`].
pub(crate) fn fade(distance: f32, limit: f32) -> f32 {
    ((limit - distance) / (limit * FADE_FRACTION)).clamp(0.0, 1.0)
}

/// The size a plant with `threshold` is drawn at when its cell keeps `fade`
/// of its plants, and `density` of them at most: 0 is not drawn. A plant
/// shrinks to nothing over a [`SHRINK_BAND`] of fade before its threshold
/// is passed, so plants leave one by one and none pops.
pub(crate) fn plant_scale(threshold: f32, fade: f32, density: f32) -> f32 {
    if threshold >= density {
        return 0.0;
    }
    ((fade * (1.0 + SHRINK_BAND) - threshold / density) / SHRINK_BAND).clamp(0.0, 1.0)
}

/// The plants of `row` to draw, as placement indices with a scale for each
/// (1 draws the plant at its own size). `local` is the mesh's local box.
/// Returns `None` when the group has no Draw Distance and draws every plant.
pub(crate) fn select(
    row: &FoliageRow,
    world: Mat4,
    local: (Vec3, Vec3),
    view: &FoliageView,
) -> Option<Vec<(u32, f32)>> {
    let distance = row.draw_distance? * view.distance_scale;
    let density = view.density;
    let cells = row.placements.cells();
    // The farthest any vertex of the mesh reaches from a plant's base, before
    // the plant's own scale.
    let reach = (local.0.abs() + local.1).length();
    let mut out = Vec::new();
    for cell in &cells.cells {
        let lo = Vec3::from(cell.lo);
        let hi = Vec3::from(cell.hi);
        let (center, extents) = frustum::world_aabb(world, (lo + hi) * 0.5, (hi - lo) * 0.5);
        let fade = fade(box_distance(view.eye, center, extents), distance);
        if fade <= 0.0 {
            continue;
        }
        if !view.casts_shadows {
            if let Some(frustum) = &view.frustum {
                let lean = 1.0 + view.wind_strength * row.wind_response;
                let (_, pad) = frustum::world_aabb(
                    world,
                    Vec3::ZERO,
                    Vec3::splat(reach * cell.max_scale * lean),
                );
                if !frustum.intersects_aabb(center, extents + pad) {
                    continue;
                }
            }
        }
        // Plants are ordered by threshold, so the kept ones are a prefix.
        let kept = cells.kept(cell, density * (fade * (1.0 + SHRINK_BAND)).min(1.0));
        let start = cell.start as usize;
        for at in start..start + kept {
            let scale = plant_scale(cells.thresholds[at], fade, density);
            if scale > 0.0 {
                out.push((cells.order[at], scale));
            }
        }
    }
    Some(out)
}
