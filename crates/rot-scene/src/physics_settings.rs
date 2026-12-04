//! Project-wide collision layers and matrix.
use crate::sorting_layers::SortingLayers;
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

pub const LAYER_COUNT: usize = 32;
pub const DEFAULT_LAYER: u8 = 0;
const DEFAULT_NAME: &str = "Default";

/// The generation distinguishes assignments made before a slot was deleted.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerAssignment {
    #[serde(deserialize_with = "deserialize_layer")]
    pub layer: u8,
    #[serde(default, skip_serializing_if = "is_zero_generation")]
    pub layer_generation: u32,
}

pub(crate) fn deserialize_layer<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<u8, D::Error> {
    let layer = u8::deserialize(deserializer)?;
    layer_index(layer).map_err(de::Error::custom)?;
    Ok(layer)
}

pub(crate) fn is_default_layer(layer: &u8) -> bool {
    *layer == DEFAULT_LAYER
}

pub(crate) fn is_zero_generation(generation: &u32) -> bool {
    *generation == 0
}

impl LayerAssignment {
    pub fn validate(self) -> Result<(), String> {
        layer_index(self.layer)?;
        if self.layer == DEFAULT_LAYER && self.layer_generation != 0 {
            return Err("The Default layer always uses generation 0.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct PhysicsSettings(PhysicsSettingsData);

impl<'de> Deserialize<'de> for PhysicsSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(PhysicsSettingsData::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PhysicsSettingsData {
    layer_names: [Option<String>; LAYER_COUNT],
    collision_masks: [u32; LAYER_COUNT],
    #[serde(skip_serializing_if = "no_layers_deleted")]
    layer_generations: [u32; LAYER_COUNT],
    /// Sorting Layers live with the collision layers they sit beside in
    /// Project Settings, so they share its file, Undo and the build.
    #[serde(skip_serializing_if = "SortingLayers::is_default")]
    sorting_layers: SortingLayers,
}

fn no_layers_deleted(generations: &[u32; LAYER_COUNT]) -> bool {
    *generations == [0; LAYER_COUNT]
}

impl Default for PhysicsSettingsData {
    fn default() -> Self {
        let mut layer_names = std::array::from_fn(|_| None);
        layer_names[usize::from(DEFAULT_LAYER)] = Some(DEFAULT_NAME.into());
        Self {
            layer_names,
            collision_masks: [u32::MAX; LAYER_COUNT],
            layer_generations: [0; LAYER_COUNT],
            sorting_layers: SortingLayers::default(),
        }
    }
}

impl TryFrom<PhysicsSettingsData> for PhysicsSettings {
    type Error = String;

    fn try_from(data: PhysicsSettingsData) -> Result<Self, Self::Error> {
        if data.layer_names[0].as_deref() != Some(DEFAULT_NAME) || data.layer_generations[0] != 0 {
            return Err("Layer 0 must be Default with generation 0.".into());
        }
        let mut names = BTreeSet::new();
        for name in data.layer_names.iter().flatten() {
            validate_name(name)?;
            if !names.insert(name.to_lowercase()) {
                return Err(format!("Duplicate collision layer name {name:?}."));
            }
        }
        let settings = Self(data);
        for first in 0..LAYER_COUNT as u8 {
            for second in 0..first {
                if settings.collides(first, second) != settings.collides(second, first) {
                    return Err(format!(
                        "Collision matrix is asymmetric at layers {first} and {second}."
                    ));
                }
            }
        }
        Ok(settings)
    }
}

impl PhysicsSettings {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn name(&self, layer: u8) -> Option<&str> {
        self.0.layer_names.get(usize::from(layer))?.as_deref()
    }

    pub fn layer_by_name(&self, name: &str) -> Option<u8> {
        self.0
            .layer_names
            .iter()
            .position(|slot| slot.as_deref() == Some(name))
            .map(|index| index as u8)
    }

    pub fn assignment(&self, layer: u8) -> Option<LayerAssignment> {
        self.name(layer)?;
        Some(LayerAssignment {
            layer,
            layer_generation: self.0.layer_generations[usize::from(layer)],
        })
    }

    pub fn effective_layer(&self, assignment: LayerAssignment) -> u8 {
        if self.assignment(assignment.layer) == Some(assignment) {
            assignment.layer
        } else {
            DEFAULT_LAYER
        }
    }

    pub fn mask(&self, layer: u8) -> u32 {
        self.0
            .collision_masks
            .get(usize::from(layer))
            .copied()
            .unwrap_or(0)
    }

    pub fn collides(&self, first: u8, second: u8) -> bool {
        second < LAYER_COUNT as u8 && self.mask(first) & (1 << second) != 0
    }

    pub fn set_collision(&mut self, first: u8, second: u8, enabled: bool) -> Result<(), String> {
        let first_index = layer_index(first)?;
        let second_index = layer_index(second)?;
        if enabled {
            self.0.collision_masks[first_index] |= 1 << second;
            self.0.collision_masks[second_index] |= 1 << first;
        } else {
            self.0.collision_masks[first_index] &= !(1 << second);
            self.0.collision_masks[second_index] &= !(1 << first);
        }
        Ok(())
    }

    pub fn sorting_layers(&self) -> &SortingLayers {
        &self.0.sorting_layers
    }

    pub fn set_sorting_layers(&mut self, layers: SortingLayers) {
        self.0.sorting_layers = layers;
    }

    pub fn layer_generations(&self) -> &[u32; LAYER_COUNT] {
        &self.0.layer_generations
    }

    pub fn set_layer_name(&mut self, layer: u8, name: Option<String>) -> Result<(), String> {
        let Some(name) = name else {
            return self.remove_layer(layer, 0);
        };
        let index = layer_index(layer)?;
        if layer == DEFAULT_LAYER {
            return Err("The Default layer cannot be renamed or deleted.".into());
        }
        validate_name(&name)?;
        let folded = name.to_lowercase();
        if self.0.layer_names.iter().enumerate().any(|(other, slot)| {
            other != index
                && slot
                    .as_ref()
                    .is_some_and(|existing| existing.to_lowercase() == folded)
        }) {
            return Err(format!("Duplicate collision layer name {name:?}."));
        }
        self.0.layer_names[index] = Some(name);
        Ok(())
    }

    /// Reclaim a slot above any generation previously used in the project,
    /// including generations that only survive in scenes saved before Undo.
    pub fn remove_layer(&mut self, layer: u8, generation_high_water: u32) -> Result<(), String> {
        let index = layer_index(layer)?;
        if layer == DEFAULT_LAYER {
            return Err("The Default layer cannot be renamed or deleted.".into());
        }
        if self.0.layer_names[index].is_none() {
            return Ok(());
        }
        self.0.layer_generations[index] = self.0.layer_generations[index]
            .max(generation_high_water)
            .checked_add(1)
            .ok_or("This collision layer has exhausted its generations.")?;
        self.0.layer_names[index] = None;
        // A new layer in this slot starts with the default interactions.
        self.0.collision_masks[index] = u32::MAX;
        for mask in &mut self.0.collision_masks {
            *mask |= 1 << layer;
        }
        Ok(())
    }
}

fn layer_index(layer: u8) -> Result<usize, String> {
    if usize::from(layer) < LAYER_COUNT {
        Ok(usize::from(layer))
    } else {
        Err(format!("Collision layer {layer} is outside 0–31."))
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name != name.trim() {
        return Err("Collision layer names must be trimmed and nonempty.".into());
    }
    crate::validate_name(Some(name)).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::component_scene::ObjectNode;
    use serde_json::{json, to_value};

    #[test]
    fn validates_matrix_and_slot_names_at_bit_31() {
        let mut settings = PhysicsSettings::default();
        assert_eq!(settings.name(0), Some("Default"));
        assert!(settings.name(31).is_none());
        assert!(settings.collides(31, 0));
        assert!(settings.collides(31, 31));
        assert!(settings.set_layer_name(0, None).is_err());
        assert!(settings.set_layer_name(31, Some("default".into())).is_err());
        assert!(settings.set_layer_name(31, Some(" ".into())).is_err());
        settings.set_layer_name(31, Some("Ground".into())).unwrap();
        settings.set_collision(31, 0, false).unwrap();
        settings.set_collision(31, 31, false).unwrap();
        assert_eq!(settings.mask(0), u32::MAX ^ (1 << 31));
        assert!(!settings.collides(31, 0));
        assert!(!settings.collides(31, 31));
        assert!(settings.set_collision(32, 0, false).is_err());

        let ground = settings.assignment(31).unwrap();
        settings.set_layer_name(31, Some("Rock".into())).unwrap();
        assert_eq!(settings.layer_by_name("Rock"), Some(31));
        assert_eq!(settings.assignment(31), Some(ground));
        assert!(!settings.collides(31, 0));
        let encoded = to_value(&settings).unwrap();
        assert_eq!(
            serde_json::from_value::<PhysicsSettings>(encoded.clone()).unwrap(),
            settings
        );
        let mut asymmetric = encoded.clone();
        asymmetric["collision_masks"][0] = json!(u32::MAX);
        assert!(serde_json::from_value::<PhysicsSettings>(asymmetric).is_err());
        let mut duplicate = encoded;
        duplicate["layer_names"][2] = json!("rock");
        assert!(serde_json::from_value::<PhysicsSettings>(duplicate).is_err());

        settings.set_layer_name(31, None).unwrap();
        assert_eq!(settings.effective_layer(ground), 0);
        settings.set_layer_name(31, Some("Pickup".into())).unwrap();
        assert_eq!(settings.effective_layer(ground), 0);
        assert_eq!(
            settings.effective_layer(settings.assignment(31).unwrap()),
            31
        );
        assert_eq!(settings.mask(31), u32::MAX);
        assert!(settings.collides(0, 31));
    }

    #[test]
    fn legacy_object_omits_default_layer_and_accepts_numeric_layer() {
        let base = json!({
            "id": "box", "name": "Box", "enabled": true, "parent": null,
            "transform": crate::Transform::default(), "components": [],
        });
        let legacy: ObjectNode = serde_json::from_value(base.clone()).unwrap();
        assert_eq!(legacy.layer_assignment(), LayerAssignment::default());
        assert_eq!(to_value(&legacy).unwrap(), base);

        let mut document = base;
        document["layer"] = json!(31);
        let assigned: ObjectNode = serde_json::from_value(document.clone()).unwrap();
        assert_eq!(assigned.layer, 31);
        assert_eq!(assigned.layer_generation, 0);
        assert_eq!(to_value(assigned).unwrap(), document);
        for invalid in [json!(32), json!(-1), json!("31"), json!(null)] {
            document["layer"] = invalid;
            assert!(serde_json::from_value::<ObjectNode>(document.clone()).is_err());
        }
    }
}
