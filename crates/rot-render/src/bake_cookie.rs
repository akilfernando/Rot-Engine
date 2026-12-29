//! Cookies in a lighting bake: a small copy of each picture, read where a
//! ray lands. The bounce it colours is soft, so 64 texels across are enough.
use crate::light_cookies;
use glam::Vec3;
use rot_assets::{Texture, TextureFormat};
use rot_scene::Light;
use std::sync::Arc;

/// The widest copy a bake reads.
const WIDEST: u32 = 64;

/// One light's picture and where it falls: the surface shader's `rot_cookie`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cookie {
    pub right: Vec3,
    pub up: Vec3,
    pub origin: Vec3,
    pub scale: f32,
    /// Fitted to a cone, against repeating over the ground.
    pub spot: bool,
    pub picture: Arc<Picture>,
}

#[derive(Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Linear colour times alpha, the top row first.
    pub texels: Vec<Vec3>,
}

impl Cookie {
    pub fn new(light: &Light, picture: Arc<Picture>) -> Option<Self> {
        let row = light_cookies::cookie_row(light)?;
        Some(Self {
            right: Vec3::from_slice(&row.position_range),
            up: Vec3::from_slice(&row.color_inv_range_sq),
            origin: Vec3::from_slice(&row.spot_axis_outer),
            scale: row.color_inv_range_sq[3],
            spot: !light.kind.is_directional(),
            picture,
        })
    }

    /// The share of the light that reaches `point` through the picture.
    pub fn at(&self, point: Vec3) -> Vec3 {
        let from_light = point - self.origin;
        let [mut u, mut v] = [from_light.dot(self.right), -from_light.dot(self.up)];
        if self.spot {
            let ahead = -from_light.dot(self.right.cross(self.up));
            let scale = self.scale * 0.5 / ahead.max(1e-4);
            u = (u * scale + 0.5).clamp(0.0, 1.0);
            v = (v * scale + 0.5).clamp(0.0, 1.0);
        } else {
            u = (u * self.scale + 0.5).rem_euclid(1.0);
            v = (v * self.scale + 0.5).rem_euclid(1.0);
        }
        self.picture.sample(u, v, !self.spot)
    }
}

impl Picture {
    /// The level of a colour texture that is at most `WIDEST` across.
    pub fn new(texture: &Texture) -> Option<Self> {
        if !light_cookies::usable(texture) {
            return None;
        }
        let mip = texture
            .mips
            .iter()
            .find(|mip| mip.width.max(mip.height) <= WIDEST)
            .or(texture.mips.last())?;
        let expanded = match texture.format {
            TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb => {
                Some(rot_assets::cooked_texture::expand_mip(texture.format, mip)?)
            }
            TextureFormat::Rgba8Srgb => None,
            _ => return None,
        };
        let bytes = expanded.as_deref().unwrap_or(&mip.bytes);
        let linear = |byte: u8| {
            let value = f32::from(byte) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let texels: Vec<Vec3> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, a]| {
                Vec3::new(linear(r), linear(g), linear(b)) * (f32::from(a) / 255.0)
            })
            .collect();
        let (width, height) = (mip.width as usize, mip.height as usize);
        (texels.len() == width * height).then_some(Self {
            width,
            height,
            texels,
        })
    }

    fn sample(&self, u: f32, v: f32, repeat: bool) -> Vec3 {
        let axis = |at: f32, size: usize| {
            let at = at * size as f32 - 0.5;
            let low = at.floor();
            let texel = |index: i64| {
                if repeat {
                    index.rem_euclid(size as i64) as usize
                } else {
                    index.clamp(0, size as i64 - 1) as usize
                }
            };
            (texel(low as i64), texel(low as i64 + 1), at - low)
        };
        let (left, right, across) = axis(u, self.width);
        let (top, bottom, down) = axis(v, self.height);
        let texel = |x: usize, y: usize| self.texels[y * self.width + x];
        texel(left, top)
            .lerp(texel(right, top), across)
            .lerp(texel(left, bottom).lerp(texel(right, bottom), across), down)
    }
}
