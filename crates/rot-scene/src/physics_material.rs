//! Physics Material files: friction, bounciness and how each combines with
//! the other collider's value, saved in `Assets/<name>.physmat.json` and
//! shared by any Collider that names the file's asset ID.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::SceneError;

pub const PHYSICS_MATERIAL_EXTENSION: &str = rot_assets::PHYSICS_MATERIAL_EXTENSION;
pub const MAX_PHYSICS_MATERIAL_BYTES: usize = rot_assets::MAX_PHYSICS_MATERIAL_BYTES;

/// How a contact combines the two colliders' friction or bounciness. When
/// the two colliders ask for different rules, the later one in this list
/// wins: Average, then Minimum, then Multiply, then Maximum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineRule {
    #[default]
    Average,
    Minimum,
    Multiply,
    Maximum,
}

impl CombineRule {
    pub const ALL: [Self; 4] = [Self::Average, Self::Minimum, Self::Multiply, Self::Maximum];

    /// The name a file and MCP use.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Average => "average",
            Self::Minimum => "minimum",
            Self::Multiply => "multiply",
            Self::Maximum => "maximum",
        }
    }

    /// What a plain Collider uses for friction: the smaller value.
    pub const FRICTION_DEFAULT: Self = Self::Minimum;
    /// What a plain Collider uses for bounciness: the larger value.
    pub const BOUNCE_DEFAULT: Self = Self::Maximum;
}

/// One `.physmat.json` file. Left-out combine fields mean a plain
/// Collider's rules, so a new file behaves like one.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicsMaterial {
    #[serde(
        default = "crate::collider::default_collider_friction",
        deserialize_with = "crate::collider::deserialize_collider_coefficient"
    )]
    pub friction: f32,
    #[serde(
        default,
        deserialize_with = "crate::collider::deserialize_collider_coefficient"
    )]
    pub bounciness: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction_combine: Option<CombineRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce_combine: Option<CombineRule>,
}

impl Default for PhysicsMaterial {
    fn default() -> Self {
        Self {
            friction: crate::DEFAULT_COLLIDER_FRICTION,
            bounciness: 0.0,
            friction_combine: None,
            bounce_combine: None,
        }
    }
}

/// The friction, bounciness and rules a collider's contacts use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColliderSurface {
    pub friction: f32,
    pub bounciness: f32,
    pub friction_combine: CombineRule,
    pub bounce_combine: CombineRule,
}

impl ColliderSurface {
    /// A Collider without a material: its own values, minimum friction and
    /// maximum bounce.
    pub fn plain(friction: f32, bounciness: f32) -> Self {
        Self {
            friction,
            bounciness,
            friction_combine: CombineRule::FRICTION_DEFAULT,
            bounce_combine: CombineRule::BOUNCE_DEFAULT,
        }
    }
}

impl PhysicsMaterial {
    /// Read and check a Physics Material file.
    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        if bytes.len() > MAX_PHYSICS_MATERIAL_BYTES {
            return Err(SceneError::Invalid(format!(
                "Physics Material file is larger than {MAX_PHYSICS_MATERIAL_BYTES} bytes"
            )));
        }
        let material: Self = serde_json::from_slice(bytes).map_err(SceneError::Format)?;
        material.validate()?;
        Ok(material)
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        crate::collider::validate_collider_material(self.friction, self.bounciness)
    }

    /// The file text: pretty JSON ending in a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).expect("a Physics Material serializes");
        text.push('\n');
        text
    }

    pub fn surface(&self) -> ColliderSurface {
        ColliderSurface {
            friction: self.friction,
            bounciness: self.bounciness,
            friction_combine: self
                .friction_combine
                .unwrap_or(CombineRule::FRICTION_DEFAULT),
            bounce_combine: self.bounce_combine.unwrap_or(CombineRule::BOUNCE_DEFAULT),
        }
    }
}

/// What a Collider's contacts use: its material's values and rules when it
/// names one, else its own values. A named material that `materials` does
/// not hold is an error that names it.
pub fn collider_surface(
    friction: f32,
    bounciness: f32,
    material: Option<&str>,
    materials: &BTreeMap<String, PhysicsMaterial>,
) -> Result<ColliderSurface, String> {
    match material {
        None => Ok(ColliderSurface::plain(friction, bounciness)),
        Some(id) => materials
            .get(id)
            .map(PhysicsMaterial::surface)
            .ok_or_else(|| format!("Physics Material {id} is missing or could not be read")),
    }
}

/// Every Physics Material asset ID the Colliders in `objects` name.
pub fn physics_material_ids(
    objects: &[crate::component_scene::ObjectNode],
) -> std::collections::BTreeSet<&str> {
    objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            crate::component_scene::Component::Collider {
                material: Some(id), ..
            } => Some(id.as_str()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_file_behaves_like_a_plain_collider_and_round_trips() {
        let empty = PhysicsMaterial::read_json(b"{}").unwrap();
        assert_eq!(empty, PhysicsMaterial::default());
        assert_eq!(empty.surface(), ColliderSurface::plain(0.5, 0.0));
        assert_eq!(
            empty.to_json(),
            "{\n  \"friction\": 0.5,\n  \"bounciness\": 0.0\n}\n"
        );
        let bouncy = PhysicsMaterial {
            friction: 0.25,
            bounciness: 0.9,
            friction_combine: Some(CombineRule::Average),
            bounce_combine: Some(CombineRule::Maximum),
        };
        assert_eq!(
            PhysicsMaterial::read_json(bouncy.to_json().as_bytes()).unwrap(),
            bouncy
        );
        for bad in [
            &br#"{"friction": 1.5}"#[..],
            br#"{"bounce_combine": "sum"}"#,
            br#"{"grip": 1}"#,
        ] {
            assert!(PhysicsMaterial::read_json(bad).is_err());
        }
    }

    #[test]
    fn a_collider_uses_its_material_or_its_own_values_and_names_a_missing_file() {
        let materials = BTreeMap::from([(
            "physmat-ice".to_owned(),
            PhysicsMaterial {
                friction: 0.0,
                bounciness: 0.1,
                friction_combine: Some(CombineRule::Multiply),
                bounce_combine: None,
            },
        )]);
        assert_eq!(
            collider_surface(0.7, 0.2, None, &materials).unwrap(),
            ColliderSurface::plain(0.7, 0.2)
        );
        let ice = collider_surface(0.7, 0.2, Some("physmat-ice"), &materials).unwrap();
        assert_eq!(
            (ice.friction, ice.friction_combine, ice.bounce_combine),
            (0.0, CombineRule::Multiply, CombineRule::Maximum)
        );
        let error = collider_surface(0.7, 0.2, Some("physmat-gone"), &materials).unwrap_err();
        assert!(error.contains("physmat-gone"), "{error}");
        assert!(CombineRule::Maximum > CombineRule::Multiply);
        assert!(CombineRule::Multiply > CombineRule::Minimum);
        assert!(CombineRule::Minimum > CombineRule::Average);
    }
}
