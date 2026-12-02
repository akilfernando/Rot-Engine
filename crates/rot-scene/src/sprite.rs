//! A flat, unlit picture in the world: the Sprite Renderer component.
use crate::{validate_id, AlphaMode, MaterialResponse, OpaqueMaterial, SceneError, TextureAddress};
use glam::{DMat4, DVec4};
use serde::{Deserialize, Serialize};

/// Draws a texture on a quad in the object's XY plane. Where the texture
/// is transparent the sprite is too; nearer sprites draw over farther ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteRenderer {
    /// Base Color texture asset, or none for a plain rectangle.
    pub texture: Option<String>,
    /// Multiplies the texture, alpha included.
    pub color: [f32; 4],
    /// Width and height in scene units, before the object's scale.
    pub size: [f32; 2],
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Default for SpriteRenderer {
    fn default() -> Self {
        Self {
            texture: None,
            color: [1.0; 4],
            size: [1.0; 2],
            flip_x: false,
            flip_y: false,
        }
    }
}

impl SpriteRenderer {
    /// Largest side of a sprite, in scene units.
    pub const MAX_SIZE: f32 = 10_000.0;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid =
            |field| SceneError::Invalid(format!("Sprite Renderer {id} has invalid {field}."));
        if let Some(texture) = &self.texture {
            validate_id(texture)?;
        }
        if !self.color.iter().all(|value| (0.0..=1.0).contains(value)) {
            return Err(invalid("color"));
        }
        if !self
            .size
            .iter()
            .all(|side| *side > 0.0 && *side <= Self::MAX_SIZE)
        {
            return Err(invalid("size"));
        }
        Ok(())
    }

    /// The ID its material takes in a draw plan.
    pub fn material_id(component_id: &str) -> String {
        format!("sprite.{component_id}")
    }

    /// Unlit, blended and seen from both sides. A flip mirrors the texture
    /// coordinates, which needs the texture to repeat.
    pub fn material(&self) -> OpaqueMaterial {
        let mirror = |flip: bool| if flip { -1.0 } else { 1.0 };
        OpaqueMaterial {
            tint: [self.color[0], self.color[1], self.color[2]],
            opacity: self.color[3],
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            base_color_texture: self.texture.clone(),
            uv_tiling: [mirror(self.flip_x), mirror(self.flip_y)],
            address: if self.flip_x || self.flip_y {
                TextureAddress::Repeat
            } else {
                TextureAddress::Clamp
            },
            response: MaterialResponse::Unlit,
            ..OpaqueMaterial::default()
        }
    }

    /// Takes the built-in Plane, 10 by 10 in XZ facing +Y, to this sprite's
    /// rectangle in XY facing +Z: the plane's X stays X and its Z becomes
    /// down, which puts the texture's top row on the sprite's top edge. The
    /// determinant is positive.
    pub fn plane_matrix(&self) -> DMat4 {
        let [width, height] = self.size.map(|side| f64::from(side) / 10.0);
        DMat4::from_cols(
            DVec4::new(width, 0.0, 0.0, 0.0),
            DVec4::new(0.0, 0.0, 1.0, 0.0),
            DVec4::new(0.0, -height, 0.0, 0.0),
            DVec4::W,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn a_sprite_round_trips_and_is_bounded() {
        let sprite = SpriteRenderer {
            texture: Some("hero".into()),
            color: [1.0, 0.5, 0.25, 0.8],
            size: [2.0, 3.0],
            flip_x: true,
            flip_y: false,
        };
        sprite.validate("s").unwrap();
        let wire = serde_json::to_value(&sprite).unwrap();
        assert_eq!(
            serde_json::from_value::<SpriteRenderer>(wire).unwrap(),
            sprite
        );
        let empty: SpriteRenderer = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, SpriteRenderer::default());
        empty.validate("s").unwrap();
        let reject = |field: &str, change: fn(&mut SpriteRenderer)| {
            let mut sprite = SpriteRenderer::default();
            change(&mut sprite);
            let error = sprite.validate("hero-sprite").unwrap_err().to_string();
            assert!(
                error.contains(&format!("hero-sprite has invalid {field}")),
                "{error}"
            );
        };
        reject("color", |s| s.color[3] = 1.5);
        reject("color", |s| s.color[0] = f32::NAN);
        reject("size", |s| s.size = [0.0, 1.0]);
        reject("size", |s| s.size = [1.0, -2.0]);
        reject("size", |s| s.size = [1.0, 10_001.0]);
        reject("size", |s| s.size = [f32::NAN, 1.0]);
        let bad = SpriteRenderer {
            texture: Some("bad id".into()),
            ..SpriteRenderer::default()
        };
        assert!(bad.validate("s").is_err());
    }

    #[test]
    fn its_material_is_unlit_blended_and_mirrors_for_a_flip() {
        let plain = SpriteRenderer {
            texture: Some("hero".into()),
            color: [0.2, 0.4, 0.6, 0.5],
            ..SpriteRenderer::default()
        };
        let material = plain.material();
        assert_eq!(material.response, MaterialResponse::Unlit);
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert!(material.double_sided);
        assert_eq!((material.tint, material.opacity), ([0.2, 0.4, 0.6], 0.5));
        assert_eq!(material.base_color_texture.as_deref(), Some("hero"));
        assert_eq!(material.uv_tiling, [1.0, 1.0]);
        assert_eq!(material.address, TextureAddress::Clamp);
        let flipped = SpriteRenderer {
            flip_x: true,
            ..plain.clone()
        }
        .material();
        assert_eq!(flipped.uv_tiling, [-1.0, 1.0]);
        assert_eq!(flipped.address, TextureAddress::Repeat);
        let both = SpriteRenderer {
            flip_x: true,
            flip_y: true,
            ..plain
        }
        .material();
        assert_eq!(both.uv_tiling, [-1.0, -1.0]);
        assert_eq!(
            SpriteRenderer::material_id("hero-sprite"),
            "sprite.hero-sprite"
        );
    }

    #[test]
    fn the_plane_becomes_the_sprites_rectangle_in_xy() {
        let sprite = SpriteRenderer {
            size: [2.0, 3.0],
            ..SpriteRenderer::default()
        };
        let matrix = sprite.plane_matrix();
        // The plane's far-left corner is the sprite's top left, and its
        // upward normal becomes the sprite's +Z face.
        let top_left = matrix.transform_point3(DVec3::new(-5.0, 0.0, -5.0));
        let bottom_right = matrix.transform_point3(DVec3::new(5.0, 0.0, 5.0));
        assert_eq!(matrix.transform_vector3(DVec3::Y), DVec3::Z);
        assert!(
            (top_left - DVec3::new(-1.0, 1.5, 0.0)).length() < 1e-12,
            "{top_left}"
        );
        assert!(
            (bottom_right - DVec3::new(1.0, -1.5, 0.0)).length() < 1e-12,
            "{bottom_right}"
        );
        assert!(matrix.determinant() > 0.0, "the renderer needs it positive");
    }
}
