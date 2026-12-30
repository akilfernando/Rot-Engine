//! Follow: a top-level Game UI element whose anchor point sits each frame
//! where an object in the world appears on screen.
//!
//! The scene side only says where each followed point is in the world this
//! frame, from the same world matrices the frame draws. The host projects it
//! through the camera it draws the player's view with and moves the element
//! for drawing alone: nothing is saved and scripts read the authored rect.
use super::{UiDrawPlan, UiOverride};
use crate::component_scene::{ComponentScene, ObjectHierarchy};
use crate::{validate_id, SceneError};
use glam::DMat4;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// The object a top-level element sits over, and where on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiFollow {
    /// The followed object's id.
    pub object: String,
    /// Added to the object's world position, in world units, so a bar can
    /// sit above a head without turning with it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: [f32; 3],
    /// Hidden, and taking no input, while the point is behind the camera.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub hide_behind_camera: bool,
}

fn is_zero(value: &[f32; 3]) -> bool {
    *value == [0.0; 3]
}

fn on() -> bool {
    true
}

fn is_on(value: &bool) -> bool {
    *value
}

/// Largest offset on each axis, as for a transform's position.
pub const MAX_FOLLOW_OFFSET: f32 = 1.0e6;

impl UiFollow {
    pub fn new(object: impl Into<String>) -> Self {
        Self {
            object: object.into(),
            offset: [0.0; 3],
            hide_behind_camera: true,
        }
    }

    pub fn validate(&self, rect: &str) -> Result<(), SceneError> {
        validate_id(&self.object)?;
        if !self
            .offset
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MAX_FOLLOW_OFFSET)
        {
            return Err(SceneError::Invalid(format!(
                "UI Rect {rect} Follow offset must be finite numbers from -1000000 to 1000000"
            )));
        }
        Ok(())
    }
}

/// One element's followed point this frame.
#[derive(Clone, Debug, PartialEq)]
pub struct UiFollowPoint {
    pub layer: usize,
    pub row: usize,
    /// In world units; none when the object is missing, destroyed or
    /// disabled, which hides the element.
    pub point: Option<[f64; 3]>,
    pub hide_behind_camera: bool,
}

impl UiFollowPoint {
    /// Move the point `alpha` of the way to where `next` has it, when both
    /// are the same element's.
    pub(crate) fn towards(&mut self, next: &Self, alpha: f32) {
        if (self.layer, self.row) != (next.layer, next.row) {
            return;
        }
        if let (Some(from), Some(to)) = (&mut self.point, next.point) {
            for (from, to) in from.iter_mut().zip(to) {
                *from += (to - *from) * f64::from(alpha);
            }
        }
    }
}

/// Every followed point of a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiFollowFrame {
    pub points: Vec<UiFollowPoint>,
}

/// Built with the draw plan: the Canvas's top-level rows, and where to
/// find any object one may follow.
#[derive(Clone, Debug)]
pub struct UiFollowPlan {
    /// Top-level rows by Rect Transform id, with their authored Follow.
    rows: Vec<(String, usize, usize, Option<UiFollow>)>,
    /// Each object's index and whether it is enabled as authored.
    objects: HashMap<String, (usize, bool)>,
}

impl UiFollowPlan {
    /// None when the Canvas has no top-level Rect Transform.
    pub fn new(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        plan: &UiDrawPlan,
    ) -> Option<Self> {
        let mut rows = Vec::new();
        for (layer_index, layer) in plan.layers.iter().enumerate() {
            for (row_index, row) in layer.rows.iter().enumerate() {
                if row.parent.is_some() || row.rect_id.is_empty() {
                    continue;
                }
                let follow = row.rect.as_ref().and_then(|rect| rect.follow.clone());
                rows.push((row.rect_id.clone(), layer_index, row_index, follow));
            }
        }
        if rows.is_empty() {
            return None;
        }
        let objects = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| {
                let enabled = hierarchy
                    .effectively_enabled
                    .get(index)
                    .copied()
                    .unwrap_or(object.enabled);
                (object.id.clone(), (index, enabled))
            })
            .collect();
        Some(Self { rows, objects })
    }

    /// Where each followed element's point is in this frame's world. A
    /// script's Follow replaces the authored one. `effective` is each
    /// object's enabled state now; none uses the authored one. None when
    /// nothing follows.
    pub fn frame(
        &self,
        world: &[DMat4],
        effective: Option<&[bool]>,
        overrides: &BTreeMap<String, UiOverride>,
    ) -> Option<Arc<UiFollowFrame>> {
        let mut points = Vec::new();
        for (id, layer, row, authored) in &self.rows {
            let follow = match overrides.get(id).and_then(|entry| entry.follow.as_ref()) {
                Some(script) => script.as_ref(),
                None => authored.as_ref(),
            };
            let Some(follow) = follow else {
                continue;
            };
            let point = self
                .objects
                .get(follow.object.as_str())
                .filter(|(index, authored)| {
                    effective.map_or(*authored, |mask| mask.get(*index).copied().unwrap_or(false))
                })
                .and_then(|(index, _)| world.get(*index))
                .map(|matrix| {
                    let offset = glam::Vec3::from_array(follow.offset).as_dvec3();
                    (matrix.w_axis.truncate() + offset).to_array()
                })
                .filter(|point| point.iter().all(|value| value.is_finite()));
            points.push(UiFollowPoint {
                layer: *layer,
                row: *row,
                point,
                hide_behind_camera: follow.hide_behind_camera,
            });
        }
        (!points.is_empty()).then(|| Arc::new(UiFollowFrame { points }))
    }
}

#[cfg(test)]
#[path = "game_ui_follow_tests.rs"]
mod tests;
