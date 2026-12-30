//! Cookies: the pictures Spots and the sun shine through.
//!
//! A cookie is one more row after the local lights (`light_shapes`) and one
//! page, 512 x 512 with its mips, of the array the shape tables are on, so
//! it takes no texture slot. Views share the pages. A view draws the first
//! `MAX_COOKIES` different pictures of its lights; a light past them, or
//! whose texture is not there, shines without a picture.
use super::{light_shapes::axes, lighting_gpu::LocalLightGpu};
use rot_assets::{Texture, TextureRole};
use rot_scene::{Light, LightKind, MAX_COOKIES};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
};

/// The widest half-angle a Spot's picture is fitted to; past it the
/// picture's edge goes on.
const WIDEST: f32 = 80.0;

/// The cookies of one view's lights.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Cookies {
    /// Each cookie's row and texture ID, in light order.
    rows: Vec<(usize, String)>,
    /// The pictures they draw, each once.
    pictures: Vec<Arc<Texture>>,
    /// Which picture each of `rows` draws.
    drawn: Vec<Option<usize>>,
}

impl Cookies {
    /// The cookies by row, and the pictures they draw.
    #[allow(clippy::type_complexity)]
    pub(super) fn parts(&self) -> ((&[(usize, String)], &[Option<usize>]), &[Arc<Texture>]) {
        ((&self.rows, &self.drawn), &self.pictures)
    }
}

/// A cookie's row, in the lanes `rot_cookie` reads.
pub(super) fn cookie_row(light: &Light) -> Option<LocalLightGpu> {
    let cookie = light.cookie.as_ref()?;
    let scale = match light.kind {
        LightKind::Spot { outer_degrees, .. } => {
            outer_degrees.min(WIDEST).to_radians().tan().recip()
        }
        LightKind::Directional { .. } => cookie.size.recip(),
        LightKind::Point { .. } | LightKind::Area { .. } => return None,
    };
    let [right, up, _] = axes(light.transform.rotation);
    Some(LocalLightGpu {
        position_range: right.extend(0.0).to_array(),
        color_inv_range_sq: up.extend(scale).to_array(),
        spot_axis_outer: glam::Vec3::from(light.transform.translation)
            .extend(0.0)
            .to_array(),
        params: [0.0; 3],
        excluded_layers: 0,
    })
}

/// Whether a texture can be a cookie: a colour picture.
pub(super) fn usable(texture: &Texture) -> bool {
    texture.role == TextureRole::BaseColor
}

impl Cookies {
    pub fn push(&mut self, row: usize, light: &Light) {
        if let Some(cookie) = &light.cookie {
            self.rows.push((row, cookie.texture.clone()));
        }
    }

    /// Find the pictures among the view's textures.
    pub fn resolve(&mut self, textures: &BTreeMap<String, Arc<Texture>>) {
        self.pictures.clear();
        let mut ids: Vec<&str> = Vec::new();
        let mut at: Vec<Option<usize>> = Vec::new();
        self.drawn.clear();
        for (_, id) in &self.rows {
            let slot = match ids.iter().position(|seen| seen == id) {
                Some(slot) => Some(slot),
                None if ids.len() < MAX_COOKIES => {
                    ids.push(id);
                    let picture = textures.get(id).filter(|texture| usable(texture));
                    at.push(picture.map(|picture| {
                        self.pictures.push(Arc::clone(picture));
                        self.pictures.len() - 1
                    }));
                    Some(ids.len() - 1)
                }
                None => None,
            };
            self.drawn.push(slot.and_then(|slot| at[slot]));
        }
    }

    pub fn pictures(&self) -> &[Arc<Texture>] {
        &self.pictures
    }

    /// Write each drawn picture's page on its row.
    pub fn place(&self, rows: &mut [LocalLightGpu], pages: &[u32]) {
        for ((row, _), drawn) in self.rows.iter().zip(&self.drawn) {
            if let Some(page) = drawn.and_then(|picture| pages.get(picture)) {
                rows[*row].position_range[3] = *page as f32;
            }
        }
    }
}

/// Which picture is on each cookie page.
#[derive(Default)]
pub(super) struct Shelf {
    /// The texture on each page and when a view last drew it.
    held: Vec<Option<(Weak<Texture>, u64)>>,
    clock: u64,
}

impl Shelf {
    /// How many pages are needed for `pictures`, when there are too few.
    pub fn grow(&mut self, pictures: usize) -> Option<usize> {
        (pictures > self.held.len()).then(|| {
            self.held = vec![None; pictures.next_power_of_two().min(MAX_COOKIES)];
            self.held.len()
        })
    }

    /// Put each picture on a page, keeping those already there: the pages,
    /// and the pictures to draw on theirs. A new one takes the place of the
    /// one unused the longest.
    pub fn place(&mut self, pictures: &[Arc<Texture>]) -> (Vec<u32>, Vec<usize>) {
        self.clock += 1;
        let clock = self.clock;
        let mut pages = vec![None; pictures.len()];
        for (page, held) in self.held.iter_mut().enumerate() {
            let Some((texture, used)) = held else {
                continue;
            };
            let found = pictures
                .iter()
                .position(|picture| std::ptr::eq(texture.as_ptr(), Arc::as_ptr(picture)));
            if let Some(found) = found {
                *used = clock;
                pages[found] = Some(page);
            }
        }
        let mut fresh = Vec::new();
        for (index, picture) in pictures.iter().enumerate() {
            if pages[index].is_some() {
                continue;
            }
            let (page, held) = self
                .held
                .iter_mut()
                .enumerate()
                .min_by_key(|(_, held)| held.as_ref().map_or(0, |(_, used)| *used))
                .expect("grown to hold every picture");
            *held = Some((Arc::downgrade(picture), clock));
            pages[index] = Some(page);
            fresh.push(index);
        }
        // The first page holds the tables.
        let pages = pages
            .into_iter()
            .map(|page| page.expect("placed above") as u32 + 1)
            .collect();
        (pages, fresh)
    }
}

/// The surface shader's lines that read a cookie, for `with_light_shapes`.
pub(super) const ANCHORS: [(&str, usize, &str); 3] = [
    (
        "    let uv_dy = dpdy(v.uv);\n",
        1,
        "    let uv_dy = dpdy(v.uv);\n\
         \x20   let world_dx = dpdx(v.world_position);\n\
         \x20   let world_dy = dpdy(v.world_position);\n",
    ),
    (
        "        // Shadow attenuates the entire Sun contribution, including specular.\n",
        1,
        "        if lighting.sun_excluded_layers.y > 0u {\n\
         \x20           direct *= rot_cookie(lighting.sun_excluded_layers.y - 1u, v.world_position, world_dx, world_dy, false);\n\
         \x20       }\n\
         \x20       // Shadow attenuates the entire Sun contribution, including specular.\n",
    ),
    (
        "            let shadow_vis = local_shadow_visibility(light, v.world_position, n);\n            result += light.color_inv_range_sq.rgb\n",
        1,
        "            let shadow_vis = local_shadow_visibility(light, v.world_position, n);\n\
         \x20           var through = vec3<f32>(1.0);\n\
         \x20           if light.params.z > 1.5 && attenuation > 0.0 {\n\
         \x20               through = rot_cookie(u32(light.params.z) - 2u, v.world_position, world_dx, world_dy, true);\n\
         \x20           }\n\
         \x20           result += light.color_inv_range_sq.rgb * through\n",
    ),
];

#[cfg(test)]
#[path = "light_cookies_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "light_cookies_probe.rs"]
mod probe;
