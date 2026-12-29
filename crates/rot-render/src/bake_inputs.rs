//! What a lighting bake reads from a scene frame, the hash that tells when
//! it is out of date, and the texture it writes.
use crate::bake_cookie::{Cookie, Picture};
use crate::bake_lighting::{
    self, AreaLight, Cancelled, Input, Light, Response, Sky, Spot, Surface,
};
use crate::lightmap_layout::{self, Layout};
use glam::{Mat3, Mat4, Vec3};
use rot_assets::{Mesh, Texture, TextureFormat};
use rot_scene::{
    BakedLightmap, BakedRenderer, CastShadows, LightKind, Lighting, MaterialResponse, Object,
    SceneDrawFrame,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicBool, AtomicUsize},
        Arc,
    },
};

#[cfg(test)]
#[path = "bake_inputs_tests.rs"]
mod tests;

/// Widest row of the baked texture.
pub const TEXTURE_WIDTH: usize = 4096;

/// Short content digests of meshes, kept while their meshes are alive.
#[derive(Default)]
pub struct MeshDigests(HashMap<usize, (Option<Arc<Mesh>>, Arc<str>)>);

impl MeshDigests {
    fn get(&mut self, mesh: &MeshRef<'_>) -> Arc<str> {
        if let MeshRef::Posed(mesh) = mesh {
            return mesh_digest(mesh).into();
        }
        let key = mesh.as_ref() as *const Mesh as usize;
        if let Some((_, digest)) = self.0.get(&key) {
            return Arc::clone(digest);
        }
        let digest: Arc<str> = Arc::from(mesh_digest(mesh.as_ref()));
        let keep = match mesh {
            MeshRef::Shared(mesh) => Some(Arc::clone(mesh)),
            MeshRef::Static(_) | MeshRef::Posed(_) => None,
        };
        self.0.insert(key, (keep, Arc::clone(&digest)));
        digest
    }

    /// Forget meshes nothing else holds.
    pub fn trim(&mut self) {
        self.0
            .retain(|_, (mesh, _)| mesh.as_ref().is_none_or(|mesh| Arc::strong_count(mesh) > 1));
    }
}

#[derive(Clone)]
enum MeshRef<'a> {
    Shared(&'a Arc<Mesh>),
    Static(&'static Mesh),
    /// A copy with the renderer's blend shapes played.
    Posed(Arc<Mesh>),
}

impl MeshRef<'_> {
    fn as_ref(&self) -> &Mesh {
        match self {
            Self::Shared(mesh) => mesh,
            Self::Static(mesh) => mesh,
            Self::Posed(mesh) => mesh,
        }
    }
}

/// Sixteen hex digits of SHA-256 over a mesh's vertices, indices and colours.
pub fn mesh_digest(mesh: &Mesh) -> String {
    let mut hasher = Sha256::new();
    hasher.update((mesh.vertices.len() as u64).to_le_bytes());
    for vertex in &mesh.vertices {
        for value in vertex.position.iter().chain(&vertex.normal) {
            hasher.update(value.to_bits().to_le_bytes());
        }
    }
    hasher.update((mesh.indices.len() as u64).to_le_bytes());
    for index in &mesh.indices {
        hasher.update(index.to_le_bytes());
    }
    if let Some(colors) = &mesh.colors {
        for color in colors.iter().flatten() {
            hasher.update(color.to_le_bytes());
        }
    }
    hex(&hasher.finalize()[..8])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One static renderer the bake reads.
struct Piece<'a> {
    component: Arc<str>,
    mesh: MeshRef<'a>,
    digest: Arc<str>,
    matrix: Mat4,
    color: Vec3,
    /// Multiply by the mesh's vertex colours.
    vertex_colors: bool,
    emission: Vec3,
    response: Response,
    double_sided: bool,
    casts_shadows: bool,
    receives: bool,
}

/// A scene frame's static renderers, lights and sky, as a bake reads them.
pub struct Collected<'a> {
    pieces: Vec<Piece<'a>>,
    lights: Vec<Light>,
    cookies: BTreeMap<usize, Cookie>,
    sky: Option<Sky>,
    texels_per_metre: u32,
    inputs: String,
}

/// Each receiving piece's lightmap layout, before a bake traces it.
pub struct Lightmaps {
    /// One per piece; None for a piece without a lightmap.
    layouts: Vec<Option<Layout>>,
    /// Lightmap texels all the layouts hold.
    pub texels: u64,
    /// Receiving pieces whose mesh keeps the per-vertex bake only.
    pub per_vertex: usize,
}

/// What a finished bake writes.
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    /// The Radiance HDR file: one texel per vertex.
    pub hdr: Vec<u8>,
    /// The scene's entries, in texture order.
    pub renderers: Vec<BakedRenderer>,
    /// The inputs hash the bake read.
    pub inputs: String,
    pub vertices: usize,
    /// Buried vertices moved out, and those that took their neighbours'.
    pub nudged: usize,
    pub rejected: usize,
    /// Lightmap texels after the vertices.
    pub texels: u64,
    /// Receiving renderers whose mesh keeps the per-vertex bake only.
    pub per_vertex: usize,
    pub texels_per_metre: u32,
}

/// Collect the static renderers of a frame, to bake at `texels_per_metre`.
/// `excluded` names meshes that never bake, such as terrains.
pub fn collect<'a>(
    frame: &'a SceneDrawFrame,
    meshes: &'a BTreeMap<String, Arc<Mesh>>,
    textures: &'a BTreeMap<String, Arc<Texture>>,
    excluded: &dyn Fn(&str) -> bool,
    digests: &mut MeshDigests,
    texels_per_metre: u32,
) -> Collected<'a> {
    let draw = crate::DrawScene::from_frame(frame);
    let scene = draw.scene;
    let statics = frame
        .hierarchy()
        .map(|prepared| prepared.static_rows())
        .filter(|rows| !rows.is_empty());
    let mut pieces = Vec::new();
    for (index, (object, matrix)) in draw.objects().enumerate() {
        let Some(row) = statics.and_then(|rows| rows.row(index)) else {
            continue;
        };
        if draw.skin_ranges.get(index).is_some_and(|range| range.1 > 0) {
            continue;
        }
        let Some(mesh) = static_mesh(draw, object, meshes) else {
            continue;
        };
        if object.mesh.as_deref().is_some_and(excluded) {
            continue;
        }
        let mesh = match draw.posed(index, mesh.as_ref()) {
            Some(vertices) => MeshRef::Posed(Arc::new(Mesh {
                vertices,
                ..mesh.as_ref().clone()
            })),
            None => mesh,
        };
        let material = object
            .material
            .as_ref()
            .and_then(|id| scene.materials.get(id));
        if material.is_some_and(|material| {
            material.alpha_mode == rot_scene::AlphaMode::Blend
                || !material.terrain_layers.is_empty()
        }) {
            continue;
        }
        let cast = draw
            .shadow_rows
            .map_or(CastShadows::On, |rows| rows.row(index));
        let texture_mean = |id: &Option<String>| {
            id.as_ref()
                .and_then(|id| textures.get(id))
                .and_then(|texture| texture_mean(texture))
                .unwrap_or(Vec3::ONE)
        };
        let mut color = Vec3::from_slice(&object.color[..3]);
        let mut emission = Vec3::ZERO;
        let mut response = Response::Lit { diffuse: 1.0 };
        let mut pbr = false;
        if let Some(material) = material {
            color *= Vec3::from_array(material.tint) * texture_mean(&material.base_color_texture);
            emission = Vec3::from_array(material.emission_color)
                * material.emission_intensity
                * texture_mean(&material.emissive_texture);
            response = match material.response {
                MaterialResponse::Dielectric { .. } => {
                    pbr = true;
                    Response::Lit {
                        diffuse: crate::surface_layers::bounce_through_coat(material)
                            * (1.0 - material.metallic.clamp(0.0, 1.0))
                            * 0.96
                            / std::f32::consts::PI,
                    }
                }
                MaterialResponse::Unlit | MaterialResponse::Lit2d => Response::Unlit,
                MaterialResponse::LegacyDiffuse => Response::Lit { diffuse: 1.0 },
            };
        }
        if !cast.drawn() {
            // Shadows Only: blocks the lights, not the view.
            pieces.push(Piece {
                component: Arc::clone(&row.component),
                digest: digests.get(&mesh),
                mesh,
                matrix,
                color: Vec3::ZERO,
                vertex_colors: false,
                emission: Vec3::ZERO,
                response: Response::Unlit,
                double_sided: true,
                casts_shadows: true,
                receives: false,
            });
            continue;
        }
        pieces.push(Piece {
            component: Arc::clone(&row.component),
            digest: digests.get(&mesh),
            vertex_colors: mesh.as_ref().colors.is_some(),
            mesh,
            matrix,
            color,
            emission,
            response,
            double_sided: material.is_some_and(|material| material.double_sided),
            casts_shadows: cast.casts(),
            // Only metallic-roughness materials take sky light.
            receives: pbr,
        });
    }
    let lighting = frame
        .hierarchy()
        .map_or(&scene.lighting, |prepared| prepared.lighting());
    let lights = collect_lights(lighting);
    let cookies = collect_cookies(lighting, textures);
    let sky = scene.sky.map(|sky| {
        let packet = crate::lighting_gpu::PackedLighting::try_pack(lighting).map_or_else(
            |_| crate::lighting_gpu::LightingPacket::authored_dark(),
            |packed| packed.uniform,
        );
        let image = crate::resolve_sky_image(scene, textures);
        Sky(crate::ibl_gpu::sky_radiance_sh(
            sky,
            &packet,
            image.as_ref(),
        ))
    });
    let inputs = inputs_hash(&pieces, (&lights, &cookies), sky.as_ref(), texels_per_metre);
    Collected {
        pieces,
        lights,
        cookies,
        sky,
        texels_per_metre,
        inputs,
    }
}

/// The base geometry a static row bakes: LOD 0, never a generated mesh.
fn static_mesh<'a>(
    draw: crate::DrawScene<'a>,
    object: &Object,
    meshes: &'a BTreeMap<String, Arc<Mesh>>,
) -> Option<MeshRef<'a>> {
    if object
        .mesh
        .as_deref()
        .is_some_and(|id| draw.generated.get(id).is_some())
    {
        return None;
    }
    match (&object.mesh, object.primitive) {
        (Some(id), _) => meshes.get(id).map(MeshRef::Shared),
        (None, Some(primitive)) => Some(MeshRef::Shared(rot_scene::builtin_mesh(primitive))),
        (None, None) => Some(MeshRef::Static(rot_scene::builtin_cube())),
    }
}

fn collect_lights(lighting: &Lighting) -> Vec<Light> {
    let Lighting::Authored { lights, .. } = lighting else {
        return Vec::new();
    };
    lights
        .values()
        .filter(|light| light.enabled)
        .map(|light| {
            let color = Vec3::from_array(light.color) * light.intensity;
            match light.kind {
                LightKind::Directional { .. } => Light::Directional {
                    to_light: crate::lighting_gpu::incoming_direction(light.transform.rotation),
                    color,
                },
                LightKind::Area {
                    ref shape,
                    range,
                    two_sided,
                    ..
                } => {
                    let [right, up, axis] = crate::light_shapes::axes(light.transform.rotation);
                    Light::Area(AreaLight {
                        center: Vec3::from_array(light.transform.translation),
                        right,
                        up,
                        axis,
                        half_size: shape.half_size(),
                        sides: crate::light_shapes::sides(shape),
                        two_sided,
                        radiance: color / shape.area(),
                        inverse_range_sq: range.recip().powi(2),
                    })
                }
                LightKind::Point { .. } | LightKind::Spot { .. } => {
                    let packed = crate::lighting_gpu::pack_local_light(light);
                    let axis = packed.gpu.spot_axis_outer;
                    Light::Local {
                        position: Vec3::from_array(light.transform.translation),
                        color,
                        inverse_range_sq: packed.inv_range_sq,
                        spot: packed.spot_cone.map(|_| Spot {
                            axis: Vec3::new(axis[0], axis[1], axis[2]),
                            outer_chord_sq: axis[3],
                            inverse_width: packed.inv_width,
                        }),
                    }
                }
            }
        })
        .collect()
}

/// The cookies of `collect_lights`' lights by their place there. The picture
/// draws a limited number of them; so does a bake.
fn collect_cookies(
    lighting: &Lighting,
    textures: &BTreeMap<String, Arc<Texture>>,
) -> BTreeMap<usize, Cookie> {
    let Lighting::Authored { lights, .. } = lighting else {
        return BTreeMap::new();
    };
    let mut pictures: Vec<(&str, Option<Arc<Picture>>)> = Vec::new();
    let mut cookies = BTreeMap::new();
    for (index, light) in lights.values().filter(|light| light.enabled).enumerate() {
        let Some(cookie) = &light.cookie else {
            continue;
        };
        let id = cookie.texture.as_str();
        let slot = match pictures.iter().position(|(seen, _)| *seen == id) {
            Some(slot) => slot,
            None if pictures.len() < rot_scene::MAX_COOKIES => {
                let picture = textures.get(id).and_then(|texture| Picture::new(texture));
                pictures.push((id, picture.map(Arc::new)));
                pictures.len() - 1
            }
            None => continue,
        };
        let picture = pictures[slot].1.as_ref();
        if let Some(cookie) = picture.and_then(|picture| Cookie::new(light, Arc::clone(picture))) {
            cookies.insert(index, cookie);
        }
    }
    cookies
}

fn inputs_hash(
    pieces: &[Piece<'_>],
    (lights, cookies): (&[Light], &BTreeMap<usize, Cookie>),
    sky: Option<&Sky>,
    texels_per_metre: u32,
) -> String {
    let mut hasher = Sha256::new();
    let floats = |hasher: &mut Sha256, values: &[f32]| {
        for value in values {
            hasher.update(value.to_bits().to_le_bytes());
        }
    };
    hasher.update(b"rot baked lighting 2");
    hasher.update((bake_lighting::RAYS as u32).to_le_bytes());
    hasher.update(lightmap_layout::LAYOUT_VERSION.to_le_bytes());
    hasher.update(texels_per_metre.to_le_bytes());
    hasher.update((pieces.len() as u64).to_le_bytes());
    for piece in pieces {
        hasher.update((piece.component.len() as u32).to_le_bytes());
        hasher.update(piece.component.as_bytes());
        hasher.update(piece.digest.as_bytes());
        floats(&mut hasher, &piece.matrix.to_cols_array());
        floats(&mut hasher, &piece.color.to_array());
        floats(&mut hasher, &piece.emission.to_array());
        match piece.response {
            Response::Lit { diffuse } => {
                hasher.update([1]);
                floats(&mut hasher, &[diffuse]);
            }
            Response::Unlit => hasher.update([2]),
        }
        hasher.update([
            u8::from(piece.vertex_colors),
            u8::from(piece.double_sided),
            u8::from(piece.casts_shadows),
            u8::from(piece.receives),
        ]);
    }
    hasher.update((lights.len() as u64).to_le_bytes());
    for light in lights {
        match *light {
            Light::Directional { to_light, color } => {
                hasher.update([1]);
                floats(&mut hasher, &to_light.to_array());
                floats(&mut hasher, &color.to_array());
            }
            Light::Local {
                position,
                color,
                inverse_range_sq,
                spot,
            } => {
                hasher.update([2]);
                floats(&mut hasher, &position.to_array());
                floats(&mut hasher, &color.to_array());
                floats(&mut hasher, &[inverse_range_sq]);
                if let Some(spot) = spot {
                    floats(&mut hasher, &spot.axis.to_array());
                    floats(&mut hasher, &[spot.outer_chord_sq, spot.inverse_width]);
                }
            }
            Light::Area(light) => {
                hasher.update([3, light.sides as u8, u8::from(light.two_sided)]);
                for vector in [
                    light.center,
                    light.right,
                    light.up,
                    light.axis,
                    light.radiance,
                ] {
                    floats(&mut hasher, &vector.to_array());
                }
                floats(&mut hasher, &light.half_size);
                floats(&mut hasher, &[light.inverse_range_sq]);
            }
        }
    }
    match sky {
        Some(sky) => {
            hasher.update([1]);
            for coefficient in sky.0 {
                floats(&mut hasher, &coefficient.to_array());
            }
        }
        None => hasher.update([0]),
    }
    for (index, cookie) in cookies {
        hasher.update([4, u8::from(cookie.spot)]);
        hasher.update((*index as u64).to_le_bytes());
        for vector in [cookie.right, cookie.up, cookie.origin] {
            floats(&mut hasher, &vector.to_array());
        }
        floats(&mut hasher, &[cookie.scale]);
        hasher.update((cookie.picture.width as u64).to_le_bytes());
        for texel in &cookie.picture.texels {
            floats(&mut hasher, &texel.to_array());
        }
    }
    hex(&hasher.finalize())
}

/// The mean colour of a texture's smallest level, linear; None for data.
fn texture_mean(texture: &Texture) -> Option<Vec3> {
    let bytes = &texture.mips.last()?.bytes;
    let srgb = |value: f32| {
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let unit = |byte: u8| f32::from(byte) / 255.0;
    let mean = |items: Vec<Vec3>| {
        (!items.is_empty()).then(|| items.iter().sum::<Vec3>() / items.len() as f32)
    };
    match texture.format {
        TextureFormat::Rgba8Srgb => mean(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| Vec3::new(srgb(unit(px[0])), srgb(unit(px[1])), srgb(unit(px[2]))))
                .collect(),
        ),
        TextureFormat::Rgba8Unorm => mean(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| Vec3::new(unit(px[0]), unit(px[1]), unit(px[2])))
                .collect(),
        ),
        TextureFormat::Rgba16Float => {
            let channel = |px: &[u8; 8], at: usize| {
                half::f16::from_le_bytes([px[at], px[at + 1]])
                    .to_f32()
                    .clamp(0.0, 65_504.0)
            };
            mean(
                bytes
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|px| Vec3::new(channel(px, 0), channel(px, 2), channel(px, 4)))
                    .collect(),
            )
        }
        TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb => {
            // The mean of a block's four-colour palette is the mean of its
            // two endpoints.
            let (size, at) = if texture.format == TextureFormat::Bc3Srgb {
                (16, 8)
            } else {
                (8, 0)
            };
            let endpoint = |block: &[u8], offset: usize| {
                let bits = u16::from_le_bytes([block[at + offset], block[at + offset + 1]]);
                Vec3::new(
                    f32::from((bits >> 11) & 31) / 31.0,
                    f32::from((bits >> 5) & 63) / 63.0,
                    f32::from(bits & 31) / 31.0,
                )
            };
            mean(
                bytes
                    .chunks_exact(size)
                    .map(|block| {
                        let mid = (endpoint(block, 0) + endpoint(block, 2)) * 0.5;
                        Vec3::new(srgb(mid.x), srgb(mid.y), srgb(mid.z))
                    })
                    .collect(),
            )
        }
        TextureFormat::R8Unorm | TextureFormat::Bc4Unorm | TextureFormat::Bc5Unorm => None,
    }
}

impl Collected<'_> {
    /// Hex SHA-256 of what the bake reads.
    pub fn inputs(&self) -> &str {
        &self.inputs
    }

    /// Whether each point is inside the static scenery
    /// ([`bake_lighting::buried`]).
    pub fn buried(&self, points: &[Vec3]) -> Vec<bool> {
        let input = Input {
            surfaces: self.pieces.iter().map(surface).collect(),
            lights: Vec::new(),
            cookies: BTreeMap::new(),
            sky: None,
        };
        bake_lighting::buried(&input, points)
    }

    /// Vertices the bake computes.
    pub fn receiving_vertices(&self) -> usize {
        self.pieces
            .iter()
            .filter(|piece| piece.receives)
            .map(|piece| piece.mesh.as_ref().vertices.len())
            .sum()
    }

    /// Entries of `baked` whose renderer's mesh no longer has the vertex
    /// count it was baked with. The renderer draws them without the bake.
    pub fn mismatched<'b>(&self, baked: &'b rot_scene::BakedLighting) -> Vec<&'b str> {
        baked
            .renderers
            .iter()
            .filter(|entry| {
                self.pieces.iter().any(|piece| {
                    *piece.component == *entry.component
                        && piece.mesh.as_ref().vertices.len() != entry.vertices as usize
                })
            })
            .map(|entry| entry.component.as_str())
            .collect()
    }

    /// Lay out a lightmap for each receiving piece whose mesh has flat
    /// charts, at the collected Texels per Metre.
    pub fn lightmaps(&self) -> Lightmaps {
        let mut texels = 0;
        let mut per_vertex = 0;
        let layouts = self
            .pieces
            .iter()
            .map(|piece| {
                if !piece.receives {
                    return None;
                }
                let density = lightmap_layout::density(piece.matrix, self.texels_per_metre as f32);
                let layout = lightmap_layout::layout(piece.mesh.as_ref(), density).ok();
                match &layout {
                    Some(layout) => texels += layout.texels(),
                    None => per_vertex += 1,
                }
                layout
            })
            .collect();
        Lightmaps {
            layouts,
            texels,
            per_vertex,
        }
    }

    /// What [`Self::bake`] counts up to: vertices and lightmap texels.
    pub fn work(&self, lightmaps: &Lightmaps) -> usize {
        self.receiving_vertices() + lightmaps.texels as usize
    }

    /// Bake the static renderers and encode the texture: each receiving
    /// vertex, then each texel of `lightmaps`.
    pub fn bake(
        &self,
        lightmaps: Lightmaps,
        threads: NonZeroUsize,
        cancel: &AtomicBool,
        progress: &AtomicUsize,
    ) -> Result<Baked, Cancelled> {
        let input = Input {
            surfaces: self.pieces.iter().map(surface).collect(),
            lights: self.lights.clone(),
            cookies: self.cookies.clone(),
            sky: self.sky,
        };
        let Lightmaps {
            layouts,
            texels,
            per_vertex,
        } = lightmaps;
        let traced =
            bake_lighting::trace_with_lightmaps(&input, &layouts, threads, cancel, progress)?;
        drop(input);
        let vertices: usize = traced
            .spans
            .iter()
            .map(|&(index, _)| self.pieces[index].mesh.as_ref().vertices.len())
            .sum();
        let renderers =
            traced
                .spans
                .iter()
                .map(|&(index, offset)| {
                    let piece = &self.pieces[index];
                    let lightmap = traced.maps.iter().find(|(map, _)| *map == index).and_then(
                        |&(_, offset)| {
                            let layout = layouts[index].as_ref()?;
                            Some(BakedLightmap {
                                offset: offset as u32,
                                width: layout.width,
                                height: layout.height,
                                density: lightmap_layout::density(
                                    piece.matrix,
                                    self.texels_per_metre as f32,
                                ),
                            })
                        },
                    );
                    BakedRenderer {
                        component: piece.component.to_string(),
                        mesh: piece.digest.to_string(),
                        vertices: piece.mesh.as_ref().vertices.len() as u32,
                        offset: offset as u32,
                        lightmap,
                    }
                })
                .collect();
        drop(layouts);
        Ok(Baked {
            hdr: encode_hdr(&traced.values),
            renderers,
            inputs: self.inputs.clone(),
            vertices,
            nudged: traced.nudged,
            rejected: traced.rejected,
            texels,
            per_vertex,
            texels_per_metre: self.texels_per_metre,
        })
    }
}

fn surface(piece: &Piece<'_>) -> Surface {
    let mesh = piece.mesh.as_ref();
    let normal_matrix = Mat3::from_mat4(piece.matrix).inverse().transpose();
    let colors = mesh
        .colors
        .as_ref()
        .filter(|colors| piece.vertex_colors && colors.len() == mesh.vertices.len());
    Surface {
        positions: mesh
            .vertices
            .iter()
            .map(|vertex| {
                piece
                    .matrix
                    .transform_point3(Vec3::from_array(vertex.position))
            })
            .collect(),
        normals: mesh
            .vertices
            .iter()
            .map(|vertex| (normal_matrix * Vec3::from_array(vertex.normal)).normalize_or_zero())
            .collect(),
        indices: mesh.indices.clone(),
        albedo: colors.map_or_else(Vec::new, |colors| {
            colors
                .iter()
                .map(|color| {
                    piece.color
                        * Vec3::new(
                            f32::from(color[0]),
                            f32::from(color[1]),
                            f32::from(color[2]),
                        )
                        / 65_535.0
                })
                .collect()
        }),
        color: piece.color,
        emission: piece.emission,
        response: piece.response,
        double_sided: piece.double_sided,
        casts_shadows: piece.casts_shadows,
        receives: piece.receives,
    }
}

/// Texture size for `texels` values: rows of up to [`TEXTURE_WIDTH`].
pub fn texture_size(texels: usize) -> (usize, usize) {
    let width = texels.clamp(1, TEXTURE_WIDTH);
    (width, texels.div_ceil(width).max(1))
}

/// Shared-exponent RGBE, as Radiance stores it.
fn rgbe(rgb: Vec3) -> [u8; 4] {
    let peak = rgb.max_element();
    if peak.is_nan() || peak < 1.0e-32 {
        return [0; 4];
    }
    let exponent = ((peak.to_bits() >> 23) & 0xff) as i32 - 126;
    let mantissa = rgb.max(Vec3::ZERO) * 2.0_f32.powi(8 - exponent);
    // Rounded; the peak stays in 128..=255.
    let channel = |value: f32| (value + 0.5).min(255.0) as u8;
    [
        channel(mantissa.x),
        channel(mantissa.y),
        channel(mantissa.z),
        (exponent + 128) as u8,
    ]
}

/// A Radiance HDR with one texel per value, in rows of up to
/// [`TEXTURE_WIDTH`], unused texels black. Flat scanlines: an RGBE texel
/// with light always has a channel of 128 or more, so no texel reads as a
/// run marker.
pub fn encode_hdr(values: &[[f32; 3]]) -> Vec<u8> {
    let (width, height) = texture_size(values.len());
    let header = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {height} +X {width}\n");
    let mut out = Vec::with_capacity(header.len() + width * height * 4);
    out.extend_from_slice(header.as_bytes());
    for value in values {
        out.extend_from_slice(&rgbe(Vec3::from_array(*value)));
    }
    out.resize(header.len() + width * height * 4, 0);
    out
}
