//! What a frame refuses to draw because of where it is, object by object.
//! A game in a session asks before it puts an object where another game
//! says it is, so the answer comes from the same functions as the frame.
use glam::{DMat4, DQuat};

use super::{component_draw_matrix, component_light_transform, ComponentDrawPlan, RuntimeCamera};
use crate::{PlayerView, SceneError};

/// Something on or following an object that a frame places in the world.
#[derive(Clone, Debug)]
pub struct PlacedPart(Kind);

#[derive(Clone, Debug)]
enum Kind {
    /// A mesh or sprite, with its own matrix below the object's.
    Draw(Option<DMat4>),
    Light {
        is_directional: bool,
        has_cookie: bool,
        is_turned: bool,
    },
    /// An orbit camera that looks at the object.
    Orbit(PlayerView),
}

impl PlacedPart {
    /// Whether it follows the object rather than being on it.
    pub fn follows(&self) -> bool {
        matches!(self.0, Kind::Orbit(_))
    }

    /// Whether a frame can be built with the object at `world`.
    pub fn check(&self, world: DMat4, rotation: DQuat) -> Result<(), SceneError> {
        match &self.0 {
            Kind::Draw(local) => {
                let world = local.map_or(world, |local| world * local);
                component_draw_matrix(world, "it").map(|_| ())
            }
            Kind::Light {
                is_directional,
                has_cookie,
                is_turned,
            } => component_light_transform(
                world,
                (*is_directional, *has_cookie),
                "it",
                is_turned.then_some(rotation),
            )
            .map(|_| ()),
            Kind::Orbit(view) => view
                .resolve_world_anchor(Some(world.w_axis.truncate().to_array()))
                .map(|_| ()),
        }
    }
}

impl ComponentDrawPlan {
    /// Every placed part with the index of the object it depends on. An
    /// orbit camera counts whether it is the active one or not, since a
    /// script or a Camera Area may switch to it.
    pub fn placed_parts(&self) -> impl Iterator<Item = (usize, PlacedPart)> + '_ {
        let draws = self
            .draw_owners
            .iter()
            .zip(&self.draw_locals)
            .map(|(&owner, local)| (owner, Kind::Draw(*local)));
        let lights = self.light_owners.iter().map(|light| {
            let kind = Kind::Light {
                is_directional: light.is_directional,
                has_cookie: light.has_cookie,
                is_turned: light.is_turned,
            };
            (light.owner_index, kind)
        });
        let orbits = self.cameras.values().filter_map(|camera| match camera {
            RuntimeCamera::Orbit {
                view,
                follow_index: Some(index),
            } => Some((*index, Kind::Orbit(view.clone()))),
            _ => None,
        });
        draws
            .chain(lights)
            .chain(orbits)
            .map(|(owner, kind)| (owner, PlacedPart(kind)))
    }
}
