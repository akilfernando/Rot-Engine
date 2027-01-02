//! Small, deterministic studio previews. All pixel work runs on the thumbnail worker.
use eframe::egui;
use glam::{EulerRot, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use rot_assets::{Mesh, ModelNode, Texture, TextureFormat, TextureRole};
use rot_scene::{AlphaMode, MaterialResponse, OpaqueMaterial, TextureAddress, TextureFilter};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use super::{ModelPreview, Work, WorkSource};

const MAX_TRIANGLES: usize = 12_288;
const MAX_SCREEN_SAMPLES: usize = 4_000_000;
const MATERIAL_MIP_EDGE: u32 = 64;
const KEY_LIGHT: Vec3 = Vec3::new(-0.46, 0.58, 0.67);
const FILL_LIGHT: Vec3 = Vec3::new(0.85, 0.25, 0.45);
const HALF_VECTOR: Vec3 = Vec3::new(-0.2517, 0.3173, 0.9141);
const TEXTURE_ROLES: [TextureRole; 6] = [
    TextureRole::BaseColor,
    TextureRole::Roughness,
    TextureRole::Metallic,
    TextureRole::Emissive,
    TextureRole::Occlusion,
    TextureRole::Normal,
];

pub(super) fn material_textures(
    material: &OpaqueMaterial,
) -> impl Iterator<Item = (TextureRole, &str)> {
    let unlit = material.response == MaterialResponse::Unlit;
    TEXTURE_ROLES
        .into_iter()
        .zip([
            material.base_color_texture.as_deref(),
            material.roughness_texture.as_deref(),
            material.metallic_texture.as_deref(),
            material.emissive_texture.as_deref(),
            material.occlusion_texture.as_deref(),
            material.normal_texture.as_deref(),
        ])
        .filter_map(|(role, id)| Some((role, id?)))
        .filter(move |(role, _)| !unlit || *role == TextureRole::BaseColor)
        .filter(|(role, _)| *role != TextureRole::Roughness || !material.response.is_legacy())
}

pub(super) fn render(work: Work, canceled: impl Fn() -> bool) -> Option<egui::ColorImage> {
    let edge = work.key.edge as usize;
    let mut parts = Vec::new();
    let default_material = OpaqueMaterial::default();
    let resolved_textures: BTreeMap<_, _> = work
        .textures
        .iter()
        .filter_map(|(id, texture)| Some((id.as_str(), texture.upgrade()?)))
        .collect();
    match &work.source {
        WorkSource::Texture(texture) => return texture_image(texture.upgrade()?.as_ref(), edge),
        WorkSource::Mesh(mesh) => {
            let mesh = mesh.upgrade()?;
            let grid = (mesh.terrain).then(|| rot_scene::height_grid(&mesh));
            let mesh = match grid.flatten() {
                Some(grid) => Arc::new(coarse_ground(&mesh, &grid)),
                None => mesh,
            };
            parts.push(Part::new(mesh, &default_material));
        }
        WorkSource::Material(material) => parts.push(Part::new(
            Arc::clone(rot_scene::builtin_mesh(rot_scene::Primitive::Sphere)),
            material,
        )),
        WorkSource::Model(model, meshes) => {
            let (worlds, skins) = model_pose(model);
            for (path, node) in &model.nodes {
                if canceled() {
                    return None;
                }
                let Some(mesh) = node
                    .mesh_id
                    .as_deref()
                    .and_then(|id| meshes.get(id))
                    .and_then(std::sync::Weak::upgrade)
                else {
                    continue;
                };
                let Some(&world) = worlds.get(path.as_str()) else {
                    continue;
                };
                let material = node
                    .material
                    .as_deref()
                    .and_then(|name| model.materials.get(name))
                    .unwrap_or(&default_material);
                let mut part = Part::new(mesh, material);
                part.world = world;
                part.normal = world.inverse().transpose();
                part.skin = node
                    .skin
                    .and_then(|index| skins.get(index))
                    .filter(|joints| !joints.is_empty())
                    .map(Vec::as_slice);
                parts.push(part);
            }
            return draw(&parts, &resolved_textures, edge, canceled);
        }
    }
    draw(&parts, &resolved_textures, edge, canceled)
}

/// A terrain with few enough squares to draw them all. Its vertex colors are
/// left out: they say which layer shows, not what color it has.
fn coarse_ground(mesh: &Mesh, grid: &rot_scene::HeightGrid) -> Mesh {
    const SQUARES: usize = 64;
    let [columns, rows] = grid.samples();
    let holes = grid.holes();
    let stops = |samples: usize| {
        let last = samples - 1;
        let step = last.div_ceil(SQUARES);
        (0..last).step_by(step).chain([last]).collect::<Vec<_>>()
    };
    let (across, down) = (stops(columns), stops(rows));
    let samples = (down.iter()).flat_map(|row| across.iter().map(move |at| row * columns + at));
    let vertices = samples.map(|at| mesh.vertices[at].clone()).collect();
    let mut indices = Vec::new();
    for (row, z) in down.windows(2).enumerate() {
        for (column, x) in across.windows(2).enumerate() {
            let solid = holes.is_empty()
                || (z[0]..z[1]).any(|z| (x[0]..x[1]).any(|x| !holes[z * (columns - 1) + x]));
            if solid {
                let here = (row * across.len() + column) as u32;
                let south = here + across.len() as u32;
                indices.extend([here, south, here + 1, here + 1, south, south + 1]);
            }
        }
    }
    Mesh {
        vertices,
        indices,
        texcoords: None,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    }
}

fn model_pose(model: &ModelPreview) -> (BTreeMap<&str, Mat4>, Vec<Vec<Mat4>>) {
    fn world<'a>(
        path: &'a str,
        nodes: &'a BTreeMap<String, ModelNode>,
        worlds: &mut BTreeMap<&'a str, Mat4>,
        depth: usize,
    ) -> Option<Mat4> {
        if let Some(&matrix) = worlds.get(path) {
            return Some(matrix);
        }
        if depth > 64 {
            return None;
        }
        let node = nodes.get(path)?;
        let [x, y, z] = node.rotation;
        let local = Mat4::from_scale_rotation_translation(
            node.scale.into(),
            Quat::from_euler(EulerRot::ZYX, z, y, x),
            node.translation.into(),
        );
        let matrix = match node.parent.as_deref() {
            Some(parent) => world(parent, nodes, worlds, depth + 1)? * local,
            None => local,
        };
        worlds.insert(path, matrix);
        Some(matrix)
    }

    let mut worlds = BTreeMap::new();
    for path in model.nodes.keys() {
        world(path, &model.nodes, &mut worlds, 0);
    }
    let skins = model
        .skins
        .iter()
        .map(|skin| {
            skin.joints
                .iter()
                .zip(&skin.inverse_bind_matrices)
                .map(|(id, bind)| Some(*worlds.get(id.as_str())? * Mat4::from_cols_array(bind)))
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default()
        })
        .collect();
    (worlds, skins)
}

struct Part<'a> {
    mesh: Arc<Mesh>,
    material: &'a OpaqueMaterial,
    world: Mat4,
    normal: Mat4,
    skin: Option<&'a [Mat4]>,
}

impl<'a> Part<'a> {
    fn new(mesh: Arc<Mesh>, material: &'a OpaqueMaterial) -> Self {
        Self {
            mesh,
            material,
            world: Mat4::IDENTITY,
            normal: Mat4::IDENTITY,
            skin: None,
        }
    }

    fn vertex(&self, index: u32, view: Mat4) -> Option<Vertex> {
        let index = index as usize;
        let vertex = self.mesh.vertices.get(index)?;
        let position = Vec3::from(vertex.position);
        let normal = Vec3::from(vertex.normal);
        let (world, normal) = if let Some((skin, weights, joints)) = self
            .skin
            .zip(self.mesh.skin_weights.as_ref())
            .zip(self.mesh.skin_joints.as_ref())
            .and_then(|((skin, weights), joints)| {
                Some((skin, *weights.get(index)?, *joints.get(index)?))
            }) {
            let mut transform = Mat4::ZERO;
            for (weight, joint) in weights.into_iter().zip(joints) {
                if weight > 0.0 {
                    transform += *skin.get(joint as usize)? * weight;
                }
            }
            let (a, b, c) = (
                transform.x_axis.truncate(),
                transform.y_axis.truncate(),
                transform.z_axis.truncate(),
            );
            let cofactor = Mat3::from_cols(b.cross(c), c.cross(a), a.cross(b));
            let orientation = a.dot(cofactor.x_axis).signum();
            (transform, cofactor * normal * orientation)
        } else {
            (self.world, self.normal.transform_vector3(normal))
        };
        let position = view.transform_point3(world.transform_point3(position));
        position.is_finite().then(|| Vertex {
            position,
            normal: view.transform_vector3(normal).normalize_or_zero(),
            tangent: self
                .mesh
                .tangents
                .as_ref()
                .and_then(|tangents| tangents.get(index))
                .map_or(Vec4::ZERO, |&[x, y, z, sign]| {
                    view.transform_vector3(world.transform_vector3(Vec3::new(x, y, z)))
                        .normalize_or_zero()
                        .extend(sign)
                }),
            color: self
                .mesh
                .colors
                .as_ref()
                .and_then(|colors| colors.get(index))
                .map_or(Vec4::ONE, |color| {
                    Vec4::from_array(color.map(f32::from)) / f32::from(u16::MAX)
                }),
            uv: self
                .mesh
                .texcoords
                .as_ref()
                .and_then(|uv| uv.get(index))
                .map_or(Vec2::ZERO, |&[u, v]| Vec2::new(u, 1.0 - v)),
        })
    }
}

#[derive(Clone, Copy)]
struct Vertex {
    position: Vec3,
    normal: Vec3,
    tangent: Vec4,
    uv: Vec2,
    color: Vec4,
}

fn draw(
    parts: &[Part<'_>],
    textures: &BTreeMap<&str, Arc<Texture>>,
    edge: usize,
    canceled: impl Fn() -> bool,
) -> Option<egui::ColorImage> {
    let view = Mat4::look_at_rh(Vec3::new(3.2, 2.1, 4.4), Vec3::ZERO, Vec3::Y);
    let count: usize = parts.iter().map(|part| part.mesh.indices.len() / 3).sum();
    let stride = count
        .div_ceil(MAX_TRIANGLES.saturating_sub(parts.len()).max(1))
        .max(1);
    let mut triangles = Vec::with_capacity(count.min(MAX_TRIANGLES));
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for (part_index, part) in parts.iter().enumerate() {
        for (index, ids) in part
            .mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .step_by(stride)
            .enumerate()
        {
            if index % 64 == 0 && canceled() {
                return None;
            }
            let [Some(a), Some(b), Some(c)] = std::array::from_fn(|i| part.vertex(ids[i], view))
            else {
                continue;
            };
            for vertex in [a, b, c] {
                let point = vertex.position.truncate();
                min = min.min(point);
                max = max.max(point);
            }
            triangles.push((part_index, [a, b, c]));
        }
    }
    let span = (max - min).max_element();
    if !span.is_finite() || span <= 1e-10 {
        return None;
    }
    let mut target = Target {
        edge,
        pixels: vec![egui::Color32::TRANSPARENT; edge * edge],
        depth: vec![f32::NEG_INFINITY; edge * edge],
        samples: MAX_SCREEN_SAMPLES,
    };
    let center = min * 0.5 + max * 0.5;
    let scale = 0.84 * edge as f32 / span;
    let mut current = usize::MAX;
    let mut maps = std::array::from_fn(|_| None);
    for (index, (part, vertices)) in triangles.into_iter().enumerate() {
        if target.samples == 0 || index % 32 == 0 && canceled() {
            break;
        }
        let material = parts[part].material;
        if current != part {
            current = part;
            maps = material_maps(material, textures);
        }
        let project = |vertex: Vertex| {
            let xy = (vertex.position.truncate() - center) * scale * Vec2::new(1.0, -1.0);
            xy + Vec2::splat(edge as f32 * 0.5)
        };
        target.triangle(vertices, vertices.map(project), material, &maps, &canceled);
    }
    (!canceled() && target.pixels.iter().any(|pixel| pixel.a() != 0))
        .then(|| egui::ColorImage::new([edge, edge], target.pixels))
}

type MaterialMaps<'a> = [Option<Pixels<'a>>; TEXTURE_ROLES.len()];

fn material_maps<'a>(
    material: &OpaqueMaterial,
    textures: &'a BTreeMap<&str, Arc<Texture>>,
) -> MaterialMaps<'a> {
    let mut maps = std::array::from_fn(|_| None);
    for (role, id) in material_textures(material) {
        if let Some(texture) = textures.get(id).filter(|texture| texture.role == role) {
            let index = TEXTURE_ROLES.iter().position(|item| *item == role).unwrap();
            maps[index] = Pixels::from_texture(texture, MATERIAL_MIP_EDGE);
        }
    }
    maps
}

struct Target {
    edge: usize,
    pixels: Vec<egui::Color32>,
    depth: Vec<f32>,
    samples: usize,
}

impl Target {
    fn triangle(
        &mut self,
        [a, b, c]: [Vertex; 3],
        [p, q, r]: [Vec2; 3],
        material: &OpaqueMaterial,
        maps: &MaterialMaps<'_>,
        canceled: &impl Fn() -> bool,
    ) {
        let area = (q - p).perp_dot(r - p);
        if !area.is_finite() || area.abs() < 1e-5 {
            return;
        }
        let min = p.min(q).min(r).floor().max(Vec2::ZERO);
        let max = p.max(q).max(r).ceil().min(Vec2::splat(self.edge as f32));
        let width = (max.x as usize).saturating_sub(min.x as usize);
        let face_normal = (b.position - a.position)
            .cross(c.position - a.position)
            .normalize_or_zero();
        for y in min.y as usize..max.y as usize {
            if y % 16 == 0 && canceled() {
                return;
            }
            if self.samples < width {
                self.samples = 0;
                return;
            }
            self.samples -= width;
            for x in min.x as usize..max.x as usize {
                let point = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let wb = (point - p).perp_dot(r - p) / area;
                let wc = (q - p).perp_dot(point - p) / area;
                let wa = 1.0 - wb - wc;
                if wa.min(wb).min(wc) < -1e-5 {
                    continue;
                }
                let index = y * self.edge + x;
                let depth = a.position.z * wa + b.position.z * wb + c.position.z * wc;
                if depth <= self.depth[index] {
                    continue;
                }
                let normal = (a.normal * wa + b.normal * wb + c.normal * wc)
                    .try_normalize()
                    .unwrap_or(face_normal);
                let uv = a.uv * wa + b.uv * wb + c.uv * wc;
                let tangent = if maps[5].is_some() {
                    a.tangent * wa + b.tangent * wb + c.tangent * wc
                } else {
                    Vec4::ZERO
                };
                let color = a.color * wa + b.color * wb + c.color * wc;
                if let Some(pixel) = shade(material, maps, uv, normal, tangent, color) {
                    self.depth[index] = depth;
                    self.pixels[index] = pixel;
                }
            }
        }
    }
}

fn shade(
    material: &OpaqueMaterial,
    maps: &MaterialMaps<'_>,
    uv: Vec2,
    mut normal: Vec3,
    tangent: Vec4,
    vertex_color: Vec4,
) -> Option<egui::Color32> {
    let uv = uv * Vec2::from(material.uv_tiling) + Vec2::from(material.uv_offset);
    let sample = |index: usize, fallback: Vec4| {
        maps[index]
            .as_ref()
            .map_or(fallback, |map| map.sample(uv, material))
    };
    let base = sample(0, Vec4::ONE) * vertex_color;
    let alpha = match material.alpha_mode {
        AlphaMode::Opaque => 1.0,
        AlphaMode::Mask => {
            if base.w * material.opacity < material.alpha_cutoff {
                return None;
            }
            1.0
        }
        AlphaMode::Blend => base.w * material.opacity,
    };
    if alpha <= 0.0 {
        return None;
    }
    let color = Vec3::from(material.tint) * base.truncate();
    if material.response == MaterialResponse::Unlit {
        return Some(preview_color(color, alpha));
    }
    // The coat keeps the mesh's own normal.
    let coat_normal = if normal.z < 0.0 { -normal } else { normal };
    if let Some(map) = maps[5].as_ref() {
        let t = tangent.truncate();
        if let Some(t) = (t - normal * t.dot(normal)).try_normalize() {
            let raw = map.sample(uv, material).truncate() * 2.0 - Vec3::ONE;
            let bitangent = normal.cross(t) * tangent.w.signum();
            normal = (material.normal_scale * (t * raw.x + bitangent * raw.y) + normal * raw.z)
                .try_normalize()
                .unwrap_or(normal);
        }
    }
    // Flip the back-facing normal for a clean double-sided studio view.
    let normal = if normal.z < 0.0 { -normal } else { normal };
    let metallic = (material.metallic * sample(2, Vec4::ONE).x).clamp(0.0, 1.0);
    let roughness =
        (material.response.roughness().unwrap_or(0.78) * sample(1, Vec4::ONE).x).clamp(0.08, 1.0);
    let occlusion = 1.0 + (sample(4, Vec4::ONE).x - 1.0) * material.occlusion_strength;
    let diffuse = 0.29 * occlusion
        + 0.59 * normal.dot(KEY_LIGHT).max(0.0)
        + 0.17 * normal.dot(FILL_LIGHT).max(0.0);
    let specular = normal
        .dot(HALF_VECTOR)
        .max(0.0)
        .powf(4.0 + 60.0 * (1.0 - roughness));
    let emission = sample(3, Vec4::ONE).truncate()
        * Vec3::from(material.emission_color)
        * material.emission_intensity;
    let rgb = color * diffuse * (1.0 - 0.5 * metallic)
        + Vec3::splat(0.14).lerp(color * 0.68, metallic) * specular
        + emission;
    let rgb = coated(rgb, coat_normal, material);
    Some(preview_color(rgb, alpha))
}

/// The clear coat over a lit colour, by its strength alone: its maps and
/// the height map show in the scene and the material preview.
fn coated(rgb: Vec3, normal: Vec3, material: &OpaqueMaterial) -> Vec3 {
    if !material.has_coat() || material.response.is_legacy() {
        return rgb;
    }
    let reflected = material.coat * (0.04 + 0.96 * (1.0 - normal.z).clamp(0.0, 1.0).powi(5));
    let highlight = normal
        .dot(HALF_VECTOR)
        .max(0.0)
        .powf(4.0 + 60.0 * (1.0 - material.coat_roughness.clamp(0.08, 1.0)));
    rgb * (1.0 - reflected) + Vec3::splat(0.3 * reflected + 0.4 * material.coat * highlight)
}

fn preview_color(rgb: Vec3, alpha: f32) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        egui::ecolor::gamma_u8_from_linear_f32(rgb.x.clamp(0.0, 1.0)),
        egui::ecolor::gamma_u8_from_linear_f32(rgb.y.clamp(0.0, 1.0)),
        egui::ecolor::gamma_u8_from_linear_f32(rgb.z.clamp(0.0, 1.0)),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// One mip of a texture, read on the CPU as the GPU samples it.
pub(in crate::scene_editor) struct Pixels<'a> {
    size: [usize; 2],
    bytes: Cow<'a, [u8]>,
    channels: usize,
    linear: Option<&'static [f32; 256]>,
}

impl<'a> Pixels<'a> {
    /// The largest mip no wider or taller than `edge`.
    pub(in crate::scene_editor) fn from_texture(texture: &'a Texture, edge: u32) -> Option<Self> {
        let mip = texture
            .mips
            .iter()
            .find(|mip| mip.width.max(mip.height) <= edge)?;
        let format = texture.format;
        let (bytes, channels) = match format {
            TextureFormat::Rgba8Srgb
            | TextureFormat::Bc1Srgb
            | TextureFormat::Bc3Srgb
            | TextureFormat::Rgba16Float => (rot_assets::display_rgba8(format, mip)?, 4),
            TextureFormat::Rgba8Unorm => (Cow::Borrowed(mip.bytes.as_slice()), 4),
            TextureFormat::R8Unorm => (Cow::Borrowed(mip.bytes.as_slice()), 1),
            TextureFormat::Bc4Unorm | TextureFormat::Bc5Unorm => (
                Cow::Owned(rot_assets::cooked_texture::expand_mip(format, mip)?),
                rot_assets::cooked_texture::expanded_channels(format)?,
            ),
        };
        let size = [mip.width as usize, mip.height as usize];
        static LINEAR: OnceLock<[f32; 256]> = OnceLock::new();
        (size[0] > 0 && size[1] > 0 && bytes.len() == size[0] * size[1] * channels).then(|| Self {
            size,
            bytes,
            channels,
            linear: texture.role.is_srgb().then(|| {
                LINEAR.get_or_init(|| {
                    std::array::from_fn(|i| egui::ecolor::linear_f32_from_gamma_u8(i as u8))
                })
            }),
        })
    }

    fn rgba(&self, index: usize) -> [u8; 4] {
        let pos = index * self.channels;
        let rgb = &self.bytes[pos..pos + self.channels];
        match rgb {
            [r] => [*r, *r, *r, 255],
            [r, g] => {
                let xy = Vec2::new(*r as f32, *g as f32) * (2.0 / 255.0) - Vec2::ONE;
                let z = (1.0 - xy.length_squared()).max(0.0).sqrt();
                [*r, *g, (127.5 + 127.5 * z).round() as u8, 255]
            }
            [r, g, b, a] => [*r, *g, *b, *a],
            _ => unreachable!(),
        }
    }

    fn sample(&self, uv: Vec2, material: &OpaqueMaterial) -> Vec4 {
        self.sample_with(uv, material.address, material.filter)
    }

    /// Linear RGBA at `uv` with the material's wrap and filter.
    pub(in crate::scene_editor) fn sample_with(
        &self,
        uv: Vec2,
        address: TextureAddress,
        filter: TextureFilter,
    ) -> Vec4 {
        let [width, height] = self.size.map(|size| size as i32);
        let uv = match address {
            TextureAddress::Clamp => uv.clamp(Vec2::ZERO, Vec2::ONE),
            TextureAddress::Repeat => uv - uv.floor(),
        };
        let position = uv * Vec2::new(width as f32, height as f32);
        let texel = |x: i32, y: i32| {
            let wrap = |point: i32, size: i32| match address {
                TextureAddress::Clamp => point.clamp(0, size - 1),
                TextureAddress::Repeat => point.rem_euclid(size),
            };
            let [r, g, b, a] = self.rgba((wrap(y, height) * width + wrap(x, width)) as usize);
            let convert = |value| match self.linear {
                Some(linear) => linear[value as usize],
                None => f32::from(value) / 255.0,
            };
            Vec4::new(convert(r), convert(g), convert(b), f32::from(a) / 255.0)
        };
        if self.size == [1, 1] {
            return texel(0, 0);
        }
        if filter == TextureFilter::Nearest {
            return texel(position.x as i32, position.y as i32);
        }
        let position = position - Vec2::splat(0.5);
        let origin = position.floor();
        let fraction = position - origin;
        let (x, y) = (origin.x as i32, origin.y as i32);
        texel(x, y).lerp(texel(x + 1, y), fraction.x).lerp(
            texel(x, y + 1).lerp(texel(x + 1, y + 1), fraction.x),
            fraction.y,
        )
    }
}

fn texture_image(texture: &Texture, edge: usize) -> Option<egui::ColorImage> {
    let pixels = Pixels::from_texture(texture, edge as u32)?;
    let rgba: Vec<_> = (0..pixels.size[0] * pixels.size[1])
        .flat_map(|index| pixels.rgba(index))
        .collect();
    Some(egui::ColorImage::from_rgba_unmultiplied(pixels.size, &rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlit_preview_matches_base_color_at_two_sphere_normals() {
        let material = OpaqueMaterial {
            response: MaterialResponse::Unlit,
            tint: [1.0, 0.5, 0.25],
            emission_color: [0.5, 0.25, 1.0],
            base_color_texture: Some("base".into()),
            emissive_texture: Some("emission".into()),
            roughness_texture: Some("roughness".into()),
            alpha_mode: AlphaMode::Blend,
            ..Default::default()
        };
        let base = Pixels {
            size: [1, 1],
            bytes: Cow::Borrowed(&[128, 128, 128, 160]),
            channels: 4,
            linear: None,
        };
        let maps = [Some(base), None, None, None, None, None];
        let expected = egui::Color32::from_rgba_unmultiplied(188, 137, 99, 160);
        for normal in [Vec3::Z, Vec3::new(-0.8, 0.0, 0.6)] {
            assert_eq!(
                shade(
                    &material,
                    &maps,
                    Vec2::splat(0.5),
                    normal,
                    Vec4::X,
                    Vec4::ONE
                ),
                Some(expected)
            );
        }
        assert_eq!(
            material_textures(&material).collect::<Vec<_>>(),
            [(TextureRole::BaseColor, "base")]
        );
    }
}
