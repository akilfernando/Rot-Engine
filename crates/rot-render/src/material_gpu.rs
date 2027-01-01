//! Retained GPU textures, weak CPU identities and four bounded material sampler variants.
use rot_assets::{cooked_texture, Texture, TextureFormat};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct RenderTargetId<Id>(pub Id);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct BindingKey<Id = String> {
    pub texture: Option<Id>,
    pub render_texture: Option<RenderTargetId<Id>>,
    pub roughness: Option<Id>,
    pub metallic: Option<Id>,
    pub normal: Option<Id>,
    pub emissive: Option<Id>,
    pub occlusion: Option<Id>,
    /// Terrain layers 1 to 3, Base Color textures blended by vertex colour,
    /// or the surface shader's own two textures.
    pub layers: [Option<Id>; 3],
    /// Terrain layers 1 to 3's normal maps. Any one makes binding 4 the
    /// material's normal stack.
    pub layer_normals: [Option<Id>; 3],
    pub missing_roughness: bool,
    pub missing_metallic: bool,
    pub missing_normal: bool,
    pub missing_emissive: bool,
    pub missing_occlusion: bool,
    /// Missing UVs or tangents are a per-draw diagnostic, not global texture unavailability.
    pub missing: bool,
    // bit0: linear filtering; bit1: clamp addressing; the bits above are the
    // deepest mip level to read, or 0 for all of them.
    pub sampling: u8,
    /// The material's surface function source: draws with different
    /// functions use different pipelines, so they never share a group.
    pub surface: Option<Id>,
    /// The surface function's parameter values by bit pattern, four lanes
    /// per parameter, then terrain layers 1 to 3's tiling multipliers with
    /// zero for 1, or a height and a coat (`surface_layers::values`); all
    /// zero by default. A new value is a new binding, never
    /// a new pipeline.
    pub parameters: [u32; PARAMETER_WORDS],
    /// A Lit sprite or tilemap: `lights_2d` draws it.
    pub lit_2d: bool,
}

impl BindingKey<&str> {
    pub(super) fn into_owned(self) -> BindingKey {
        BindingKey {
            texture: self.texture.map(str::to_owned),
            render_texture: self
                .render_texture
                .map(|id| RenderTargetId(id.0.to_owned())),
            roughness: self.roughness.map(str::to_owned),
            metallic: self.metallic.map(str::to_owned),
            normal: self.normal.map(str::to_owned),
            emissive: self.emissive.map(str::to_owned),
            occlusion: self.occlusion.map(str::to_owned),
            layers: self.layers.map(|id| id.map(str::to_owned)),
            layer_normals: self.layer_normals.map(|id| id.map(str::to_owned)),
            missing_roughness: self.missing_roughness,
            missing_metallic: self.missing_metallic,
            missing_normal: self.missing_normal,
            missing_emissive: self.missing_emissive,
            missing_occlusion: self.missing_occlusion,
            missing: self.missing,
            sampling: self.sampling,
            surface: self.surface.map(str::to_owned),
            parameters: self.parameters,
            lit_2d: self.lit_2d,
        }
    }
}

impl BindingKey {
    pub(super) fn as_borrowed(&self) -> BindingKey<&str> {
        BindingKey {
            texture: self.texture.as_deref(),
            render_texture: self
                .render_texture
                .as_ref()
                .map(|id| RenderTargetId(id.0.as_str())),
            roughness: self.roughness.as_deref(),
            metallic: self.metallic.as_deref(),
            normal: self.normal.as_deref(),
            emissive: self.emissive.as_deref(),
            occlusion: self.occlusion.as_deref(),
            layers: self.layers.each_ref().map(Option::as_deref),
            layer_normals: self.layer_normals.each_ref().map(Option::as_deref),
            missing_roughness: self.missing_roughness,
            missing_metallic: self.missing_metallic,
            missing_normal: self.missing_normal,
            missing_emissive: self.missing_emissive,
            missing_occlusion: self.missing_occlusion,
            missing: self.missing,
            sampling: self.sampling,
            surface: self.surface.as_deref(),
            parameters: self.parameters,
            lit_2d: self.lit_2d,
        }
    }
}

/// The sampler a draw uses. A user's own non-default choice wins: Nearest
/// or Clamp on the material (or sprite, tilemap, particle) stays. Where the
/// user keeps the default (Linear, Repeat), the Base Color texture's own
/// Filter and Edges apply. With no texture setting this is `material`.
pub(super) fn effective_sampling(material: u8, texture: Option<&Arc<Texture>>) -> u8 {
    let Some(texture) = texture else {
        return material;
    };
    let mut sampling = material;
    if texture.sampling.filter == rot_assets::TextureFilterMode::Pixel {
        sampling &= !1;
    }
    // A ribbon repeats whatever the texture's Edges.
    if material < RIBBONS && texture.sampling.edges == rot_assets::TextureEdgeMode::Clamp {
        sampling |= 2;
    }
    sampling
}

/// The sampler of a ribbon whose texture goes on past its ends: linear, it
/// repeats along the ribbon and clamps across it. One below it is the same
/// with nearest filtering. They come after those of the atlas pages.
pub(super) const RIBBON: u8 = RIBBONS + 1;
const RIBBONS: u8 = 4 * (MAX_PAGE_LEVELS + 1);
const SAMPLERS: u8 = RIBBONS + 2;

/// What a sampler does past the texture's edges, along its width and height.
fn addresses(sampling: u8) -> [wgpu::AddressMode; 2] {
    if sampling >= RIBBONS {
        [wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge]
    } else if sampling & 2 != 0 {
        [wgpu::AddressMode::ClampToEdge; 2]
    } else {
        [wgpu::AddressMode::Repeat; 2]
    }
}

/// The smallest level a sampler reads: an atlas page stops where its padding
/// does, everything else goes on to the last.
fn smallest_level(sampling: u8) -> f32 {
    match sampling >> 2 {
        levels @ 1.. if sampling < RIBBONS => f32::from(levels),
        _ => wgpu::SamplerDescriptor::default().lod_max_clamp,
    }
}

/// The sampler for a picture on an atlas page: the picture's own filter,
/// clamped, and no level past the one its padding holds for.
pub(super) fn page_sampling(material: u8, page: &rot_assets::atlas::Page) -> u8 {
    effective_sampling(material, Some(&page.texture)) & 1 | 2 | (page.levels() << 2)
}

/// The most levels [`page_sampling`] asks for, from the widest padding.
const MAX_PAGE_LEVELS: u8 = 4;

#[derive(Clone, Copy, Default)]
pub(super) struct MaterialTextureInputs<'a> {
    pub texture: Option<&'a Arc<rot_assets::Texture>>,
    pub roughness: Option<&'a Arc<rot_assets::Texture>>,
    pub metallic: Option<&'a Arc<rot_assets::Texture>>,
    pub normal: Option<&'a Arc<rot_assets::Texture>>,
    pub emissive: Option<&'a Arc<rot_assets::Texture>>,
    pub occlusion: Option<&'a Arc<rot_assets::Texture>>,
    pub layers: [Option<&'a Arc<rot_assets::Texture>>; 3],
    pub layer_normals: [Option<&'a Arc<rot_assets::Texture>>; 3],
}

#[cfg(test)]
impl<'a> MaterialTextureInputs<'a> {
    pub(super) fn base_and_roughness(
        texture: Option<&'a Arc<rot_assets::Texture>>,
        roughness: Option<&'a Arc<rot_assets::Texture>>,
    ) -> Self {
        Self {
            texture,
            roughness,
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub(super) struct GpuTexture {
    source: Option<Weak<rot_assets::Texture>>,
    _texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    /// The same image as a one-layer array, for binding 4.
    array_view: wgpu::TextureView,
    bytes: u64,
}

#[derive(Clone, Copy)]
struct UploadLayout {
    format: wgpu::TextureFormat,
    block_bytes: Option<usize>,
    pixel_bytes: usize,
    expand: bool,
}

impl UploadLayout {
    fn new(device: &wgpu::Device, source: &Texture) -> Self {
        use wgpu::TextureFormat as Wgpu;
        use TextureFormat::*;
        let block_bytes = source.format.block_bytes();
        // wgpu requires a block-aligned base image. Its lower mip extents
        // remain logical; only the write footprint rounds to whole blocks.
        let direct = block_bytes.is_some()
            && device
                .features()
                .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
            && source.width.is_multiple_of(4)
            && source.height.is_multiple_of(4);
        if direct {
            return Self {
                format: match source.format {
                    Bc1Srgb => Wgpu::Bc1RgbaUnormSrgb,
                    Bc3Srgb => Wgpu::Bc3RgbaUnormSrgb,
                    Bc4Unorm => Wgpu::Bc4RUnorm,
                    Bc5Unorm => Wgpu::Bc5RgUnorm,
                    _ => unreachable!(),
                },
                block_bytes,
                pixel_bytes: 0,
                expand: false,
            };
        }
        Self {
            format: match source.format {
                Bc1Srgb | Bc3Srgb | Rgba8Srgb => Wgpu::Rgba8UnormSrgb,
                Bc4Unorm | R8Unorm => Wgpu::R8Unorm,
                Bc5Unorm => Wgpu::Rg8Unorm,
                Rgba8Unorm => Wgpu::Rgba8Unorm,
                Rgba16Float => Wgpu::Rgba16Float,
            },
            block_bytes: None,
            pixel_bytes: cooked_texture::expanded_channels(source.format)
                .unwrap_or_else(|| source.format.bytes_per_pixel()),
            expand: block_bytes.is_some(),
        }
    }

    fn bytes(self, source: &Texture) -> u64 {
        if self.expand {
            source.fallback_upload_bytes() as u64
        } else {
            source.payload_bytes() as u64
        }
    }

    fn row_pitch(self, width: u32) -> u32 {
        match self.block_bytes {
            Some(size) => width.div_ceil(4) * size as u32,
            None => width * self.pixel_bytes as u32,
        }
    }
}

impl GpuTexture {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source: &Arc<rot_assets::Texture>,
    ) -> Self {
        let layout = UploadLayout::new(device, source);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("retained role-aware material texture"),
            size: wgpu::Extent3d {
                width: source.width,
                height: source.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: source.mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: layout.format,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        for (level, mip) in source.mips.iter().enumerate() {
            let expanded = layout.expand.then(|| {
                cooked_texture::expand_mip(source.format, mip).expect("validated texture mip")
            });
            let extent = wgpu::Extent3d {
                width: mip.width,
                height: mip.height,
                depth_or_array_layers: 1,
            };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                expanded.as_deref().unwrap_or(&mip.bytes),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(layout.row_pitch(mip.width)),
                    rows_per_image: None,
                },
                extent.physical_size(layout.format),
            );
        }
        Self {
            view: texture.create_view(&Default::default()),
            array_view: array_view(&texture),
            _texture: texture,
            bytes: layout.bytes(source),
            source: Some(Arc::downgrade(source)),
        }
    }

    /// A terrain's normal stack: four array layers with their mips.
    fn stack(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        stack: &super::terrain_normals::Stack,
    ) -> Self {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("terrain layer normal stack"),
            size: wgpu::Extent3d {
                width: stack.width,
                height: stack.height,
                depth_or_array_layers: 4,
            },
            mip_level_count: stack.layers[0].len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let mut bytes = 0;
        for (layer, mips) in stack.layers.iter().enumerate() {
            for (level, pixels) in mips.iter().enumerate() {
                let width = (stack.width >> level).max(1);
                let height = (stack.height >> level).max(1);
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: level as u32,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
                bytes += pixels.len() as u64;
            }
        }
        Self {
            view: array_view(&texture),
            array_view: array_view(&texture),
            _texture: texture,
            bytes,
            source: None,
        }
    }

    fn solid(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        role: rot_assets::TextureRole,
        bytes: Vec<u8>,
    ) -> Self {
        let source = Arc::new(rot_assets::Texture {
            sampling: Default::default(),
            role,
            format: rot_assets::TextureFormat::for_role(role),
            width: 1,
            height: 1,
            mips: vec![rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes,
            }],
        });
        let mut gpu = Self::new(device, queue, &source);
        gpu.source = None;
        gpu
    }
}

/// A view of every layer of `texture` as a 2D array, as binding 4 reads it.
fn array_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// Binding 10: a surface function's four `vec4<f32>` parameters, then one
/// `vec4<f32>` of terrain layer tiling multipliers.
const PARAMETER_BYTES: u64 = 80;
pub(super) const PARAMETER_WORDS: usize = PARAMETER_BYTES as usize / 4;
/// Where the terrain layer tiling multipliers start in the block.
pub(super) const LAYER_TILING_WORD: usize = 16;

fn parameter_buffer(device: &wgpu::Device, bits: &[u32; PARAMETER_WORDS]) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    // A key stores zero for a multiplier of 1, so default keys stay zero.
    // The last word holds the layers' normal strengths, where zero is none.
    let mut contents = *bits;
    for word in &mut contents[LAYER_TILING_WORD..LAYER_TILING_WORD + 3] {
        if *word == 0 {
            *word = 1.0_f32.to_bits();
        }
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("material shader parameters"),
        contents: bytemuck::cast_slice(&contents),
        usage: wgpu::BufferUsages::UNIFORM,
    })
}

fn resolve_secondary_view<'a>(
    slot: &Option<String>,
    src: Option<&Arc<rot_assets::Texture>>,
    missing: bool,
    role: rot_assets::TextureRole,
    textures: &'a BTreeMap<String, GpuTexture>,
    fallback: &'a GpuTexture,
) -> &'a wgpu::TextureView {
    &resolve_secondary(slot, src, missing, role, textures, fallback).view
}

fn resolve_secondary<'a>(
    slot: &Option<String>,
    src: Option<&Arc<rot_assets::Texture>>,
    missing: bool,
    role: rot_assets::TextureRole,
    textures: &'a BTreeMap<String, GpuTexture>,
    fallback: &'a GpuTexture,
) -> &'a GpuTexture {
    match slot {
        Some(id) if !missing && src.is_some_and(|s| s.role == role) => {
            textures.get(id).unwrap_or(fallback)
        }
        _ => fallback,
    }
}

type StackKey = [Option<String>; 4];
type StackSources = [Option<Weak<rot_assets::Texture>>; 4];

/// The normal stack a binding reads at binding 4, if it has any layer
/// normal map: its key and sources. Sources that are not usable normal
/// maps are left out and read flat.
fn stack_request<'a>(
    key: &BindingKey,
    inputs: &MaterialTextureInputs<'a>,
) -> Option<(StackKey, [Option<&'a Arc<rot_assets::Texture>>; 4])> {
    let layer = |index: usize| {
        key.layer_normals[index]
            .as_ref()
            .zip(inputs.layer_normals[index])
            .filter(|(_, source)| super::terrain_normals::usable(source))
    };
    if (0..3).all(|index| layer(index).is_none()) {
        return None;
    }
    let base = key
        .normal
        .as_ref()
        .filter(|_| !key.missing_normal)
        .zip(inputs.normal)
        .filter(|(_, source)| super::terrain_normals::usable(source));
    let slots = [base, layer(0), layer(1), layer(2)];
    Some((
        slots.map(|slot| slot.map(|(id, _)| id.clone())),
        slots.map(|slot| slot.map(|(_, source)| source)),
    ))
}

pub(super) struct MaterialGpu {
    pub layout: wgpu::BindGroupLayout,
    textures: BTreeMap<String, GpuTexture>,
    /// Terrain normal stacks by their four source IDs (the Normal map,
    /// then layers 1 to 3), each with the sources it was built from.
    stacks: BTreeMap<StackKey, (StackSources, GpuTexture)>,
    bindings: BTreeMap<BindingKey, wgpu::BindGroup>,
    samplers: Vec<wgpu::Sampler>,
    pub camera_bindings: BTreeMap<BindingKey, wgpu::BindGroup>,
    pub source_generation: u64,
    white: GpuTexture,
    missing: GpuTexture,
    roughness_white: GpuTexture,
    metallic_white: GpuTexture,
    normal_flat: GpuTexture,
    emissive_white: GpuTexture,
    occlusion_white: GpuTexture,
    /// The parameter block of every material without parameters.
    no_parameters: wgpu::Buffer,
    missing_bind: wgpu::BindGroup,
    invalid: BTreeSet<String>,
    validation: BTreeMap<String, (Weak<rot_assets::Texture>, bool)>,
}

/// A retired generation holds only GPU handles and Weak identity stamps.
pub(super) struct Generation {
    textures: BTreeMap<String, GpuTexture>,
    stacks: Vec<GpuTexture>,
    _bindings: BTreeMap<BindingKey, wgpu::BindGroup>,
}
impl Generation {
    pub fn bytes(&self) -> u64 {
        self.textures.values().map(|gpu| gpu.bytes).sum::<u64>()
            + self.stacks.iter().map(|gpu| gpu.bytes).sum::<u64>()
    }
}
pub(super) struct Plan<'a> {
    requested: BTreeMap<&'a BindingKey, MaterialTextureInputs<'a>>,
    sources: BTreeMap<&'a str, &'a Arc<rot_assets::Texture>>,
    invalid: BTreeSet<&'a str>,
    /// A terrain normal stack is to be built or dropped.
    stacks_changed: bool,
}
impl Plan<'_> {
    pub fn changed(&self, gpu: &MaterialGpu) -> bool {
        self.stacks_changed
            || gpu.textures.len() != self.sources.len()
            || self
                .sources
                .iter()
                .any(|(id, source)| !gpu.matches(id, source))
    }
}

#[derive(Default)]
pub(super) struct Uploads {
    pub count: u64,
    pub bytes: u64,
}

impl MaterialGpu {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        // Binding 4, the Normal map, is a 2D array: one layer for every
        // material, four for a terrain with layer normal maps.
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: if binding == 4 {
                    wgpu::TextureViewDimension::D2Array
                } else {
                    wgpu::TextureViewDimension::D2
                },
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("opaque material ABI; base-color prefix preserved"),
            entries: &[
                tex_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex_entry(2),
                tex_entry(3),
                tex_entry(4),
                tex_entry(5),
                tex_entry(6),
                tex_entry(7),
                tex_entry(8),
                tex_entry(9),
                // A surface function's named parameters; `vertex_offset`
                // reads them per vertex.
                wgpu::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(PARAMETER_BYTES),
                    },
                    count: None,
                },
            ],
        });
        let samplers = (0..SAMPLERS)
            .map(|mode| {
                let filter = if mode & 1 != 0 {
                    wgpu::FilterMode::Linear
                } else {
                    wgpu::FilterMode::Nearest
                };
                let [along, across] = addresses(mode);
                device.create_sampler(&wgpu::SamplerDescriptor {
                    label: Some("bounded material sampler"),
                    address_mode_u: along,
                    address_mode_v: across,
                    mag_filter: filter,
                    min_filter: filter,
                    mipmap_filter: if mode & 1 != 0 {
                        wgpu::MipmapFilterMode::Linear
                    } else {
                        wgpu::MipmapFilterMode::Nearest
                    },
                    lod_max_clamp: smallest_level(mode),
                    ..Default::default()
                })
            })
            .collect::<Vec<_>>();
        let white = GpuTexture::solid(
            device,
            queue,
            rot_assets::TextureRole::BaseColor,
            vec![255; 4],
        );
        let missing = GpuTexture::solid(
            device,
            queue,
            rot_assets::TextureRole::BaseColor,
            vec![255, 0, 255, 255],
        );
        let roughness_white =
            GpuTexture::solid(device, queue, rot_assets::TextureRole::Roughness, vec![255]);
        let metallic_white =
            GpuTexture::solid(device, queue, rot_assets::TextureRole::Metallic, vec![255]);
        let normal_flat = GpuTexture::solid(
            device,
            queue,
            rot_assets::TextureRole::Normal,
            vec![128, 128, 255, 255],
        );
        let emissive_white = GpuTexture::solid(
            device,
            queue,
            rot_assets::TextureRole::Emissive,
            vec![255; 4],
        );
        let occlusion_white =
            GpuTexture::solid(device, queue, rot_assets::TextureRole::Occlusion, vec![255]);
        let no_parameters = parameter_buffer(device, &[0; PARAMETER_WORDS]);
        let missing_bind = Self::binding(
            device,
            &layout,
            [
                &missing.view,
                &roughness_white.view,
                &metallic_white.view,
                &normal_flat.array_view,
                &emissive_white.view,
                &occlusion_white.view,
                &white.view,
                &white.view,
                &white.view,
            ],
            &samplers[0],
            &no_parameters,
        );
        Self {
            layout,
            textures: BTreeMap::new(),
            stacks: BTreeMap::new(),
            bindings: BTreeMap::new(),
            samplers,
            camera_bindings: BTreeMap::new(),
            source_generation: 0,
            white,
            missing,
            roughness_white,
            metallic_white,
            normal_flat,
            emissive_white,
            occlusion_white,
            no_parameters,
            missing_bind,
            invalid: BTreeSet::new(),
            validation: BTreeMap::new(),
        }
    }

    fn binding(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        views: [&wgpu::TextureView; 9],
        sampler: &wgpu::Sampler,
        parameters: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        // Binding 1 is the sampler and 10 the parameters; the views fill 0
        // and 2 to 9 in order.
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: parameters.as_entire_binding(),
            },
        ];
        entries.extend([0, 2, 3, 4, 5, 6, 7, 8, 9].into_iter().zip(views).map(
            |(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            },
        ));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("retained material binding"),
            layout,
            entries: &entries,
        })
    }

    pub fn generation(&self) -> Generation {
        Generation {
            textures: self.textures.clone(),
            stacks: self.stacks.values().map(|(_, gpu)| gpu.clone()).collect(),
            _bindings: self.bindings.clone(),
        }
    }
    fn matches(&self, id: &str, source: &Arc<rot_assets::Texture>) -> bool {
        self.textures
            .get(id)
            .and_then(|gpu| gpu.source.as_ref())
            .is_some_and(|old| Weak::ptr_eq(old, &Arc::downgrade(source)))
    }
    pub fn plan<'a>(
        &mut self,
        device: &wgpu::Device,
        requested: impl Iterator<Item = (&'a BindingKey, MaterialTextureInputs<'a>)>,
    ) -> Plan<'a> {
        use rot_assets::TextureRole;
        let requested = requested.collect::<BTreeMap<_, _>>();
        // One ID/weak source owns one GPU image across all material slots/users.
        // A wrong-role reference cannot replace another draw's valid owner.
        let mut sources = BTreeMap::new();
        for (key, inputs) in &requested {
            for (id, source, missing, role) in
                [
                    (
                        &key.texture,
                        inputs.texture,
                        key.missing,
                        TextureRole::BaseColor,
                    ),
                    (
                        &key.roughness,
                        inputs.roughness,
                        key.missing_roughness,
                        TextureRole::Roughness,
                    ),
                    (
                        &key.metallic,
                        inputs.metallic,
                        key.missing_metallic,
                        TextureRole::Metallic,
                    ),
                    (
                        &key.normal,
                        inputs.normal,
                        key.missing_normal,
                        TextureRole::Normal,
                    ),
                    (
                        &key.emissive,
                        inputs.emissive,
                        key.missing_emissive,
                        TextureRole::Emissive,
                    ),
                    (
                        &key.occlusion,
                        inputs.occlusion,
                        key.missing_occlusion,
                        TextureRole::Occlusion,
                    ),
                ]
                .into_iter()
                .chain(key.layers.iter().zip(inputs.layers).map(|(id, source)| {
                    (id, source, key.missing, super::terrain_layers::role(source))
                }))
            {
                if !missing {
                    if let (Some(id), Some(source)) = (id, source) {
                        if source.role == role {
                            sources.insert(id.as_str(), source);
                        }
                    }
                }
            }
        }
        self.validation
            .retain(|id, _| sources.contains_key(id.as_str()));
        let mut invalid = BTreeSet::new();
        sources.retain(|id, source| {
            let identity = Arc::downgrade(source);
            let valid = if self.matches(id, source) {
                true
            } else if let Some((_, valid)) = self
                .validation
                .get(*id)
                .filter(|(old, _)| Weak::ptr_eq(old, &identity))
            {
                *valid
            } else {
                let valid = rot_assets::validate_texture(source).is_ok()
                    && source.width <= device.limits().max_texture_dimension_2d
                    && source.height <= device.limits().max_texture_dimension_2d;
                self.validation.insert((*id).to_owned(), (identity, valid));
                valid
            };
            if !valid {
                invalid.insert(*id);
            }
            valid
        });
        let bytes = sources.values().try_fold(0u64, |sum, source| {
            sum.checked_add(UploadLayout::new(device, source).bytes(source))
        });
        if bytes.is_none_or(|bytes| bytes > rot_assets::MAX_TEXTURE_RESOLVED_BYTES as u64) {
            invalid.extend(sources.keys().copied());
            sources.clear();
        }
        let mut wanted = BTreeSet::new();
        let mut stacks_changed = false;
        for (key, inputs) in &requested {
            if let Some((stack_key, stack_sources)) = stack_request(key, inputs) {
                stacks_changed |= !self.stack_current(&stack_key, &stack_sources);
                wanted.insert(stack_key);
            }
        }
        stacks_changed |= self.stacks.len() != wanted.len();
        Plan {
            requested,
            sources,
            invalid,
            stacks_changed,
        }
    }
    #[cfg(test)]
    pub fn prepare<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        requested: impl Iterator<Item = (&'a BindingKey, MaterialTextureInputs<'a>)>,
    ) -> Uploads {
        let plan = self.plan(device, requested);
        self.prepare_plan(device, queue, plan)
    }
    pub fn prepare_plan(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        plan: Plan<'_>,
    ) -> Uploads {
        use rot_assets::TextureRole;
        let Plan {
            requested,
            sources,
            invalid,
            ..
        } = plan;
        let old_count = self.textures.len();
        self.textures
            .retain(|id, _| sources.contains_key(id.as_str()));
        if self.textures.len() != old_count {
            self.source_generation += 1;
            self.bindings.clear();
        }
        self.bindings.retain(|key, _| requested.contains_key(key));
        self.invalid.retain(|id| invalid.contains(id.as_str()));
        for id in invalid {
            if self.invalid.insert(id.to_owned()) {
                let id = super::authored_asset_id(id);
                eprintln!("Rot Engine texture {id} invalid or over renderer limits; role-specific material fallback");
            }
        }
        let mut uploads = Uploads::default();
        // Terrain normal stacks: kept while a requested binding reads one
        // and its sources are unchanged, otherwise built again.
        let mut wanted = BTreeSet::new();
        let mut rebuilt = BTreeSet::new();
        let mut stale = Vec::new();
        for (key, inputs) in &requested {
            let Some((stack_key, stack_sources)) = stack_request(key, inputs) else {
                continue;
            };
            if !wanted.contains(&stack_key) {
                let identity = stack_sources.map(|source| source.map(Arc::downgrade));
                if !self.stack_current(&stack_key, &stack_sources) {
                    let stack = super::terrain_normals::build(stack_sources);
                    let gpu = GpuTexture::stack(device, queue, &stack);
                    uploads.count += 1;
                    uploads.bytes += gpu.bytes;
                    self.source_generation += 1;
                    self.stacks.insert(stack_key.clone(), (identity, gpu));
                    rebuilt.insert(stack_key.clone());
                }
                wanted.insert(stack_key.clone());
            }
            // A binding made with an older stack is made again.
            if rebuilt.contains(&stack_key) {
                stale.push((*key).clone());
            }
        }
        for key in stale {
            self.bindings.remove(&key);
        }
        self.stacks.retain(|key, _| wanted.contains(key));
        for (id, source) in sources {
            if self.matches(id, source) {
                continue;
            }
            self.bindings.retain(|key, _| {
                key.texture.as_deref() != Some(id)
                    && key.roughness.as_deref() != Some(id)
                    && key.metallic.as_deref() != Some(id)
                    && key.normal.as_deref() != Some(id)
                    && key.emissive.as_deref() != Some(id)
                    && key.occlusion.as_deref() != Some(id)
                    && key.layers.iter().all(|layer| layer.as_deref() != Some(id))
            });
            let gpu = GpuTexture::new(device, queue, source);
            uploads.count += 1;
            uploads.bytes += gpu.bytes;
            self.source_generation += 1;
            self.textures.insert(id.to_owned(), gpu);
        }
        for (key, inputs) in requested {
            if self.bindings.contains_key(key) {
                continue;
            }
            let color = match &key.texture {
                Some(id)
                    if !key.missing
                        && inputs
                            .texture
                            .is_some_and(|source| source.role == TextureRole::BaseColor) =>
                {
                    self.textures
                        .get(id)
                        .map_or(&self.missing.view, |gpu| &gpu.view)
                }
                Some(_) => &self.missing.view,
                None if key.render_texture.is_some() => &self.missing.view,
                None => &self.white.view,
            };
            let sampling = effective_sampling(key.sampling, inputs.texture);
            if let Some(sampler) = self.samplers.get(usize::from(sampling)) {
                self.bindings.insert(
                    key.clone(),
                    self.binding_with_base(device, key, inputs, color, sampler),
                );
            }
        }
        uploads
    }

    fn binding_with_base(
        &self,
        device: &wgpu::Device,
        key: &BindingKey,
        inputs: MaterialTextureInputs<'_>,
        color: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        use rot_assets::TextureRole;
        let roughness = resolve_secondary_view(
            &key.roughness,
            inputs.roughness,
            key.missing_roughness,
            TextureRole::Roughness,
            &self.textures,
            &self.roughness_white,
        );
        let metallic = resolve_secondary_view(
            &key.metallic,
            inputs.metallic,
            key.missing_metallic,
            TextureRole::Metallic,
            &self.textures,
            &self.metallic_white,
        );
        let normal = match stack_request(key, &inputs)
            .and_then(|(stack_key, _)| self.stacks.get(&stack_key))
        {
            Some((_, stack)) => &stack.array_view,
            None => {
                &resolve_secondary(
                    &key.normal,
                    inputs.normal,
                    key.missing_normal,
                    TextureRole::Normal,
                    &self.textures,
                    &self.normal_flat,
                )
                .array_view
            }
        };
        let emissive = resolve_secondary_view(
            &key.emissive,
            inputs.emissive,
            key.missing_emissive,
            TextureRole::Emissive,
            &self.textures,
            &self.emissive_white,
        );
        let occlusion = resolve_secondary_view(
            &key.occlusion,
            inputs.occlusion,
            key.missing_occlusion,
            TextureRole::Occlusion,
            &self.textures,
            &self.occlusion_white,
        );
        // The group holds the buffer; a material without parameters shares one.
        let parameters = if key.parameters == [0; PARAMETER_WORDS] {
            self.no_parameters.clone()
        } else {
            parameter_buffer(device, &key.parameters)
        };
        let layer = |index: usize| {
            resolve_secondary_view(
                &key.layers[index],
                inputs.layers[index],
                key.missing,
                super::terrain_layers::role(inputs.layers[index]),
                &self.textures,
                &self.white,
            )
        };
        Self::binding(
            device,
            &self.layout,
            [
                color,
                roughness,
                metallic,
                normal,
                emissive,
                occlusion,
                layer(0),
                layer(1),
                layer(2),
            ],
            sampler,
            &parameters,
        )
    }

    pub fn camera_binding(
        &self,
        device: &wgpu::Device,
        key: &BindingKey,
        inputs: MaterialTextureInputs<'_>,
        color: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.binding_with_base(
            device,
            key,
            inputs,
            color,
            &self.samplers[usize::from(effective_sampling(key.sampling, inputs.texture))],
        )
    }

    pub fn bind(&self, key: &BindingKey) -> &wgpu::BindGroup {
        if key.render_texture.is_some() {
            if let Some(binding) = self.camera_bindings.get(key) {
                return binding;
            }
        }
        self.bindings.get(key).unwrap_or(&self.missing_bind)
    }

    pub fn fallback_bytes(&self) -> u64 {
        self.white.bytes
            + self.missing.bytes
            + self.roughness_white.bytes
            + self.metallic_white.bytes
            + self.normal_flat.bytes
            + self.emissive_white.bytes
            + self.occlusion_white.bytes
    }

    fn stack_current(
        &self,
        key: &StackKey,
        sources: &[Option<&Arc<rot_assets::Texture>>; 4],
    ) -> bool {
        self.stacks.get(key).is_some_and(|(built, _)| {
            built
                .iter()
                .zip(sources)
                .all(|(old, new)| match (old, new) {
                    (Some(old), Some(new)) => Weak::ptr_eq(old, &Arc::downgrade(new)),
                    (None, None) => true,
                    _ => false,
                })
        })
    }

    pub fn bytes(&self) -> u64 {
        self.fallback_bytes()
            + self.textures.values().map(|gpu| gpu.bytes).sum::<u64>()
            + self.stacks.values().map(|(_, gpu)| gpu.bytes).sum::<u64>()
    }

    /// Each live texture's ID and GPU bytes, for a memory snapshot.
    pub fn texture_bytes(&self) -> impl Iterator<Item = (&str, u64)> {
        self.textures
            .iter()
            .map(|(id, gpu)| (id.as_str(), gpu.bytes))
    }
}

#[cfg(test)]
#[path = "texture_bc_probe.rs"]
mod texture_bc_probe;

#[cfg(test)]
mod sampling_tests {
    use super::*;
    use rot_assets::{TextureEdgeMode, TextureFilterMode, TextureSampling};

    fn texture(sampling: TextureSampling) -> Arc<Texture> {
        Arc::new(Texture {
            role: rot_assets::TextureRole::BaseColor,
            format: TextureFormat::Rgba8Srgb,
            width: 1,
            height: 1,
            mips: vec![rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: vec![255; 4],
            }],
            sampling,
        })
    }

    #[test]
    fn a_users_own_filter_and_edges_win_over_the_textures() {
        const LINEAR_REPEAT: u8 = 1;
        const NEAREST_REPEAT: u8 = 0;
        const LINEAR_CLAMP: u8 = 3;
        const NEAREST_CLAMP: u8 = 2;
        let plain = texture(TextureSampling::default());
        let pixel_clamp = texture(TextureSampling {
            filter: TextureFilterMode::Pixel,
            edges: TextureEdgeMode::Clamp,
        });
        // Nothing set on the texture: every material keeps its own choice.
        for material in 0..4 {
            assert_eq!(effective_sampling(material, Some(&plain)), material);
            assert_eq!(effective_sampling(material, None), material);
        }
        // A default material (Linear, Repeat) follows the texture.
        assert_eq!(
            effective_sampling(LINEAR_REPEAT, Some(&pixel_clamp)),
            NEAREST_CLAMP
        );
        // A material's Nearest or Clamp stays whatever the texture says.
        let smooth_repeat = texture(TextureSampling::default());
        assert_eq!(
            effective_sampling(NEAREST_REPEAT, Some(&smooth_repeat)),
            NEAREST_REPEAT
        );
        assert_eq!(
            effective_sampling(LINEAR_CLAMP, Some(&smooth_repeat)),
            LINEAR_CLAMP
        );
    }

    #[test]
    fn only_atlas_pages_stop_at_a_level() {
        let all = wgpu::SamplerDescriptor::default().lod_max_clamp;
        for sampling in (0..4).chain([RIBBON - 1, RIBBON]) {
            assert_eq!(smallest_level(sampling), all, "sampler {sampling}");
        }
        for levels in 1..=MAX_PAGE_LEVELS {
            for sampling in 0..4 {
                let page = sampling | levels << 2;
                assert_eq!(smallest_level(page), f32::from(levels), "sampler {page}");
            }
        }
    }

    /// A ribbon's texture goes on along it whatever the texture's own Edges,
    /// so that filtering mixes its last column with its first, and never mixes
    /// its top with its bottom.
    #[test]
    fn a_repeating_ribbon_repeats_along_and_clamps_across() {
        for edges in [TextureEdgeMode::Repeat, TextureEdgeMode::Clamp] {
            for (filter, linear) in [
                (TextureFilterMode::Smooth, 1),
                (TextureFilterMode::Pixel, 0),
            ] {
                let texture = texture(TextureSampling { filter, edges });
                let sampling = effective_sampling(RIBBON, Some(&texture));
                assert_eq!(sampling & 1, linear, "the texture's filter stays");
                assert!(sampling < SAMPLERS);
                assert_eq!(
                    addresses(sampling),
                    [wgpu::AddressMode::Repeat, wgpu::AddressMode::ClampToEdge]
                );
            }
        }
    }
}
