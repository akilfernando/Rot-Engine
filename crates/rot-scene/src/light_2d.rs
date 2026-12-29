//! A Light 2D: light for the Lit sprites and tilemaps of a scene.
//!
//! It lies in its object's XY plane, as a sprite does. A view adds up the
//! lights that reach a Sorting Order and a Lit sprite of that order is
//! multiplied by the sum. Meshes never see one, and a Light never reaches a
//! sprite.
use crate::component_scene::{Component, ObjectNode};
use crate::sorting_layers::SortingLayers;
use crate::SceneError;
use glam::{DMat4, Vec3};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Light2d {
    pub kind: Light2dKind,
    pub color: [f32; 3],
    /// Multiplies the colour. 1 shows a sprite as an unlit one is drawn.
    pub intensity: f32,
    /// A Point light is at full strength this far out, in scene units.
    pub inner_radius: f32,
    /// And fades to nothing here.
    pub outer_radius: f32,
    /// Degrees of the cone a Point light fills, around the object's up axis.
    /// 360 is all round.
    #[serde(skip_serializing_if = "is_all_round")]
    pub angle: f32,
    /// The project Sorting Layers it reaches, by ID; none is every layer.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sorting_layers: Vec<u32>,
    /// The lowest Sorting Order it reaches on each of those layers.
    #[serde(skip_serializing_if = "is_lowest")]
    pub min_order: i32,
    /// And the highest.
    #[serde(skip_serializing_if = "is_highest")]
    pub max_order: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light2dKind {
    /// The same light everywhere.
    Global,
    #[default]
    Point,
}

fn is_all_round(angle: &f32) -> bool {
    *angle == *Light2d::ANGLE.end()
}

fn is_lowest(order: &i32) -> bool {
    *order == *Light2d::ORDER.start()
}

fn is_highest(order: &i32) -> bool {
    *order == *Light2d::ORDER.end()
}

impl Default for Light2d {
    fn default() -> Self {
        Self {
            kind: Light2dKind::Point,
            color: [1.0; 3],
            intensity: 1.0,
            inner_radius: 0.0,
            outer_radius: 4.0,
            angle: *Self::ANGLE.end(),
            sorting_layers: Vec::new(),
            min_order: *Self::ORDER.start(),
            max_order: *Self::ORDER.end(),
        }
    }
}

impl Light2d {
    pub const INTENSITY: RangeInclusive<f32> = 0.0..=100.0;
    /// Furthest radius, as a sprite's largest side.
    pub const MAX_RADIUS: f32 = crate::sprite::SpriteRenderer::MAX_SIZE;
    pub const OUTER_RADIUS: RangeInclusive<f32> = 0.01..=Self::MAX_RADIUS;
    pub const ANGLE: RangeInclusive<f32> = 1.0..=360.0;
    pub const ORDER: RangeInclusive<i32> = crate::sprite::SpriteRenderer::SORTING_ORDER;
    /// Point lights one view draws: the ones that cover most of it, then the
    /// first in the Hierarchy. The rest are not drawn.
    pub const MAX_IN_VIEW: usize = 64;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field: &str| SceneError::Invalid(format!("Light 2D {id} has an invalid {field}."));
        if !self.color.iter().all(|part| (0.0..=1.0).contains(part)) {
            return Err(invalid("color"));
        }
        if !Self::INTENSITY.contains(&self.intensity) {
            return Err(invalid("intensity"));
        }
        if !Self::OUTER_RADIUS.contains(&self.outer_radius) {
            return Err(invalid("outer radius"));
        }
        if !(0.0..=self.outer_radius).contains(&self.inner_radius) {
            return Err(invalid("inner radius"));
        }
        if !Self::ANGLE.contains(&self.angle) {
            return Err(invalid("angle"));
        }
        if self.sorting_layers.len() > crate::sorting_layers::MAX_SORTING_LAYERS {
            return Err(invalid("sorting layers"));
        }
        let orders = Self::ORDER;
        if !orders.contains(&self.min_order)
            || !orders.contains(&self.max_order)
            || self.min_order > self.max_order
        {
            return Err(invalid("order range"));
        }
        Ok(())
    }

    /// The sort keys it reaches, as ranges with both ends in them. A layer
    /// the project no longer has counts as Default, as it does for a sprite.
    pub fn reach(&self, layers: &SortingLayers) -> Arc<[[i32; 2]]> {
        let range = |layer| {
            [
                layers.sort_key(layer, self.min_order),
                layers.sort_key(layer, self.max_order),
            ]
        };
        if !self.sorting_layers.is_empty() {
            return self.sorting_layers.iter().map(|id| range(*id)).collect();
        }
        if is_lowest(&self.min_order) && is_highest(&self.max_order) {
            return [[i32::MIN, i32::MAX]].into();
        }
        layers
            .layers()
            .iter()
            .map(|layer| range(layer.id))
            .collect()
    }
}

pub(crate) fn validate_owner(object: &ObjectNode) -> Result<(), SceneError> {
    object
        .components
        .iter()
        .try_for_each(|component| match &component.kind {
            Component::Light2d(light) => light.validate(&component.id),
            _ => Ok(()),
        })
}

/// What a script or a Timeline changed of a light for this Play.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light2dRuntimeOverride {
    pub enabled: Option<bool>,
    pub intensity: Option<f32>,
    pub color: Option<[f32; 3]>,
    pub outer_radius: Option<f32>,
}

/// One light of a frame, where its object is.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawLight2d {
    pub owner_id: Arc<str>,
    pub kind: Light2dKind,
    /// Colour times intensity.
    pub color: [f32; 3],
    pub inner_radius: f32,
    pub outer_radius: f32,
    /// Degrees; 360 is all round.
    pub angle: f32,
    pub center: Vec3,
    /// Unit axes of the plane it lies in; the cone points along `up`.
    pub right: Vec3,
    pub up: Vec3,
    /// The sort keys it reaches, from [`Light2d::reach`].
    pub reach: Arc<[[i32; 2]]>,
}

impl DrawLight2d {
    /// The light in `slot` of `object` where `world` puts it, with what a
    /// script `set`. None for another component and for a light that gives
    /// no light.
    pub fn resolve(
        object: &ObjectNode,
        slot: usize,
        world: DMat4,
        layers: &SortingLayers,
        set: Option<&Light2dRuntimeOverride>,
    ) -> Option<Self> {
        let part = &object.components[slot];
        let Component::Light2d(light) = &part.kind else {
            return None;
        };
        let set = set.copied().unwrap_or_default();
        let intensity = set.intensity.unwrap_or(light.intensity);
        let color = set.color.unwrap_or(light.color);
        if !set.enabled.unwrap_or(part.enabled) || intensity <= 0.0 || color == [0.0; 3] {
            return None;
        }
        let outer_radius = set.outer_radius.unwrap_or(light.outer_radius);
        let mut found = Self {
            owner_id: object.id.as_str().into(),
            kind: light.kind,
            color: color.map(|part| part * intensity),
            inner_radius: light.inner_radius.min(outer_radius),
            outer_radius,
            angle: light.angle,
            center: Vec3::ZERO,
            right: Vec3::X,
            up: Vec3::Y,
            reach: light.reach(layers),
        };
        found.move_to(world);
        (found.center.is_finite() && found.right.is_finite() && found.up.is_finite())
            .then_some(found)
    }

    /// Take the light to where `world` puts its object. Its radii are in
    /// scene units, so the object's scale leaves them as they are.
    pub fn move_to(&mut self, world: DMat4) {
        let up = world.y_axis.truncate().normalize_or_zero();
        let normal = world.x_axis.truncate().cross(up).normalize_or_zero();
        self.center = world.w_axis.truncate().as_vec3();
        self.up = up.as_vec3();
        self.right = up.cross(normal).as_vec3();
    }

    pub fn reaches(&self, sort_key: i32) -> bool {
        reaches(&self.reach, sort_key)
    }
}

pub fn reaches(reach: &[[i32; 2]], sort_key: i32) -> bool {
    (reach.iter()).any(|[low, high]| (*low..=*high).contains(&sort_key))
}

/// What each light that gives light among `objects` reaches, for a note on a
/// Lit sprite that none does.
pub fn enabled_lights(objects: &[ObjectNode], layers: &SortingLayers) -> Vec<Arc<[[i32; 2]]>> {
    let on = |object: &ObjectNode| {
        let mut next = Some(object);
        // A valid scene has no loop of parents; stop at one all the same.
        for _ in 0..objects.len() {
            let Some(object) = next else {
                return true;
            };
            if !object.enabled {
                return false;
            }
            let parent = object.parent.as_deref();
            next = parent.and_then(|id| objects.iter().find(|object| object.id == id));
        }
        next.is_none()
    };
    (objects.iter())
        .flat_map(|object| object.components.iter().map(move |part| (object, part)))
        .filter_map(|(object, part)| match &part.kind {
            Component::Light2d(light)
                if part.enabled
                    && light.intensity > 0.0
                    && light.color != [0.0; 3]
                    && on(object) =>
            {
                Some(light.reach(layers))
            }
            _ => None,
        })
        .collect()
}

/// Whether a component is a sprite or tilemap that Light 2D lights.
pub fn is_lit(component: &Component) -> bool {
    match component {
        Component::SpriteRenderer(sprite) => sprite.lit,
        Component::Tilemap(tilemap) => tilemap.lit,
        _ => false,
    }
}

#[cfg(test)]
#[path = "light_2d_tests.rs"]
mod tests;
