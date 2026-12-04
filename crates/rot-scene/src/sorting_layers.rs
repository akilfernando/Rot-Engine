//! Project-wide Sorting Layers: named groups of 2D draw order. A Sprite,
//! Tilemap or Decal names a layer by its stable ID; layers draw in list
//! order, back to front, and Sorting Order orders draws inside a layer.
use serde::{de, Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

/// The layer every draw is on unless it names another. It cannot be
/// renamed or removed, but it can move.
pub const DEFAULT_SORTING_LAYER: u32 = 0;
pub const DEFAULT_SORTING_LAYER_NAME: &str = "Default";
/// Most layers in a project.
pub const MAX_SORTING_LAYERS: usize = 32;
/// Sort keys step this far per layer, so every Sorting Order of one layer
/// sorts before every order of the next.
const LAYER_STRIDE: i32 = 1 << 16;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SortingLayer {
    /// Stable: a rename keeps it, and a removed layer's ID is never reused.
    pub id: u32,
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SortingLayersData {
    /// In draw order, back first.
    layers: Vec<SortingLayer>,
    /// The ID the next new layer takes.
    next_id: u32,
}

/// Layers in draw order, back first. Always holds Default.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SortingLayers(SortingLayersData);

impl Default for SortingLayers {
    fn default() -> Self {
        Self(SortingLayersData {
            layers: vec![SortingLayer {
                id: DEFAULT_SORTING_LAYER,
                name: DEFAULT_SORTING_LAYER_NAME.into(),
            }],
            next_id: 1,
        })
    }
}

impl<'de> Deserialize<'de> for SortingLayers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let layers = Self(SortingLayersData::deserialize(deserializer)?);
        layers.validate().map_err(de::Error::custom)?;
        Ok(layers)
    }
}

impl SortingLayers {
    /// Only Default: every draw sorts by its Sorting Order alone.
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn layers(&self) -> &[SortingLayer] {
        &self.0.layers
    }

    /// This list replaced by `layers`, in draw order, checked. New IDs
    /// continue above every ID either has used.
    pub fn replaced(&self, layers: Vec<SortingLayer>) -> Result<Self, String> {
        let highest = layers.iter().map(|layer| layer.id).max().unwrap_or(0);
        let next = Self(SortingLayersData {
            next_id: self.0.next_id.max(highest.saturating_add(1)),
            layers,
        });
        next.validate()?;
        Ok(next)
    }

    /// A copy with a new layer named `name` in front of the others, and its ID.
    pub fn added(&self, name: &str) -> Result<(Self, u32), String> {
        let id = self.0.next_id;
        let mut layers = self.0.layers.clone();
        layers.push(SortingLayer {
            id,
            name: name.into(),
        });
        Ok((self.replaced(layers)?, id))
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.0.layers.len() > MAX_SORTING_LAYERS {
            return Err(format!(
                "A project has at most {MAX_SORTING_LAYERS} sorting layers."
            ));
        }
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for layer in &self.0.layers {
            if layer.id != DEFAULT_SORTING_LAYER && layer.id >= self.0.next_id {
                return Err(format!(
                    "Sorting layer ID {} is not below next_id.",
                    layer.id
                ));
            }
            if !ids.insert(layer.id) {
                return Err(format!("Sorting layer ID {} is used twice.", layer.id));
            }
            validate_name(&layer.name)?;
            if !names.insert(layer.name.to_lowercase()) {
                return Err(format!("Duplicate sorting layer name {:?}.", layer.name));
            }
            if layer.id == DEFAULT_SORTING_LAYER && layer.name != DEFAULT_SORTING_LAYER_NAME {
                return Err("Sorting layer 0 must be named Default.".into());
            }
        }
        if !ids.contains(&DEFAULT_SORTING_LAYER) {
            return Err("The Default sorting layer is missing.".into());
        }
        Ok(())
    }

    /// The layer with this ID, if the project still has it.
    pub fn get(&self, id: u32) -> Option<&SortingLayer> {
        self.0.layers.iter().find(|layer| layer.id == id)
    }

    pub fn by_name(&self, name: &str) -> Option<&SortingLayer> {
        self.0.layers.iter().find(|layer| layer.name == name)
    }

    /// The layer a draw on `id` is drawn in: its own, or Default when the
    /// project no longer has it.
    pub fn effective(&self, id: u32) -> &SortingLayer {
        self.get(id)
            .or_else(|| self.get(DEFAULT_SORTING_LAYER))
            .expect("validated layers hold Default")
    }

    /// The draw sort key: the layer's place relative to Default, then the
    /// Sorting Order. A draw on Default, or on a layer the project no
    /// longer has, keeps its Sorting Order as its key.
    pub fn sort_key(&self, id: u32, order: i32) -> i32 {
        if self.0.layers.len() == 1 {
            return order;
        }
        let place = |id| self.0.layers.iter().position(|layer| layer.id == id);
        let default = place(DEFAULT_SORTING_LAYER).unwrap_or(0) as i32;
        let layer = place(id).map_or(default, |index| index as i32);
        (layer - default) * LAYER_STRIDE + order
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name != name.trim() {
        return Err("Sorting layer names must be trimmed and nonempty.".into());
    }
    crate::validate_name(Some(name)).map_err(|error| error.to_string())
}

pub(crate) fn is_default_layer(id: &u32) -> bool {
    *id == DEFAULT_SORTING_LAYER
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layer(id: u32, name: &str) -> SortingLayer {
        SortingLayer {
            id,
            name: name.into(),
        }
    }

    #[test]
    fn layers_sort_before_orders_and_default_alone_changes_nothing() {
        let plain = SortingLayers::default();
        for order in [-32_768, -1, 0, 5, 32_767] {
            assert_eq!(plain.sort_key(0, order), order);
            // A layer the project does not have draws as Default.
            assert_eq!(plain.sort_key(9, order), order);
        }
        let (front, one) = plain.added("Front").unwrap();
        let (with_back, two) = front.added("Background").unwrap();
        assert_eq!((one, two), (1, 2));
        let layers = with_back
            .replaced(vec![
                layer(2, "Background"),
                layer(0, "Default"),
                layer(1, "Front"),
            ])
            .unwrap();
        // Default keeps its orders exactly, so a project that adds layers
        // does not move what it already has.
        assert_eq!(layers.sort_key(0, 7), 7);
        // The highest order on Background is still behind the lowest on
        // Default, and the lowest on Front is in front of the highest there.
        assert!(layers.sort_key(2, 32_767) < layers.sort_key(0, -32_768));
        assert!(layers.sort_key(1, -32_768) > layers.sort_key(0, 32_767));
        // A removed layer's draws join Default.
        assert_eq!(layers.sort_key(7, 3), 3);
        assert_eq!(layers.effective(7).name, "Default");
        // A removed layer's ID is not given to the next new one.
        let removed = layers.replaced(vec![layer(0, "Default")]).unwrap();
        assert_eq!(removed.added("Again").unwrap().1, 3);
        assert!(!removed.is_default());
    }

    #[test]
    fn the_list_is_checked_and_saved_compactly() {
        let encoded = serde_json::to_value(SortingLayers::default()).unwrap();
        assert_eq!(
            encoded,
            json!({"layers":[{"id":0,"name":"Default"}],"next_id":1})
        );
        let list = |layers| json!({"layers":layers,"next_id":5});
        for bad in [
            list(json!([])),
            list(json!([{"id":0,"name":"Base"}])),
            list(json!([{"id":0,"name":"Default"},{"id":0,"name":"Two"}])),
            list(json!([{"id":0,"name":"Default"},{"id":1,"name":"default"}])),
            list(json!([{"id":0,"name":"Default"},{"id":1,"name":" Back"}])),
            list(json!([{"id":0,"name":"Default","extra":1}])),
            list(json!([{"id":0,"name":"Default"},{"id":5,"name":"Back"}])),
        ] {
            assert!(
                serde_json::from_value::<SortingLayers>(bad.clone()).is_err(),
                "{bad}"
            );
        }
        let good = list(json!([{"id":3,"name":"Back"},{"id":0,"name":"Default"}]));
        let layers: SortingLayers = serde_json::from_value(good.clone()).unwrap();
        assert_eq!(serde_json::to_value(&layers).unwrap(), good);
        let many: Vec<_> = (0..=MAX_SORTING_LAYERS as u32)
            .map(|id| {
                let name = if id == 0 {
                    "Default".into()
                } else {
                    format!("L{id}")
                };
                SortingLayer { id, name }
            })
            .collect();
        assert!(SortingLayers::default().replaced(many).is_err());
    }
}
