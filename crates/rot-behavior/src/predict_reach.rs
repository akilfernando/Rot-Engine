//! Whether a place another game had a part in may be used here.
//!
//! A tick fails when something in it leaves the world, and Play stops. An
//! object below a predicted one, or one below a parent, can leave it while
//! the numbers in the state are fine, so a step that may not end the tick
//! has its place checked here as the tick would check it.
use std::collections::HashMap;

use glam::{DMat4, DQuat, DVec3, EulerRot};
use rot_scene::{Collider, ColliderShape, Transform};

use crate::component_runtime::ComponentWorld;
use crate::net::MAX_SYNC_TRANSLATION;
use crate::net_predict::PredictState;
use crate::predict_net::Place;
use crate::spatial::world_collider_transform;

/// A place and its rotation, in the world or below another.
type Pose = (DMat4, DQuat);

fn pose(transform: &Transform) -> Pose {
    let [x, y, z] = transform.rotation.map(f64::from);
    let rotation = DQuat::from_euler(EulerRot::ZYX, z, y, x);
    let vector = |values: [f32; 3]| DVec3::from_array(values.map(f64::from));
    (
        DMat4::from_scale_rotation_translation(
            vector(transform.scale),
            rotation,
            vector(transform.translation),
        ),
        rotation,
    )
}

fn on(parent: Pose, child: Pose) -> Pose {
    (parent.0 * child.0, parent.1 * child.1)
}

/// What each object of the world has below and on it, found once a tick.
pub(crate) struct Below<'a> {
    world: &'a ComponentWorld,
    /// The first object below each, and the next one beside it.
    first: Vec<Option<usize>>,
    next: Vec<Option<usize>>,
    colliders: HashMap<usize, Vec<&'a Collider>>,
    /// Offsets of the orbit cameras that follow an object.
    follows: HashMap<usize, Vec<[f32; 3]>>,
}

impl<'a> Below<'a> {
    pub(crate) fn new(world: &'a ComponentWorld) -> Self {
        let parents = &world.hierarchy.parents;
        let mut below = Self {
            world,
            first: vec![None; parents.len()],
            next: vec![None; parents.len()],
            colliders: HashMap::new(),
            follows: HashMap::new(),
        };
        for (index, parent) in parents.iter().enumerate() {
            if let Some(parent) = *parent {
                below.next[index] = below.first[parent].replace(index);
            }
        }
        for slot in world.colliders.iter() {
            // A mesh is checked where it is built.
            if !matches!(slot.collider.shape, ColliderShape::Mesh { .. }) {
                let on = below.colliders.entry(slot.owner_index).or_default();
                on.push(&slot.collider);
            }
        }
        for (target, offset) in world.draw_plan.orbit_follows() {
            below.follows.entry(target).or_default().push(offset);
        }
        below
    }
}

/// The object or one that hangs from it.
struct Part<'a> {
    index: usize,
    /// Seen from the object.
    pose: Pose,
    local: Transform,
    has_parent: bool,
    colliders: Vec<&'a Collider>,
    follows: Vec<[f32; 3]>,
}

/// An object, its parents and everything below it, as this tick has them.
pub(crate) struct Reach<'a> {
    parent: Option<Pose>,
    /// The object first.
    parts: Vec<Part<'a>>,
}

impl<'a> Reach<'a> {
    pub(crate) fn new(below: &Below<'a>, local: &[Transform], owner: usize) -> Self {
        let parents = &below.world.hierarchy.parents;
        let mut parent = None;
        let mut above = parents[owner];
        while let Some(index) = above {
            let here = pose(&local[index]);
            parent = Some(parent.map_or(here, |lower| on(here, lower)));
            above = parents[index];
        }
        let part = |index: usize, pose: Pose| Part {
            index,
            pose,
            local: local[index].clone(),
            has_parent: parents[index].is_some(),
            colliders: below.colliders.get(&index).cloned().unwrap_or_default(),
            follows: below.follows.get(&index).cloned().unwrap_or_default(),
        };
        let mut parts = vec![part(owner, (DMat4::IDENTITY, DQuat::IDENTITY))];
        let mut at = 0;
        while at < parts.len() {
            let above = parts[at].pose;
            let mut child = below.first[parts[at].index];
            while let Some(index) = child {
                parts.push(part(index, on(above, pose(&local[index]))));
                child = below.next[index];
            }
            at += 1;
        }
        Self { parent, parts }
    }

    pub(crate) fn check(&self, state: &PredictState) -> Result<(), String> {
        self.check_place((state.translation, state.rotation))
    }

    pub(crate) fn check_place(&self, (translation, rotation): Place) -> Result<(), String> {
        let object = Transform {
            translation,
            rotation,
            scale: self.parts[0].local.scale,
        };
        object.validate().map_err(|error| error.to_string())?;
        let here = pose(&object);
        let here = self.parent.map_or(here, |parent| on(parent, here));
        for (index, part) in self.parts.iter().enumerate() {
            let (matrix, turn) = on(here, part.pose);
            let place = matrix.w_axis.truncate();
            let inside = |offset: [f32; 3]| {
                (place + DVec3::from_array(offset.map(f64::from)))
                    .abs()
                    .max_element()
                    <= f64::from(MAX_SYNC_TRANSLATION)
            };
            if !inside([0.0; 3]) || !part.follows.iter().all(|offset| inside(*offset)) {
                return Err(format!(
                    "it would leave the world, {MAX_SYNC_TRANSLATION} units from its middle"
                ));
            }
            if part.colliders.is_empty() {
                continue;
            }
            let local = if index == 0 { &object } else { &part.local };
            let transform = world_collider_transform(local, matrix, turn, part.has_parent)?;
            for collider in &part.colliders {
                collider
                    .resolve(&transform)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}
