//! A Lens Flare: rings, discs and streaks a bright source throws across the
//! picture, along the line from the source through the middle of the view.
//!
//! The component says what the flare looks like. Each view finds out on its
//! own how much of the source it can see, so two cameras fade on their own.
use crate::component_scene::{Component, ObjectNode};
use crate::{Lighting, SceneError};
use glam::{DMat4, Vec3};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;
use std::sync::Arc;

/// A Lens Flare beside a Light, or on any object. Beside a Light it takes
/// the light's colour and goes out with it; a Directional light's flare
/// comes from where the light does, however far, and any other from the
/// object's place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LensFlare {
    /// How bright every element is. 0 draws none.
    pub intensity: f32,
    /// Multiplies every element's colour, and the light's.
    pub color: [f32; 3],
    /// Multiplies every element's size.
    pub size: f32,
    /// How wide the source is, in scene units. The flare fades by how much of
    /// this disc shows. A Directional light has a width of its own.
    pub source_radius: f32,
    /// What the flare is made of, drawn over one another as light.
    pub elements: Vec<FlareElement>,
}

/// One shape of a flare.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FlareElement {
    pub shape: FlareShape,
    /// The picture a Texture element draws, by its asset ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub texture: Option<String>,
    /// Along the line from the source: 0 is at the source, 1 the middle of
    /// the view, and 2 as far again on the other side.
    pub position: f32,
    /// Its width, as a share of the view's height.
    pub size: f32,
    pub color: [f32; 3],
    pub brightness: f32,
    /// 0 has a hard edge, 1 fades from the middle out.
    pub softness: f32,
    /// Degrees counter-clockwise.
    #[serde(skip_serializing_if = "is_zero")]
    pub angle: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlareShape {
    #[default]
    Disc,
    Ring,
    /// A thin line of light across its width.
    Streak,
    Texture,
}

impl FlareShape {
    pub const ALL: [Self; 4] = [Self::Disc, Self::Ring, Self::Streak, Self::Texture];
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

impl Default for FlareElement {
    fn default() -> Self {
        Self {
            shape: FlareShape::Disc,
            texture: None,
            position: 0.0,
            size: 0.2,
            color: [1.0; 3],
            brightness: 0.5,
            softness: 1.0,
            angle: 0.0,
        }
    }
}

impl Default for LensFlare {
    fn default() -> Self {
        FlarePreset::Sun.flare()
    }
}

/// A ready-made look to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlarePreset {
    /// A wide glow with a halo and a row of ghosts.
    Sun,
    /// A small glow and one faint ghost.
    Lamp,
    /// A long streak across the view.
    Streak,
}

impl FlarePreset {
    pub const ALL: [Self; 3] = [Self::Sun, Self::Lamp, Self::Streak];

    pub fn flare(self) -> LensFlare {
        use FlareShape::{Disc, Ring, Streak};
        let part = |shape, position, size, color, brightness, softness| FlareElement {
            shape,
            position,
            size,
            color,
            brightness,
            softness,
            ..Default::default()
        };
        let (source_radius, elements) = match self {
            Self::Sun => (
                0.5,
                vec![
                    part(Disc, 0.0, 0.6, [1.0, 0.9, 0.72], 0.35, 1.0),
                    part(Ring, 0.0, 0.7, [1.0, 0.7, 0.45], 0.05, 0.6),
                    part(Disc, 0.55, 0.06, [0.5, 0.8, 1.0], 0.12, 0.2),
                    part(Disc, 1.35, 0.14, [0.6, 1.0, 0.6], 0.07, 0.3),
                    part(Ring, 1.7, 0.26, [1.0, 0.6, 0.3], 0.07, 0.4),
                    part(Disc, 2.0, 0.34, [0.5, 0.6, 1.0], 0.05, 0.3),
                ],
            ),
            Self::Lamp => (
                0.15,
                vec![
                    part(Disc, 0.0, 0.3, [1.0; 3], 0.6, 1.0),
                    part(Streak, 0.0, 0.5, [1.0; 3], 0.25, 1.0),
                    part(Disc, 1.6, 0.08, [0.8, 0.9, 1.0], 0.05, 0.3),
                ],
            ),
            Self::Streak => (
                0.15,
                vec![
                    part(Streak, 0.0, 2.4, [0.45, 0.65, 1.0], 0.8, 1.0),
                    part(Disc, 0.0, 0.2, [0.8, 0.9, 1.0], 0.7, 1.0),
                    part(Streak, 2.0, 0.6, [0.45, 0.65, 1.0], 0.1, 1.0),
                ],
            ),
        };
        LensFlare {
            intensity: 1.0,
            color: [1.0; 3],
            size: 1.0,
            source_radius,
            elements,
        }
    }
}

impl FlareElement {
    pub const POSITION: RangeInclusive<f32> = -2.0..=4.0;
    pub const SIZE: RangeInclusive<f32> = 0.001..=4.0;
    pub const BRIGHTNESS: RangeInclusive<f32> = 0.0..=100.0;
    pub const SOFTNESS: RangeInclusive<f32> = 0.0..=1.0;
    pub const ANGLE: RangeInclusive<f32> = -360.0..=360.0;
}

impl LensFlare {
    pub const INTENSITY: RangeInclusive<f32> = 0.0..=100.0;
    pub const SIZE: RangeInclusive<f32> = 0.0..=10.0;
    pub const SOURCE_RADIUS: RangeInclusive<f32> = 0.0..=1000.0;
    /// Elements one flare can have.
    pub const MAX_ELEMENTS: usize = 16;
    /// Flares one view draws at once: the first ones in Hierarchy order whose
    /// source is in it. The rest are not drawn.
    pub const MAX_IN_VIEW: usize = 32;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field: &str| SceneError::Invalid(format!("Lens Flare {id} has an invalid {field}."));
        let color = |color: &[f32; 3]| color.iter().all(|channel| (0.0..=1.0).contains(channel));
        if !Self::INTENSITY.contains(&self.intensity) {
            return Err(invalid("intensity"));
        }
        if !color(&self.color) {
            return Err(invalid("color"));
        }
        if !Self::SIZE.contains(&self.size) {
            return Err(invalid("size"));
        }
        if !Self::SOURCE_RADIUS.contains(&self.source_radius) {
            return Err(invalid("source radius"));
        }
        if self.elements.len() > Self::MAX_ELEMENTS {
            return Err(SceneError::Invalid(format!(
                "Lens Flare {id} has more than {} elements.",
                Self::MAX_ELEMENTS
            )));
        }
        for element in &self.elements {
            if !FlareElement::POSITION.contains(&element.position) {
                return Err(invalid("element position"));
            }
            if !FlareElement::SIZE.contains(&element.size) {
                return Err(invalid("element size"));
            }
            if !color(&element.color) {
                return Err(invalid("element color"));
            }
            if !FlareElement::BRIGHTNESS.contains(&element.brightness) {
                return Err(invalid("element brightness"));
            }
            if !FlareElement::SOFTNESS.contains(&element.softness) {
                return Err(invalid("element softness"));
            }
            if !FlareElement::ANGLE.contains(&element.angle) {
                return Err(invalid("element angle"));
            }
            if let Some(texture) = &element.texture {
                crate::validate_id(texture)?;
            }
        }
        Ok(())
    }

    /// The pictures its elements name, whatever shape each has now.
    pub fn textures(&self) -> impl Iterator<Item = &String> {
        self.elements
            .iter()
            .filter_map(|element| element.texture.as_ref())
    }

    pub fn textures_mut(&mut self) -> impl Iterator<Item = &mut Option<String>> {
        self.elements.iter_mut().map(|element| &mut element.texture)
    }
}

/// What a script changed of a flare for this Play.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlareRuntimeOverride {
    pub enabled: Option<bool>,
    pub intensity: Option<f32>,
}

/// One Lens Flare an object, with a light beside it or none.
pub(crate) fn validate_owner(object: &ObjectNode) -> Result<(), SceneError> {
    let mut found = false;
    for component in &object.components {
        let Component::LensFlare(flare) = &component.kind else {
            continue;
        };
        if std::mem::replace(&mut found, true) {
            return Err(SceneError::Invalid(format!(
                "Object {} has more than one Lens Flare.",
                object.id
            )));
        }
        flare.validate(&component.id)?;
    }
    Ok(())
}

/// Where a flare's light comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlareSource {
    /// Toward a Directional light: a unit vector.
    Sun(Vec3),
    Place(Vec3),
}

/// One flare a frame draws, before any view looks for its source.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawFlare {
    pub owner_id: Arc<str>,
    pub component_id: Arc<str>,
    pub flare: LensFlare,
    pub source: FlareSource,
    /// The colour of the light beside it at full brightness, or white.
    pub light: [f32; 3],
}

impl DrawFlare {
    /// The flare in `slot` of `object` where `world` puts it, taking what
    /// `lighting` says of the light beside it and what a script `set`. None
    /// while it shows nothing: it is off, its intensity or size is 0, it has
    /// no elements, or its light is out.
    pub fn resolve(
        object: &ObjectNode,
        slot: usize,
        world: DMat4,
        lighting: &Lighting,
        set: Option<&FlareRuntimeOverride>,
    ) -> Option<Self> {
        let part = &object.components[slot];
        let Component::LensFlare(flare) = &part.kind else {
            return None;
        };
        let set = set.copied().unwrap_or_default();
        if !set.enabled.unwrap_or(part.enabled) {
            return None;
        }
        let mut flare = flare.clone();
        flare.intensity = set.intensity.unwrap_or(flare.intensity);
        if flare.intensity <= 0.0 || flare.size <= 0.0 || flare.elements.is_empty() {
            return None;
        }
        let mut source = FlareSource::Place(Vec3::ZERO);
        let mut light = [1.0; 3];
        let mut lights = object
            .components
            .iter()
            .filter(|part| matches!(part.kind, Component::Light { .. }))
            .peekable();
        if lights.peek().is_some() {
            let part = lights.find(|part| part.enabled)?;
            let Component::Light {
                color,
                intensity,
                kind,
                ..
            } = &part.kind
            else {
                return None;
            };
            // What the frame lights with, which a script may have changed.
            let drawn = match lighting {
                Lighting::Authored { lights, .. } => lights.get(&part.id),
                _ => None,
            };
            let (on, color, intensity) = drawn.map_or((true, *color, *intensity), |light| {
                (light.enabled, light.color, light.intensity)
            });
            let brightest = color.into_iter().fold(0.0, f32::max);
            if !on || intensity <= 0.0 || brightest <= 0.0 {
                return None;
            }
            light = color.map(|channel| channel / brightest);
            if kind.is_directional() {
                source = FlareSource::Sun(Vec3::Z);
            }
        }
        let mut found = Self {
            owner_id: object.id.as_str().into(),
            component_id: part.id.as_str().into(),
            flare,
            source,
            light,
        };
        found.move_to(world);
        let finite = match found.source {
            FlareSource::Sun(toward) => toward != Vec3::ZERO && toward.is_finite(),
            FlareSource::Place(place) => place.is_finite(),
        };
        finite.then_some(found)
    }

    /// Take the source to where `world` puts its object.
    pub fn move_to(&mut self, world: DMat4) {
        self.source = match self.source {
            FlareSource::Sun(_) => {
                FlareSource::Sun(world.z_axis.truncate().normalize_or_zero().as_vec3())
            }
            FlareSource::Place(_) => FlareSource::Place(world.w_axis.truncate().as_vec3()),
        };
    }
}

#[cfg(test)]
#[path = "lens_flare_tests.rs"]
mod tests;
