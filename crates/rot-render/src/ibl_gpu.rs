//! Procedural or panorama sky backdrop, L2 Spherical Harmonics irradiance, and GPU GGX prefiltering.
use super::lighting_gpu::LightingPacket;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use std::f32::consts::PI;
use wgpu::util::DeviceExt;

pub(super) const IBL_BYTES: u64 = size_of::<IblUniform>() as u64;
pub(super) const CUBE_SIZE: u32 = 64;
pub(super) const CUBE_MIPS: u32 = 5;
const BRDF_SIZE: u32 = 64;

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
pub(super) struct IblUniform {
    /// x: enabled (>0.5), y: show_backdrop (>0.5), z: intensity, w: sun_enabled (>0.5)
    pub params: [f32; 4],
    pub zenith: [f32; 4],
    pub horizon: [f32; 4],
    pub ground: [f32; 4],
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub sh: [[f32; 4]; 9],
    /// rgb: linear fog color, w: mode (0 off, 1 linear, 2 exp, 3 exp2).
    pub fog_color_mode: [f32; 4],
    /// x: start (linear) or density (exp/exp2), y: end, z: height_falloff, w: height.
    pub fog_params: [f32; 4],
    /// x: max_opacity, y: sky_affect, z: shading_mode id (0 Lit, 1..10 debug), w: wireframe_fallback.
    pub fog_extra: [f32; 4],
}

pub(super) fn pack_fog(
    fog: Option<rot_scene::Fog>,
    shading_mode: (f32, f32),
) -> ([f32; 4], [f32; 4], [f32; 4]) {
    let (mode_id, density_or_start, end, height_falloff, height, max_opacity, sky_affect, color) =
        if let Some(fog) = fog {
            let (mode_id, density_or_start) = match fog.mode {
                rot_scene::FogMode::Linear => (1.0, fog.start),
                rot_scene::FogMode::Exponential => (2.0, fog.density),
                rot_scene::FogMode::ExponentialSquared => (3.0, fog.density),
            };
            (
                mode_id,
                density_or_start,
                fog.end,
                fog.height_falloff,
                fog.height,
                fog.max_opacity,
                fog.sky_affect,
                fog.color,
            )
        } else {
            (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, [0.0; 3])
        };
    (
        [color[0], color[1], color[2], mode_id],
        [density_or_start, end, height_falloff, height],
        [max_opacity, sky_affect, shading_mode.0, shading_mode.1],
    )
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BakeUniform {
    zenith: [f32; 4],
    horizon: [f32; 4],
    ground: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    /// x: face index, y: roughness, z: intensity, w: sun_enabled
    params: [f32; 4],
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyCameraUniform {
    inv_view_projection: [f32; 16],
    eye_mode: [f32; 4],
}

/// A resolved HDRI sky: the equirectangular texture and its turn about +Y in degrees.
pub(super) type SkyPanorama = (std::sync::Arc<rot_assets::Texture>, f32);

/// CPU lookup into the panorama mip used for diffuse lighting.
struct PanoramaLookup<'a> {
    mip: &'a rot_assets::TextureMip,
    turns: f32,
    intensity: f32,
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let mantissa = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 => {
            if mantissa == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => (1.0 + mantissa / 1024.0) * 2f32.powi(exponent - 15),
    }
}

/// Equirectangular coordinates shared with `sky.wgsl` and `ibl_bake.wgsl`.
fn panorama_uv(dir: Vec3, turns: f32) -> (f32, f32) {
    let d = dir.normalize_or_zero();
    let u = (d.z.atan2(d.x) / (2.0 * PI) + 0.5 + turns).rem_euclid(1.0);
    let v = d.y.clamp(-1.0, 1.0).acos() / PI;
    (u, v)
}

impl<'a> PanoramaLookup<'a> {
    /// The first level no wider than the diffuse integration grid.
    fn new(texture: &'a rot_assets::Texture, degrees: f32, intensity: f32) -> Option<Self> {
        let mip = texture
            .mips
            .iter()
            .find(|mip| mip.width <= 32)
            .or(texture.mips.last())?;
        (mip.bytes.len() == mip.width as usize * mip.height as usize * 8).then_some(Self {
            mip,
            turns: degrees / 360.0,
            intensity: intensity.max(0.0),
        })
    }

    fn radiance(&self, dir: Vec3) -> Vec3 {
        let (u, v) = panorama_uv(dir, self.turns);
        let x = ((u * self.mip.width as f32) as usize).min(self.mip.width as usize - 1);
        let y = ((v * self.mip.height as f32) as usize).min(self.mip.height as usize - 1);
        let at = (y * self.mip.width as usize + x) * 8;
        let channel = |index: usize| {
            let bits = u16::from_le_bytes([
                self.mip.bytes[at + index * 2],
                self.mip.bytes[at + index * 2 + 1],
            ]);
            let value = half_to_f32(bits);
            if value.is_finite() {
                value.clamp(0.0, 65504.0)
            } else {
                0.0
            }
        };
        Vec3::new(channel(0), channel(1), channel(2)) * self.intensity
    }
}

#[derive(Clone, Copy, PartialEq)]
struct IblKey {
    /// Identity of the uploaded panorama and its rotation bits.
    image: Option<(usize, u32)>,
    sky: rot_scene::Sky,
    sun_enabled: bool,
    sun_dir: [f32; 3],
    sun_color: [f32; 3],
}

impl IblKey {
    fn from_inputs(sky: rot_scene::Sky, lighting: &LightingPacket) -> Self {
        let sun_enabled = lighting.mode_counts[0] != 0 && lighting.mode_counts[2] != 0;
        let sun_dir = if sun_enabled {
            [
                lighting.direction_to_light[0],
                lighting.direction_to_light[1],
                lighting.direction_to_light[2],
            ]
        } else {
            [0.0; 3]
        };
        let sun_color = if sun_enabled {
            [
                lighting.directional_color_intensity[0],
                lighting.directional_color_intensity[1],
                lighting.directional_color_intensity[2],
            ]
        } else {
            [0.0; 3]
        };
        Self {
            image: None,
            sky,
            sun_enabled,
            sun_dir,
            sun_color,
        }
    }

    /// A panorama carries its own sun, so the analytic one is left out.
    fn with_image(sky: rot_scene::Sky, image: &SkyPanorama) -> Self {
        Self {
            image: Some((std::sync::Arc::as_ptr(&image.0) as usize, image.1.to_bits())),
            sky,
            sun_enabled: false,
            sun_dir: [0.0; 3],
            sun_color: [0.0; 3],
        }
    }
}

fn eval_sky_diffuse(dir: Vec3, key: &IblKey) -> Vec3 {
    let d = dir.normalize_or_zero();
    let zenith = Vec3::from_array(key.sky.zenith);
    let horizon = Vec3::from_array(key.sky.horizon);
    let ground = Vec3::from_array(key.sky.ground);
    let color = if d.y >= 0.0 {
        horizon.lerp(zenith, d.y.clamp(0.0, 1.0).powf(0.55))
    } else {
        horizon.lerp(ground, (-d.y).clamp(0.0, 1.0).powf(0.45))
    };
    let mut radiance = color * key.sky.intensity.max(0.0);
    if key.sun_enabled {
        let mu = d
            .dot(Vec3::from_array(key.sun_dir).normalize_or_zero())
            .max(0.0);
        let halo = mu.powi(16) * 0.35 + mu.powi(128) * 1.2;
        radiance += Vec3::from_array(key.sun_color) * halo * key.sky.intensity.max(0.0);
    }
    radiance.clamp(Vec3::ZERO, Vec3::splat(65504.0))
}

pub(crate) fn sh_basis_constants(d: Vec3) -> [f32; 9] {
    // Normalized real spherical harmonics constants Y_lm for l <= 2.
    let y0 = 0.28209479_f32;
    let y1 = 0.48860251_f32;
    let y2_0 = 1.092_548_5_f32;
    let y2_1 = 0.31539157_f32;
    let y2_2 = 0.54627422_f32;
    [
        y0,
        y1 * d.y,
        y1 * d.z,
        y1 * d.x,
        y2_0 * d.x * d.y,
        y2_0 * d.y * d.z,
        y2_1 * (3.0 * d.z * d.z - 1.0),
        y2_0 * d.x * d.z,
        y2_2 * (d.x * d.x - d.y * d.y),
    ]
}

fn integrate_sky_sh(key: &IblKey) -> [[f32; 4]; 9] {
    integrate_sh(|dir| eval_sky_diffuse(dir, key))
}

/// The sky's radiance projected on the nine L2 basis functions, before
/// the cosine convolution: the same projection `prepare` turns into the
/// shader's diffuse sky. Evaluating it with `sh_basis_constants` and
/// averaging over a cosine-weighted hemisphere gives that diffuse term.
pub(crate) fn sky_radiance_sh(
    sky: rot_scene::Sky,
    lighting: &LightingPacket,
    image: Option<&SkyPanorama>,
) -> [Vec3; 9] {
    let lookup = image.and_then(|image| PanoramaLookup::new(&image.0, image.1, sky.intensity));
    match (&lookup, image) {
        (Some(lookup), _) => project_sh(|dir| lookup.radiance(dir)),
        (None, Some(image)) => {
            let key = IblKey::with_image(sky, image);
            project_sh(|dir| eval_sky_diffuse(dir, &key))
        }
        (None, None) => {
            let key = IblKey::from_inputs(sky, lighting);
            project_sh(|dir| eval_sky_diffuse(dir, &key))
        }
    }
}

fn integrate_sh(radiance: impl Fn(Vec3) -> Vec3) -> [[f32; 4]; 9] {
    convolve_sh(project_sh(radiance))
}

fn project_sh(radiance: impl Fn(Vec3) -> Vec3) -> [Vec3; 9] {
    const N_THETA: usize = 16;
    const N_PHI: usize = 32;
    let d_theta = PI / N_THETA as f32;
    let d_phi = 2.0 * PI / N_PHI as f32;
    let mut accum = [Vec3::ZERO; 9];
    for ti in 0..N_THETA {
        let theta = (ti as f32 + 0.5) * d_theta;
        let sin_theta = theta.sin();
        let cos_theta = theta.cos();
        let d_omega = sin_theta * d_theta * d_phi;
        for pi in 0..N_PHI {
            let phi = (pi as f32 + 0.5) * d_phi;
            let dir = Vec3::new(sin_theta * phi.cos(), cos_theta, sin_theta * phi.sin());
            let rad = radiance(dir) * d_omega;
            let basis = sh_basis_constants(dir);
            for k in 0..9 {
                accum[k] += rad * basis[k];
            }
        }
    }
    accum
}

/// Turn radiance projected on the SH basis (each sample weighted by its
/// solid angle) into irradiance coefficients the surface shader evaluates.
/// Light Probes use this too, so probe and sky light are comparable.
pub(crate) fn convolve_sh(accum: [Vec3; 9]) -> [[f32; 4]; 9] {
    // Ramamoorthi cosine convolution coefficients divided by PI: [1, 2/3, 1/4].
    let c0 = 1.0_f32;
    let c1 = 2.0_f32 / 3.0;
    let c2 = 0.25_f32;
    let scale = [
        c0 * 0.28209479,
        c1 * 0.48860251,
        c1 * 0.48860251,
        c1 * 0.48860251,
        c2 * 1.092_548_5,
        c2 * 1.092_548_5,
        c2 * 0.31539157,
        c2 * 1.092_548_5,
        c2 * 0.54627422,
    ];
    let mut out = [[0.0; 4]; 9];
    for k in 0..9 {
        let c = accum[k] * scale[k];
        out[k] = [c.x, c.y, c.z, 0.0];
    }
    out
}

#[cfg(test)]
pub(crate) fn eval_sh_irradiance(sh: &[[f32; 4]; 9], n: Vec3) -> Vec3 {
    let n = n.normalize_or_zero();
    let poly = [
        1.0,
        n.y,
        n.z,
        n.x,
        n.x * n.y,
        n.y * n.z,
        3.0 * n.z * n.z - 1.0,
        n.x * n.z,
        n.x * n.x - n.y * n.y,
    ];
    let mut sum = Vec3::ZERO;
    for k in 0..9 {
        sum += Vec3::new(sh[k][0], sh[k][1], sh[k][2]) * poly[k];
    }
    sum.max(Vec3::ZERO)
}

struct BakedResources {
    _specular_cube: wgpu::Texture,
    specular_view: wgpu::TextureView,
    specular_face_mips: Vec<wgpu::TextureView>,
}

struct BakePipelines {
    bake_layout: wgpu::BindGroupLayout,
    bake_brdf_pipeline: wgpu::RenderPipeline,
    bake_prefilter_pipeline: wgpu::RenderPipeline,
}

struct SkyPipelines {
    camera_layout: wgpu::BindGroupLayout,
    shader: wgpu::ShaderModule,
    /// By whether the target is multisampled.
    pipeline_layouts: std::collections::HashMap<bool, wgpu::PipelineLayout>,
    pipelines: std::collections::HashMap<(wgpu::TextureFormat, u32), wgpu::RenderPipeline>,
}

struct SkyRenderResources {
    camera_buffer: wgpu::Buffer,
    camera_bind: wgpu::BindGroup,
    /// The panorama identity the bind group was built with.
    image: Option<usize>,
    pipeline: wgpu::RenderPipeline,
}

/// The commands of what is drawn once and then kept: the sky's and the
/// probes' blurred cubes, the reflection table and the cookies' pages. They
/// are submitted on their own, before the frame. A frame can be lost after it
/// is encoded, as while a window is resized, and what it had drawn would
/// count as done and stay black.
pub(super) struct Bakes<'a> {
    device: &'a wgpu::Device,
    encoder: Option<wgpu::CommandEncoder>,
}

impl<'a> Bakes<'a> {
    pub fn new(device: &'a wgpu::Device) -> Self {
        Self {
            device,
            encoder: None,
        }
    }

    pub fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.encoder.get_or_insert_with(|| {
            (self.device).create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("environment bakes"),
            })
        })
    }

    /// Nothing in a frame that bakes nothing.
    pub fn submit(self, queue: &wgpu::Queue) {
        if let Some(encoder) = self.encoder {
            queue.submit([encoder.finish()]);
        }
    }
}

pub(super) struct IblGpuShared {
    dummy_cube: wgpu::Texture,
    dummy_cube_view: wgpu::TextureView,
    dummy_lut: wgpu::Texture,
    dummy_lut_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    cookie_sampler: wgpu::Sampler,
    bake: std::sync::OnceLock<BakePipelines>,
    brdf_view: Option<wgpu::TextureView>,
    /// The light shape pages, for views with an Area Light.
    pages: Option<super::light_shapes::Pages>,
    sky: Option<SkyPipelines>,
    panorama_sampler: wgpu::Sampler,
    /// The one uploaded panorama; scenes use a single sky image at a time.
    panorama: Option<(std::sync::Arc<rot_assets::Texture>, wgpu::TextureView)>,
    pub(super) local: super::local_reflections::Cache,
    dummy_local_cube: wgpu::TextureView,
    dummy_local_packets: wgpu::Buffer,
}

impl IblGpuShared {
    /// Upload an `Rgba16Float` equirectangular texture with its mips, once.
    fn panorama_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &std::sync::Arc<rot_assets::Texture>,
    ) -> Option<wgpu::TextureView> {
        if let Some((cached, view)) = &self.panorama {
            if std::sync::Arc::ptr_eq(cached, texture) {
                return Some(view.clone());
            }
        }
        let view = Self::upload_panorama(device, queue, texture, 0)?;
        self.panorama = Some((std::sync::Arc::clone(texture), view.clone()));
        Some(view)
    }

    fn upload_panorama(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &rot_assets::Texture,
        first_level: usize,
    ) -> Option<wgpu::TextureView> {
        let mips = texture.mips.get(first_level..)?;
        let first = mips.first()?;
        let limit = device.limits().max_texture_dimension_2d;
        if texture.format != rot_assets::TextureFormat::Rgba16Float
            || first.width > limit
            || first.height > limit
            || mips
                .iter()
                .any(|mip| mip.bytes.len() != mip.width as usize * mip.height as usize * 8)
        {
            return None;
        }
        let gpu = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky panorama"),
            size: wgpu::Extent3d {
                width: first.width,
                height: first.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, mip) in mips.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &gpu,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &mip.bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(mip.width * 8),
                    rows_per_image: Some(mip.height),
                },
                wgpu::Extent3d {
                    width: mip.width,
                    height: mip.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        Some(gpu.create_view(&Default::default()))
    }
}

pub(super) struct IblGpu {
    _dummy_cube: wgpu::Texture,
    dummy_cube_view: wgpu::TextureView,
    _dummy_lut: wgpu::Texture,
    dummy_lut_view: wgpu::TextureView,
    dummy_lut_array: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
    /// Repeats a cookie and blends its mips.
    pub cookie_sampler: wgpu::Sampler,
    pub uniform_buffer: wgpu::Buffer,
    current_uniform: IblUniform,
    brdf_view: Option<wgpu::TextureView>,
    /// The same table as the lighting group binds it.
    brdf_array: Option<wgpu::TextureView>,
    /// The light shape pages, while the view draws with them.
    pages: Option<wgpu::TextureView>,
    pub(super) local: super::local_reflections::View,
    pub(super) light: super::light_probes::View,
    /// Static scenery's baked lighting.
    pub(super) static_light: super::static_light::View,
    /// The view mirrors its own picture, which needs the same table without
    /// a sky too.
    pub(super) mirrors: bool,
    baked: Option<BakedResources>,
    sky_render: Option<SkyRenderResources>,
    last_key: Option<IblKey>,
    /// The panorama the current key was baked from.
    panorama: Option<(usize, wgpu::TextureView)>,
}

impl IblGpu {
    pub fn shared(device: &wgpu::Device, queue: &wgpu::Queue) -> IblGpuShared {
        let dummy_cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ibl dummy cube"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let zero_cube = [0u8; 6 * 8];
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &dummy_cube,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &zero_cube,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 6,
            },
        );
        let dummy_cube_view = dummy_cube.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });

        let dummy_local_cube = dummy_cube.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let dummy_local_packets = super::local_reflections::View::dummy_packets(device);

        let dummy_lut = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ibl dummy brdf lut"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &dummy_lut,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0u8; 8],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(8),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let dummy_lut_view = dummy_lut.create_view(&Default::default());

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ibl trilinear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let panorama_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("sky panorama sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        IblGpuShared {
            dummy_cube,
            dummy_cube_view,
            dummy_lut,
            dummy_lut_view,
            sampler,
            cookie_sampler: super::light_shapes::cookie_sampler(device),
            bake: std::sync::OnceLock::new(),
            brdf_view: None,
            pages: None,
            sky: None,
            panorama_sampler,
            panorama: None,
            local: Default::default(),
            dummy_local_cube,
            dummy_local_packets,
        }
    }
    pub fn new_view(device: &wgpu::Device, shared: &IblGpuShared) -> Self {
        let dummy_cube = shared.dummy_cube.clone();
        let dummy_cube_view = shared.dummy_cube_view.clone();
        let dummy_lut = shared.dummy_lut.clone();
        let dummy_lut_view = shared.dummy_lut_view.clone();
        let sampler = shared.sampler.clone();
        let current_uniform = IblUniform::zeroed();
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ibl uniform"),
            contents: bytemuck::bytes_of(&current_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            _dummy_cube: dummy_cube,
            dummy_cube_view,
            dummy_lut_array: super::light_shapes::array_view(&dummy_lut),
            _dummy_lut: dummy_lut,
            dummy_lut_view,
            sampler,
            cookie_sampler: shared.cookie_sampler.clone(),
            uniform_buffer,
            current_uniform,
            brdf_view: None,
            brdf_array: None,
            pages: None,
            local: super::local_reflections::View::new(
                shared.dummy_local_cube.clone(),
                shared.dummy_local_packets.clone(),
            ),
            light: super::light_probes::View::new(shared.dummy_local_packets.clone()),
            static_light: super::static_light::View::new(shared.dummy_local_packets.clone()),
            mirrors: false,
            baked: None,
            sky_render: None,
            last_key: None,
            panorama: None,
        }
    }

    pub fn cube_view(&self) -> &wgpu::TextureView {
        self.baked
            .as_ref()
            .map_or(&self.dummy_cube_view, |baked| &baked.specular_view)
    }

    /// Binding 2 of the lighting group: the light shape pages while the view
    /// draws with them, else the sky's table alone.
    pub fn lut_view(&self) -> &wgpu::TextureView {
        self.pages
            .as_ref()
            .or(self.brdf_array.as_ref())
            .unwrap_or(&self.dummy_lut_array)
    }

    /// Bind the light shape pages with these cookies on them, or with None
    /// let the pages go.
    pub fn prepare_pages(
        &mut self,
        shared: &mut IblGpuShared,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bakes: &mut Bakes<'_>,
        cookies: Option<&[std::sync::Arc<rot_assets::Texture>]>,
    ) -> super::light_shapes::Prepared {
        let mut prepared = super::light_shapes::Prepared::default();
        let pages = cookies.map(|cookies| {
            let pages = shared
                .pages
                .get_or_insert_with(|| super::light_shapes::Pages::new(device, queue, 0));
            let table = self.brdf_view.as_ref().unwrap_or(&self.dummy_lut_view);
            prepared = pages.prepare(device, queue, bakes, table, cookies);
            pages.view().clone()
        });
        prepared.binding = self.pages != pages;
        self.pages = pages;
        prepared
    }

    fn bake_pipelines(device: &wgpu::Device) -> BakePipelines {
        let shader = device.create_shader_module(wgpu::include_wgsl!("ibl_bake.wgsl"));
        let bake_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ibl bake params layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<BakeUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ibl bake pipeline layout"),
            bind_group_layouts: &[Some(&bake_layout)],
            immediate_size: 0,
        });
        let make_pipeline = |label: &str, fs_entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs_entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let bake_brdf_pipeline = make_pipeline("ibl bake brdf lut", "fs_brdf_lut");
        let bake_prefilter_pipeline = make_pipeline("ibl bake specular cube", "fs_prefilter");

        BakePipelines {
            bake_layout,
            bake_brdf_pipeline,
            bake_prefilter_pipeline,
        }
    }

    fn ensure_baked(&mut self, device: &wgpu::Device) -> bool {
        if self.baked.is_some() {
            return false;
        }
        let specular_cube = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ibl specular cubemap"),
            size: wgpu::Extent3d {
                width: CUBE_SIZE,
                height: CUBE_SIZE,
                depth_or_array_layers: 6,
            },
            mip_level_count: CUBE_MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let specular_view = specular_cube.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let mut specular_face_mips = Vec::with_capacity((6 * CUBE_MIPS) as usize);
        for mip in 0..CUBE_MIPS {
            for face in 0..6 {
                specular_face_mips.push(specular_cube.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_mip_level: mip,
                    mip_level_count: Some(1),
                    base_array_layer: face,
                    array_layer_count: Some(1),
                    ..Default::default()
                }));
            }
        }

        self.baked = Some(BakedResources {
            _specular_cube: specular_cube,
            specular_view,
            specular_face_mips,
        });
        true
    }

    fn ensure_brdf(
        &mut self,
        shared: &mut IblGpuShared,
        device: &wgpu::Device,
        bakes: &mut Bakes<'_>,
        debugger: Option<&mut crate::frame_debugger::Builder>,
    ) -> bool {
        use crate::frame_debugger::{Pass, Preview};
        if self.brdf_view.is_some() {
            return false;
        }
        let pipelines = shared.bake.get_or_init(|| Self::bake_pipelines(device));
        if shared.brdf_view.is_none() {
            let brdf_lut = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ibl brdf integration lut"),
                size: wgpu::Extent3d {
                    width: BRDF_SIZE,
                    height: BRDF_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let brdf_view = brdf_lut.create_view(&Default::default());

            let encoder = bakes.encoder();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ibl brdf lut bake pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &brdf_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let zero_params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ibl brdf dummy params"),
                contents: bytemuck::bytes_of(&BakeUniform::zeroed()),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ibl brdf params bind"),
                layout: &pipelines.bake_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: zero_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&shared.dummy_lut_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&shared.panorama_sampler),
                    },
                ],
            });
            pass.set_pipeline(&pipelines.bake_brdf_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            if let Some(debugger) = debugger {
                debugger.fullscreen(
                    device,
                    encoder,
                    Pass::Brdf,
                    [BRDF_SIZE; 2],
                    &brdf_view,
                    Preview::Color,
                );
            }
            shared.brdf_view = Some(brdf_view);
        }

        self.brdf_view = shared.brdf_view.clone();
        self.brdf_array = self
            .brdf_view
            .as_ref()
            .map(|view| super::light_shapes::array_view(view.texture()));
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn prefilter(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pipelines: &BakePipelines,
        panorama_sampler: &wgpu::Sampler,
        panorama_view: &wgpu::TextureView,
        mut params: BakeUniform,
        mut target: impl FnMut(u32, u32) -> wgpu::TextureView,
        mut debugger: Option<&mut crate::frame_debugger::Builder>,
    ) {
        use crate::frame_debugger::{Pass, Preview};
        for mip in 0..CUBE_MIPS {
            let roughness = mip as f32 / (CUBE_MIPS - 1) as f32;
            for face in 0..6 {
                params.params[0] = face as f32;
                params.params[1] = roughness;
                let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("ibl prefilter params"),
                    contents: bytemuck::bytes_of(&params),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("ibl prefilter params bind"),
                    layout: &pipelines.bake_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(panorama_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(panorama_sampler),
                        },
                    ],
                });
                let view = target(mip, face);
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("ibl prefilter cubemap pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&pipelines.bake_prefilter_pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..3, 0..1);
                drop(pass);
                if let Some(debugger) = debugger.as_deref_mut() {
                    let edge = view.texture().width() >> mip;
                    debugger.fullscreen(
                        device,
                        encoder,
                        Pass::Environment { mip, face },
                        [edge; 2],
                        &view,
                        Preview::Color,
                    );
                }
            }
        }
    }

    pub(super) fn prepare_local_maps(
        shared: &mut IblGpuShared,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bakes: &mut Bakes<'_>,
        frame: u64,
        images: &[std::sync::Arc<rot_assets::Texture>],
    ) -> Vec<Option<u32>> {
        shared
            .local
            .admit(device, frame, images, |source, first, atlas, slot| {
                // Upload the bounded source mip and its smaller levels, retaining HDR.
                let Some(panorama) = IblGpuShared::upload_panorama(device, queue, source, first)
                else {
                    return false;
                };
                let pipelines = shared.bake.get_or_init(|| Self::bake_pipelines(device));
                let mut params = BakeUniform::zeroed();
                params.zenith[3] = 1.0;
                // Bake past each face edge to retain bilinear filtering across
                // the array layers, including at the coarsest 4×4 level.
                params.sun_dir[3] = 1.0 / 3.0;
                params.params[2] = 1.0;
                Self::prefilter(
                    device,
                    bakes.encoder(),
                    pipelines,
                    &shared.panorama_sampler,
                    &panorama,
                    params,
                    |mip, face| {
                        atlas.create_view(&wgpu::TextureViewDescriptor {
                            dimension: Some(wgpu::TextureViewDimension::D2),
                            base_mip_level: mip,
                            mip_level_count: Some(1),
                            base_array_layer: slot * 6 + face,
                            array_layer_count: Some(1),
                            ..Default::default()
                        })
                    },
                    None,
                );
                true
            })
    }

    /// Returns `true` if texture views switched from dummy to baked (caller must rebuild @group(2) bind group).
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        shared: &mut IblGpuShared,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bakes: &mut Bakes<'_>,
        environment: (Option<rot_scene::Sky>, Option<rot_scene::Fog>),
        image: Option<&SkyPanorama>,
        shading_mode: (f32, f32),
        lighting: &LightingPacket,
        mut debugger: Option<&mut crate::frame_debugger::Builder>,
    ) -> bool {
        let (sky, fog) = environment;
        let (fog_color_mode, fog_params, fog_extra) = pack_fog(fog, shading_mode);
        let local_flag = f32::from(u8::from(self.local.enabled));
        let brdf_upgraded =
            (sky.is_some() || self.local.enabled || self.light.enabled || self.mirrors)
                && self.ensure_brdf(shared, device, bakes, debugger.as_deref_mut());
        let Some(sky) = sky else {
            // Keep cached sky data ready for a later re-enable. The shader
            // gates backdrop, diffuse SH and global specular independently.
            let mut off = self.current_uniform;
            off.params[0] = 0.0;
            off.params[1] = 0.0;
            off.ground[3] = local_flag;
            off.fog_color_mode = fog_color_mode;
            off.fog_params = fog_params;
            off.fog_extra = fog_extra;
            if self.current_uniform != off {
                queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&off));
                self.current_uniform = off;
            }
            return brdf_upgraded;
        };

        // A texture the GPU cannot take falls back to the sky's own colors.
        let image = image.and_then(|image| {
            let view = shared.panorama_view(device, queue, &image.0)?;
            Some((image, view))
        });
        let views_upgraded = self.ensure_baked(device) || brdf_upgraded;
        let pipelines = shared.bake.get_or_init(|| Self::bake_pipelines(device));
        let panorama_sampler = &shared.panorama_sampler;
        let dummy_panorama = &shared.dummy_lut_view;
        let key = match &image {
            Some((image, _)) => IblKey::with_image(sky, image),
            None => IblKey::from_inputs(sky, lighting),
        };
        let baked = self.baked.as_mut().expect("ensured baked");

        if self.last_key.as_ref() != Some(&key) {
            let lookup = image
                .as_ref()
                .and_then(|(image, _)| PanoramaLookup::new(&image.0, image.1, sky.intensity));
            let sh = match &lookup {
                Some(lookup) => integrate_sh(|dir| lookup.radiance(dir)),
                None => integrate_sky_sh(&key),
            };
            let (image_flag, turns) = image
                .as_ref()
                .map_or((0.0, 0.0), |(image, _)| (1.0, image.1 / 360.0));
            self.panorama = image
                .as_ref()
                .map(|(_, view)| (key.image.expect("panorama key").0, view.clone()));
            let panorama_view = image.as_ref().map_or(dummy_panorama, |(_, view)| view);
            let next_uniform = IblUniform {
                params: [
                    1.0,
                    f32::from(u8::from(sky.show_backdrop)),
                    sky.intensity,
                    f32::from(u8::from(key.sun_enabled)),
                ],
                // w: 1 when a panorama replaces the colors; horizon.w: its turn about +Y.
                zenith: [sky.zenith[0], sky.zenith[1], sky.zenith[2], image_flag],
                horizon: [sky.horizon[0], sky.horizon[1], sky.horizon[2], turns],
                ground: [sky.ground[0], sky.ground[1], sky.ground[2], local_flag],
                sun_dir: [key.sun_dir[0], key.sun_dir[1], key.sun_dir[2], 0.0],
                sun_color: [key.sun_color[0], key.sun_color[1], key.sun_color[2], 0.0],
                sh,
                fog_color_mode,
                fog_params,
                fog_extra,
            };
            queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&next_uniform));
            self.current_uniform = next_uniform;

            Self::prefilter(
                device,
                bakes.encoder(),
                pipelines,
                panorama_sampler,
                panorama_view,
                BakeUniform {
                    zenith: next_uniform.zenith,
                    horizon: next_uniform.horizon,
                    ground: next_uniform.ground,
                    sun_dir: next_uniform.sun_dir,
                    sun_color: next_uniform.sun_color,
                    params: [
                        0.0,
                        0.0,
                        sky.intensity,
                        f32::from(u8::from(key.sun_enabled)),
                    ],
                },
                |mip, face| baked.specular_face_mips[(mip * 6 + face) as usize].clone(),
                debugger,
            );
            self.last_key = Some(key);
        } else {
            let show = f32::from(u8::from(sky.show_backdrop));
            let mut next = self.current_uniform;
            next.params[0] = 1.0;
            next.params[1] = show;
            next.ground[3] = local_flag;
            next.fog_color_mode = fog_color_mode;
            next.fog_params = fog_params;
            next.fog_extra = fog_extra;
            if self.current_uniform != next {
                self.current_uniform = next;
                queue.write_buffer(
                    &self.uniform_buffer,
                    0,
                    bytemuck::bytes_of(&self.current_uniform),
                );
            }
        }

        views_upgraded
    }

    pub fn prepare_sky_draw(
        &mut self,
        shared: &mut IblGpuShared,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lighting_layout: &wgpu::BindGroupLayout,
        target: (wgpu::TextureFormat, u32),
        camera: ([f32; 16], [f32; 4]),
    ) {
        let (format, samples) = target;
        let (inv_view_projection, eye_mode) = camera;
        let shared_sampler = shared.panorama_sampler.clone();
        let sky = shared.sky.get_or_insert_with(|| {
            let shader = device.create_shader_module(wgpu::include_wgsl!("sky.wgsl"));
            let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("sky camera uniform layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                size_of::<SkyCameraUniform>() as u64
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
            SkyPipelines {
                camera_layout,
                shader,
                pipeline_layouts: Default::default(),
                pipelines: Default::default(),
            }
        });
        // The lighting group's layout differs between single-sample and
        // multisampled targets (its scene depth binding).
        let pipeline_layout = sky
            .pipeline_layouts
            .entry(samples > 1)
            .or_insert_with(|| {
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("sky backdrop pipeline layout"),
                    bind_group_layouts: &[Some(&sky.camera_layout), Some(lighting_layout)],
                    immediate_size: 0,
                })
            })
            .clone();
        let create_sky_pipeline = |target_format: wgpu::TextureFormat, sample_count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Rot Engine procedural sky backdrop"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &sky.shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &sky.shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(target_format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: sample_count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };

        let pipeline = sky
            .pipelines
            .entry(target)
            .or_insert_with(|| create_sky_pipeline(format, samples))
            .clone();
        let image = self.panorama.as_ref().map(|(id, _)| *id);
        let panorama_view = self
            .panorama
            .as_ref()
            .map_or(&self.dummy_lut_view, |(_, view)| view);
        let bind = |camera_buffer: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sky camera bind"),
                layout: &sky.camera_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: camera_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(panorama_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&shared_sampler),
                    },
                ],
            })
        };
        let render = self.sky_render.get_or_insert_with(|| {
            let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sky camera uniform"),
                size: size_of::<SkyCameraUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let camera_bind = bind(&camera_buffer);
            SkyRenderResources {
                camera_buffer,
                camera_bind,
                image,
                pipeline: pipeline.clone(),
            }
        });
        if render.image != image {
            render.camera_bind = bind(&render.camera_buffer);
            render.image = image;
        }
        render.pipeline = pipeline;
        let camera_packet = SkyCameraUniform {
            inv_view_projection,
            eye_mode,
        };
        queue.write_buffer(&render.camera_buffer, 0, bytemuck::bytes_of(&camera_packet));
    }

    pub fn render_sky<'pass>(
        &'pass self,
        pass: &mut wgpu::RenderPass<'pass>,
        lighting_bind: &'pass wgpu::BindGroup,
    ) {
        let Some(render) = &self.sky_render else {
            return;
        };
        pass.set_pipeline(&render.pipeline);
        pass.set_bind_group(0, &render.camera_bind, &[]);
        pass.set_bind_group(1, lighting_bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sh_irradiance_integrates_uniform_white_sky_accurately() {
        let key = IblKey {
            image: None,
            sky: rot_scene::Sky {
                zenith: [1.0, 1.0, 1.0],
                horizon: [1.0, 1.0, 1.0],
                ground: [1.0, 1.0, 1.0],
                intensity: 1.0,
                show_backdrop: true,
            },
            sun_enabled: false,
            sun_dir: [0.0; 3],
            sun_color: [0.0; 3],
        };
        let sh = integrate_sky_sh(&key);
        for n in [
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Z,
            Vec3::NEG_Z,
            Vec3::new(1.0, 1.0, 1.0),
        ] {
            let e = eval_sh_irradiance(&sh, n);
            assert!(
                (e - Vec3::ONE).abs().max_element() < 0.02,
                "uniform white sky irradiance at {n:?} was {e:?}"
            );
        }
    }

    #[test]
    fn light_probe_projection_of_a_white_cube_matches_the_uniform_sky() {
        let key = IblKey {
            image: None,
            sky: rot_scene::Sky {
                zenith: [1.0, 1.0, 1.0],
                horizon: [1.0, 1.0, 1.0],
                ground: [1.0, 1.0, 1.0],
                intensity: 1.0,
                show_backdrop: true,
            },
            sun_enabled: false,
            sun_dir: [0.0; 3],
            sun_color: [0.0; 3],
        };
        let sky = integrate_sky_sh(&key);
        let probe =
            crate::probe_capture::irradiance_sh(&crate::probe_capture::uniform_faces(Vec3::ONE));
        for (k, (sky, probe)) in sky.iter().zip(probe).enumerate() {
            for channel in 0..3 {
                assert!(
                    (sky[channel] - probe[channel]).abs() < 0.01,
                    "coefficient {k}: sky {sky:?}, probe {probe:?}"
                );
            }
        }
    }

    #[test]
    fn sh_irradiance_distinguishes_bright_zenith_from_dark_ground() {
        let key = IblKey {
            image: None,
            sky: rot_scene::Sky {
                zenith: [0.2, 0.5, 1.0],
                horizon: [0.2, 0.3, 0.5],
                ground: [0.02, 0.02, 0.02],
                intensity: 1.0,
                show_backdrop: true,
            },
            sun_enabled: false,
            sun_dir: [0.0; 3],
            sun_color: [0.0; 3],
        };
        let sh = integrate_sky_sh(&key);
        let up = eval_sh_irradiance(&sh, Vec3::Y);
        let down = eval_sh_irradiance(&sh, Vec3::NEG_Y);
        assert!(up.z > down.z * 2.0, "up={up:?} down={down:?}");
    }

    #[ignore = "requires GPU Vulkan adapter"]
    #[test]
    fn atmospheric_fog_gpu_probe() {
        use super::super::*;
        use crate::lighting_gpu::PackedLighting;
        use crate::material_gpu::BindingKey;
        use glam::{Mat4, Quat, Vec3};
        use rot_scene::{
            AlphaMode, Ambient, BackgroundColor, DisplayProfile, Fog, FogMode, Light, Lighting, Sky,
        };
        use std::collections::BTreeMap;

        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
        configure_setup(&mut setup);
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("Vulkan adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
                .expect("Vulkan device");
        let (device, queue) = (&device, &queue);
        let mut r = Resources::new(device, queue, COLOR, 1);
        r.enable_hdr(device, 1);
        let mut resources = egui_wgpu::CallbackResources::default();
        resources.insert(r);
        let context = egui::Context::default();

        let width = 320_u32;
        let height = 240_u32;

        let mut lights = BTreeMap::new();
        let mut sun = Light::directional(None);
        sun.intensity = 3.0;
        sun.transform.rotation = [-std::f32::consts::FRAC_PI_4, 0.0, 0.0];
        lights.insert("sun".into(), sun);
        let packed = PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [1.0; 3],
                intensity: 0.4,
            },
            lights,
        })
        .unwrap();

        let make_box = |pos: Vec3, scale: Vec3| Instance {
            model: Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, pos)
                .to_cols_array_2d(),
            normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
            color: [1.; 4],
            base_color: [1.0, 0.05, 0.05, 0.],
            response: [1., 0.9, 0., 0.],
            emission_color: [0.; 4],
            uv_transform: [1., 1., 0., 0.],
            pbr_params: [0., 1., 1., 1.],
            pbr_maps: [0., 0., 0., -1.0],
        };
        let opaque_group = |instances: Vec<Instance>| {
            let count = instances.len() as u32;
            DrawGroup {
                alpha_mode: AlphaMode::Opaque,
                double_sided: false,
                key: None,
                primitive: None,
                binding: BindingKey::default(),
                texture: None,
                roughness: None,
                metallic: None,
                normal: None,
                emissive: None,
                occlusion: None,
                layers: Default::default(),
                layer_normals: Default::default(),
                lod_bounds: None,
                occluder_hint: Default::default(),
                mesh: None,
                range: 0..count,
                visible_range: 0..count,
                instances,
                casts_shadows: true,
                fade: Default::default(),
                terrain: None,
            }
        };
        let render = |resources: &mut egui_wgpu::CallbackResources,
                      view: Mat4,
                      proj: Mat4,
                      eye: Vec3,
                      sky: Option<Sky>,
                      fog: Option<Fog>,
                      groups: Vec<DrawGroup>| {
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            let cb = SceneCallback {
                motion: None,
                flares: None,
                underwater: None,
                velocity: None,
                particles: None,
                background: Some(BackgroundColor::new([0.05, 0.05, 0.08]).unwrap()),
                skin_matrices: Vec::new(),
                sky,
                sky_image: None,
                reflection_probes: Default::default(),
                light_probes: Default::default(),
                baked_lighting: Default::default(),
                fog,
                post_process: None,
                post_extras: Default::default(),
                shading_mode: ShadingMode::Lit,
                screen_color: None,
                camera: (proj * view).to_cols_array(),
                inv_camera: (proj * view).inverse().to_cols_array(),
                cluster_camera: ClusterCamera::from_matrices(view, proj),
                camera_view: view.to_cols_array(),
                camera_projection: proj.to_cols_array(),
                show_editor_grid: false,
                camera_eye_mode: eye.extend(1.0).to_array(),
                display: DisplayProfile::SurfaceHdr { exposure_stops: 0. },
                lighting: packed.clone(),
                groups,
                size: egui::vec2(width as f32, height as f32),
                cpu_us: 0.,
                culled_objects: 0,
                shadow: None,
                context: context.clone(),
                receipt: FrameReceipt::default(),
                prepared: std::sync::atomic::AtomicBool::new(false),
                debug_lines: None,
                quality: Default::default(),
                fixed_size: None,
                shadow_distance: None,
                wind: [0.0; 4],
            };
            selection_probe::render_sized(device, queue, resources, &cb, COLOR, [width, height])
        };
        let sample = |bytes: &[u8], vp: Mat4, world: Vec3| -> [u8; 3] {
            let clip = vp * world.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(
                ndc.x.abs() <= 0.99 && ndc.y.abs() <= 0.99 && ndc.z >= 0.0 && ndc.z <= 1.0,
                "world {world:?} out of view: ndc={ndc:?}"
            );
            let px = ((ndc.x * 0.5 + 0.5) * width as f32).clamp(0.0, (width - 1) as f32) as usize;
            let py = ((0.5 - ndc.y * 0.5) * height as f32).clamp(0.0, (height - 1) as f32) as usize;
            let off = (py * width as usize + px) * 4;
            [bytes[off], bytes[off + 1], bytes[off + 2]]
        };

        // A. Linear fog: near clear red -> mid blend -> far fog color, then disabled restores far red.
        let eye_a = Vec3::new(0.0, 2.0, 10.0);
        let view_a = Mat4::look_at_rh(eye_a, Vec3::new(0.0, 2.0, -40.0), Vec3::Y);
        let proj_a = Mat4::perspective_rh(
            50.0_f32.to_radians(),
            width as f32 / height as f32,
            0.5,
            200.0,
        );
        let vp_a = proj_a * view_a;
        let make_boxes_a = || {
            vec![opaque_group(vec![
                make_box(Vec3::new(-1.2, 2.0, 4.0), Vec3::splat(0.6)),
                make_box(Vec3::new(0.0, 2.0, -10.0), Vec3::splat(1.8)),
                make_box(Vec3::new(4.0, 2.0, -32.0), Vec3::splat(3.5)),
            ])]
        };
        let linear_fog = Fog {
            mode: FogMode::Linear,
            color: [0.05, 0.25, 0.85],
            start: 10.0,
            end: 30.0,
            max_opacity: 1.0,
            ..Fog::linear_distance()
        };
        let img_a = render(
            &mut resources,
            view_a,
            proj_a,
            eye_a,
            None,
            Some(linear_fog),
            make_boxes_a(),
        );
        let p_near = sample(&img_a, vp_a, Vec3::new(-1.2, 2.0, 4.3));
        let p_mid = sample(&img_a, vp_a, Vec3::new(0.0, 2.0, -9.1));
        let p_far = sample(&img_a, vp_a, Vec3::new(4.0, 2.0, -30.25));
        assert!(
            i32::from(p_near[0]) > i32::from(p_near[2]) + 80,
            "near box before start must stay red: {p_near:?}"
        );
        assert!(
            i32::from(p_far[2]) > i32::from(p_far[0]) + 100,
            "far box past end must take blue fog: {p_far:?}"
        );
        assert!(
            i32::from(p_mid[2]) > i32::from(p_near[2]) + 40
                && i32::from(p_mid[0]) > i32::from(p_far[0]) + 30,
            "mid box must transition smoothly: near={p_near:?} mid={p_mid:?} far={p_far:?}"
        );

        let img_off = render(
            &mut resources,
            view_a,
            proj_a,
            eye_a,
            None,
            None,
            make_boxes_a(),
        );
        let p_far_off = sample(&img_off, vp_a, Vec3::new(4.0, 2.0, -30.25));
        assert!(
            i32::from(p_far_off[0]) > i32::from(p_far_off[2]) + 80,
            "disabling fog must restore red on far box: {p_far_off:?}"
        );

        // B. Exponential height fog: low elevation box at z=-25 heavily fogged vs high elevation clearer.
        let eye_b = Vec3::new(0.0, 5.0, 10.0);
        let view_b = Mat4::look_at_rh(eye_b, Vec3::new(0.0, 5.0, -25.0), Vec3::Y);
        let proj_b = Mat4::perspective_rh(
            55.0_f32.to_radians(),
            width as f32 / height as f32,
            0.5,
            200.0,
        );
        let vp_b = proj_b * view_b;
        let groups_b = vec![opaque_group(vec![
            make_box(Vec3::new(-3.5, -2.0, -25.0), Vec3::splat(3.0)),
            make_box(Vec3::new(3.5, 12.0, -25.0), Vec3::splat(3.0)),
        ])];
        let height_fog = Fog {
            mode: FogMode::Exponential,
            color: [0.05, 0.30, 0.85],
            density: 0.14,
            height: 0.0,
            height_falloff: 0.7,
            max_opacity: 1.0,
            ..Fog::mist()
        };
        let img_b = render(
            &mut resources,
            view_b,
            proj_b,
            eye_b,
            None,
            Some(height_fog),
            groups_b,
        );
        let low = sample(&img_b, vp_b, Vec3::new(-3.5, -2.0, -23.5));
        let high = sample(&img_b, vp_b, Vec3::new(3.5, 12.0, -23.5));
        assert!(
            i32::from(high[0]) > i32::from(low[0]) + 60
                && i32::from(low[2]) > i32::from(high[2]) + 60,
            "height fog must obscure low elevation more than high: low={low:?} high={high:?}"
        );

        // C. Sky backdrop horizon fog blend leaves zenith sky blue while fogging horizon orange-red.
        let eye_c = Vec3::new(0.0, 2.0, 0.0);
        let view_c = Mat4::look_at_rh(eye_c, Vec3::new(0.0, 4.0, -10.0), Vec3::Y);
        let proj_c = Mat4::perspective_rh(
            60.0_f32.to_radians(),
            width as f32 / height as f32,
            0.5,
            200.0,
        );
        let vp_c = proj_c * view_c;
        let sky = Sky::daylight();
        let img_sky_clear = render(
            &mut resources,
            view_c,
            proj_c,
            eye_c,
            Some(sky),
            None,
            vec![],
        );
        let horizon_clear = sample(&img_sky_clear, vp_c, Vec3::new(0.0, 2.1, -10.0));
        let sky_fog = Fog {
            mode: FogMode::Exponential,
            color: [0.95, 0.15, 0.05],
            sky_affect: 0.95,
            max_opacity: 1.0,
            ..Fog::mist()
        };
        let img_sky_fog = render(
            &mut resources,
            view_c,
            proj_c,
            eye_c,
            Some(sky),
            Some(sky_fog),
            vec![],
        );
        let horizon_fog = sample(&img_sky_fog, vp_c, Vec3::new(0.0, 2.1, -10.0));
        let zenith_fog = sample(&img_sky_fog, vp_c, Vec3::new(0.0, 7.2, -10.0));
        assert!(
            // The clear horizon is already bright red (186), so +80 was
            // unreachable (max 255); a red-orange fog adds ~50 red and removes
            // over 100 of green and blue.
            i32::from(horizon_fog[0]) > i32::from(horizon_clear[0]) + 40
                && i32::from(horizon_fog[1]) + 80 < i32::from(horizon_clear[1])
                && i32::from(horizon_fog[2]) + 100 < i32::from(horizon_clear[2]),
            "sky horizon must blend toward fog color: clear={horizon_clear:?} fog={horizon_fog:?}"
        );
        assert!(
            i32::from(zenith_fog[2]) > i32::from(zenith_fog[0]) + 40,
            "sky zenith must stay blue above horizon fog: zenith={zenith_fog:?}"
        );

        eprintln!(
            "GPU probe: atmospheric_fog_gpu_probe passed (linear near={p_near:?} mid={p_mid:?} far={p_far:?}; height low={low:?} high={high:?}; sky horizon={horizon_fog:?} zenith={zenith_fog:?})"
        );
    }

    fn half_bits(value: f32) -> [u8; 2] {
        // Exact for the powers of two the tests use.
        let table = [
            (0.0, 0u16),
            (0.25, 0x3400),
            (0.5, 0x3800),
            (1.0, 0x3c00),
            (2.0, 0x4000),
            (4.0, 0x4400),
        ];
        let bits = table
            .iter()
            .find(|(listed, _)| *listed == value)
            .unwrap_or_else(|| panic!("no half encoding listed for {value}"))
            .1;
        bits.to_le_bytes()
    }

    /// 4 x 2 panorama: a red, green, blue and white column above a black ground.
    fn test_panorama() -> std::sync::Arc<rot_assets::Texture> {
        let level = |width: u32, height: u32, texels: &[[f32; 3]]| rot_assets::TextureMip {
            width,
            height,
            bytes: texels
                .iter()
                .flat_map(|rgb| {
                    rgb.iter()
                        .chain(&[1.0])
                        .flat_map(|value| half_bits(*value))
                        .collect::<Vec<_>>()
                })
                .collect(),
        };
        let black = [0.0; 3];
        std::sync::Arc::new(rot_assets::Texture {
            sampling: Default::default(),
            role: rot_assets::TextureRole::BaseColor,
            format: rot_assets::TextureFormat::Rgba16Float,
            width: 4,
            height: 2,
            mips: vec![
                level(
                    4,
                    2,
                    &[
                        [4.0, 0.0, 0.0],
                        [0.0, 4.0, 0.0],
                        [0.0, 0.0, 4.0],
                        [4.0, 4.0, 4.0],
                        black,
                        black,
                        black,
                        black,
                    ],
                ),
                level(2, 1, &[[1.0, 1.0, 0.0], [1.0, 1.0, 2.0]]),
                level(1, 1, &[[1.0, 1.0, 1.0]]),
            ],
        })
    }

    #[test]
    fn half_floats_and_panorama_directions_decode() {
        for value in [0.0, 0.25, 0.5, 1.0, 2.0, 4.0] {
            assert_eq!(half_to_f32(u16::from_le_bytes(half_bits(value))), value);
        }
        assert_eq!(half_to_f32(0x7c00), f32::INFINITY);
        assert!(half_to_f32(0x7e00).is_nan());
        assert_eq!(half_to_f32(0x0001), 2f32.powi(-24));
        let texture = test_panorama();
        let lookup = PanoramaLookup::new(&texture, 0.0, 0.5).unwrap();
        let toward = |degrees: f32, y: f32| {
            let angle = degrees.to_radians();
            Vec3::new(angle.cos(), y, angle.sin())
        };
        assert_eq!(
            lookup.radiance(toward(-135.0, 1.0)),
            Vec3::new(2.0, 0.0, 0.0)
        );
        assert_eq!(
            lookup.radiance(toward(-45.0, 1.0)),
            Vec3::new(0.0, 2.0, 0.0)
        );
        assert_eq!(lookup.radiance(toward(135.0, 1.0)), Vec3::splat(2.0));
        assert_eq!(lookup.radiance(toward(-135.0, -1.0)), Vec3::ZERO);
        let turned = PanoramaLookup::new(&texture, 180.0, 0.5).unwrap();
        assert_eq!(
            turned.radiance(toward(-135.0, 1.0)),
            Vec3::new(0.0, 0.0, 2.0)
        );
    }

    #[test]
    fn panorama_sh_lights_from_its_bright_half() {
        let texture = test_panorama();
        let lookup = PanoramaLookup::new(&texture, 0.0, 1.0).unwrap();
        let sh = integrate_sh(|dir| lookup.radiance(dir));
        let up = eval_sh_irradiance(&sh, Vec3::Y);
        let down = eval_sh_irradiance(&sh, Vec3::NEG_Y);
        assert!(up.min_element() > 0.8, "{up:?}");
        assert!(
            down.max_element() < up.min_element() * 0.35,
            "{down:?} {up:?}"
        );

        // A uniform image integrates to its own radiance in every direction.
        let white = rot_assets::Texture {
            sampling: Default::default(),
            role: rot_assets::TextureRole::BaseColor,
            format: rot_assets::TextureFormat::Rgba16Float,
            width: 1,
            height: 1,
            mips: vec![rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: [
                    half_bits(2.0),
                    half_bits(2.0),
                    half_bits(2.0),
                    half_bits(1.0),
                ]
                .concat(),
            }],
        };
        let lookup = PanoramaLookup::new(&white, 90.0, 1.0).unwrap();
        let sh = integrate_sh(|dir| lookup.radiance(dir));
        for normal in [
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::X,
            Vec3::new(0.3, -0.5, 0.8).normalize(),
        ] {
            let irradiance = eval_sh_irradiance(&sh, normal);
            assert!(
                (irradiance - Vec3::splat(2.0)).abs().max_element() < 0.03,
                "{irradiance:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires Vulkan-capable host GPU"]
    fn hdri_sky_gpu_probe() {
        use super::super::*;
        use crate::lighting_gpu::PackedLighting;
        use crate::material_gpu::BindingKey;
        use glam::{Mat4, Quat, Vec3};
        use rot_scene::{
            AlphaMode, Ambient, AntiAliasing, BackgroundColor, ColorGradingSettings,
            DisplayProfile, Lighting, PostProcess, Sky, Tonemapper,
        };
        use std::collections::BTreeMap;

        let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
        configure_setup(&mut setup);
        let instance = wgpu::Instance::new(setup.instance_descriptor);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .expect("Vulkan adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
                .expect("Vulkan device");
        let (device, queue) = (&device, &queue);
        let mut r = Resources::new(device, queue, COLOR, 1);
        r.enable_hdr(device, 1);
        let mut resources = egui_wgpu::CallbackResources::default();
        resources.insert(r);
        let context = egui::Context::default();
        let (width, height) = (160_u32, 120_u32);
        let panorama = test_panorama();
        // No lamps: everything the surfaces receive comes from the sky.
        let packed = PackedLighting::try_pack(&Lighting::Authored {
            ambient: Ambient {
                color: [1.0; 3],
                intensity: 0.0,
            },
            lights: BTreeMap::new(),
        })
        .unwrap();
        let sky = Sky {
            intensity: 0.25,
            show_backdrop: true,
            ..Sky::daylight()
        };
        let cube = || {
            vec![DrawGroup {
                alpha_mode: AlphaMode::Opaque,
                double_sided: false,
                key: None,
                primitive: None,
                binding: BindingKey::default(),
                texture: None,
                roughness: None,
                metallic: None,
                normal: None,
                emissive: None,
                occlusion: None,
                layers: Default::default(),
                layer_normals: Default::default(),
                lod_bounds: None,
                occluder_hint: Default::default(),
                mesh: None,
                range: 0..1,
                visible_range: 0..1,
                instances: vec![Instance {
                    model: Mat4::from_scale_rotation_translation(
                        Vec3::splat(2.0),
                        Quat::IDENTITY,
                        Vec3::ZERO,
                    )
                    .to_cols_array_2d(),
                    normal: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
                    color: [1.; 4],
                    base_color: [1., 1., 1., 0.],
                    response: [1., 0.9, 0., 0.],
                    emission_color: [0.; 4],
                    uv_transform: [1., 1., 0., 0.],
                    pbr_params: [0., 1., 1., 1.],
                    pbr_maps: [0., 0., 0., -1.0],
                }],
                casts_shadows: true,
                fade: Default::default(),
                terrain: None,
            }]
        };
        let mut render = |eye: Vec3,
                          target: Vec3,
                          up: Vec3,
                          image: Option<(std::sync::Arc<rot_assets::Texture>, f32)>,
                          groups: Vec<DrawGroup>| {
            let view = Mat4::look_at_rh(eye, target, up);
            let proj = Mat4::perspective_rh(
                40.0_f32.to_radians(),
                width as f32 / height as f32,
                0.1,
                100.0,
            );
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            let cb = SceneCallback {
                motion: None,
                flares: None,
                underwater: None,
                velocity: None,
                fixed_size: None,
                particles: None,
                background: Some(BackgroundColor::new([0.0, 0.0, 0.0]).unwrap()),
                skin_matrices: Vec::new(),
                sky: Some(sky),
                sky_image: image,
                reflection_probes: Default::default(),
                light_probes: Default::default(),
                baked_lighting: Default::default(),
                fog: None,
                post_process: Some(PostProcess {
                    grading: ColorGradingSettings {
                        tonemapper: Tonemapper::None,
                        ..Default::default()
                    },
                    anti_aliasing: AntiAliasing::Off,
                    ..Default::default()
                }),
                post_extras: Default::default(),
                shading_mode: ShadingMode::Lit,
                screen_color: None,
                camera: (proj * view).to_cols_array(),
                inv_camera: (proj * view).inverse().to_cols_array(),
                cluster_camera: ClusterCamera::from_matrices(view, proj),
                camera_view: view.to_cols_array(),
                camera_projection: proj.to_cols_array(),
                show_editor_grid: false,
                camera_eye_mode: eye.extend(1.0).to_array(),
                display: DisplayProfile::SurfaceHdr { exposure_stops: 0. },
                lighting: packed.clone(),
                groups,
                size: egui::vec2(width as f32, height as f32),
                cpu_us: 0.,
                culled_objects: 0,
                shadow: None,
                context: context.clone(),
                receipt: FrameReceipt::default(),
                prepared: std::sync::atomic::AtomicBool::new(false),
                debug_lines: None,
                quality: Default::default(),
                shadow_distance: None,
                wind: [0.0; 4],
            };
            let bytes = selection_probe::render_sized(
                device,
                queue,
                &mut resources,
                &cb,
                COLOR,
                [width, height],
            );
            let center = ((height / 2 * width + width / 2) * 4) as usize;
            [bytes[center], bytes[center + 1], bytes[center + 2]]
        };
        // Look 45 degrees up toward the middle of a panorama column.
        let toward = |degrees: f32| {
            let angle = degrees.to_radians();
            Vec3::new(angle.cos(), 1.0, angle.sin())
        };
        let near = |actual: [u8; 3], expected: [u8; 3]| {
            actual
                .iter()
                .zip(expected)
                .all(|(a, e)| (i16::from(*a) - i16::from(e)).abs() <= 24)
        };
        let red = render(
            Vec3::ZERO,
            toward(-135.0),
            Vec3::Y,
            Some((panorama.clone(), 0.0)),
            Vec::new(),
        );
        let green = render(
            Vec3::ZERO,
            toward(-45.0),
            Vec3::Y,
            Some((panorama.clone(), 0.0)),
            Vec::new(),
        );
        let blue = render(
            Vec3::ZERO,
            toward(45.0),
            Vec3::Y,
            Some((panorama.clone(), 0.0)),
            Vec::new(),
        );
        let white = render(
            Vec3::ZERO,
            toward(135.0),
            Vec3::Y,
            Some((panorama.clone(), 0.0)),
            Vec::new(),
        );
        assert!(near(red, [255, 0, 0]), "red column {red:?}");
        assert!(near(green, [0, 255, 0]), "green column {green:?}");
        assert!(near(blue, [0, 0, 255]), "blue column {blue:?}");
        assert!(near(white, [255, 255, 255]), "white column {white:?}");
        let turned = render(
            Vec3::ZERO,
            toward(-135.0),
            Vec3::Y,
            Some((panorama.clone(), 180.0)),
            Vec::new(),
        );
        assert!(near(turned, [0, 0, 255]), "rotated half a turn {turned:?}");
        let procedural = render(Vec3::ZERO, toward(-135.0), Vec3::Y, None, Vec::new());
        assert!(
            procedural[2] > procedural[0],
            "without an image the sky colors return: {procedural:?}"
        );

        let image = || Some((panorama.clone(), 0.0));
        let top = render(
            Vec3::new(0.0, 8.0, 0.01),
            Vec3::ZERO,
            Vec3::NEG_Z,
            image(),
            cube(),
        );
        let bottom = render(
            Vec3::new(0.0, -8.0, 0.01),
            Vec3::ZERO,
            Vec3::NEG_Z,
            image(),
            cube(),
        );
        let sum = |pixel: [u8; 3]| pixel.iter().map(|value| i32::from(*value)).sum::<i32>();
        assert!(
            sum(top) - sum(bottom) >= 90,
            "the bright upper half must light the top face more: top {top:?}, bottom {bottom:?}"
        );
        eprintln!(
            "GPU probe: hdri_sky_gpu_probe passed (columns {red:?} {green:?} {blue:?} {white:?}; turned {turned:?}; procedural {procedural:?}; top {top:?} bottom {bottom:?})"
        );
    }
}
