//! Area Lights: how a view packs, binds and draws them.
//!
//! A view that holds one draws with a variant of the surface shader
//! (`light_shapes.wgsl`), so other views keep their shader. The method is
//! linearly transformed cosines, whose tables
//! `scripts/make_area_light_table.py` computes and documents.
//!
//! No binding is added for them. A light's shape is one more row of the
//! view's local light buffer, after the lights the clusters count, and the
//! tables are a page in the array the sky's own table is bound as.
use super::{ibl_gpu::Bakes, light_cookies, lighting_gpu::LocalLightGpu, material_gpu::GpuTexture};
use rot_assets::Texture;
use rot_scene::{AreaShape, Light, Transform};
use std::sync::Arc;

/// The width of a page, which the shader knows as `ROT_PAGE_SIZE`.
pub(super) const PAGE: u32 = 512;
/// The width of each table on the first page.
const TABLE: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
static LOBE_TABLES: &[u8] = include_bytes!("../assets/area-light-table.bin");

/// The rows a view's lights add after its local lights.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shapes {
    pub rows: Vec<LocalLightGpu>,
    /// Whether the scene holds an Area Light or a cookie, on or off, so
    /// turning one on during Play waits for no shader.
    pub used: bool,
    pub cookies: light_cookies::Cookies,
}

impl Shapes {
    /// Add the light's cookie, and return its row.
    pub fn push_cookie(&mut self, light: &Light) -> Option<usize> {
        self.rows.push(light_cookies::cookie_row(light)?);
        let row = self.rows.len() - 1;
        self.cookies.push(row, light);
        Some(row)
    }

    /// The rows with each cookie's page on them.
    pub fn placed(&self, pages: &[u32]) -> std::borrow::Cow<'_, [LocalLightGpu]> {
        if pages.is_empty() {
            return (&self.rows).into();
        }
        let mut rows = self.rows.clone();
        self.cookies.place(&mut rows, pages);
        rows.into()
    }
}

/// An Area Light's row, in the lanes `rot_area_light` reads.
pub(super) fn area_row(transform: &Transform, shape: &AreaShape, two_sided: bool) -> LocalLightGpu {
    let [right, up, _] = axes(transform.rotation);
    let [half_width, half_height] = shape.half_size();
    LocalLightGpu {
        position_range: right.extend(half_width).to_array(),
        color_inv_range_sq: up.extend(half_height).to_array(),
        spot_axis_outer: [
            sides(shape) as f32,
            f32::from(u8::from(two_sided)),
            shape.area().recip(),
            0.0,
        ],
        params: [0.0; 3],
        excluded_layers: 0,
    }
}

/// The straight sides the shape draws with; a disc's polygon has its area.
pub(super) fn sides(shape: &AreaShape) -> u32 {
    match shape {
        AreaShape::Rectangle { .. } => 4,
        AreaShape::Disc { .. } => 16,
    }
}

/// A light's right, up and the direction its rays come from.
pub(super) fn axes([x, y, z]: [f32; 3]) -> [glam::Vec3; 3] {
    let turn = glam::Quat::from_euler(glam::EulerRot::ZYX, z, y, x);
    [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z].map(|axis| (turn * axis).normalize())
}

/// The surface shader with Area Lights in it. The shader of a view without
/// one stays byte-identical.
pub(super) fn with_light_shapes(mut shader: String) -> String {
    let functions = format!(
        "const ROT_PAGE_SIZE: f32 = {PAGE}.0;\n\
         const ROT_SHADOW_TILE: f32 = {}.0;\n{}{}fn shade(",
        super::shadow_gpu::ATLAS_TILE_SIZE,
        include_str!("light_shapes.wgsl"),
        include_str!("light_cookies.wgsl")
    );
    for (anchor, count, replacement) in [
        ("fn shade(", 1, functions.as_str()),
        (
            "textureSampleLevel(ibl_brdf_lut, ibl_sampler, vec2<f32>(nv, roughness), 0, 0.0)",
            1,
            "rot_shape_table(0.0, vec2<f32>(nv, roughness) * 64.0)",
        ),
        // A one-sided Area Light keeps one shadow tile, as a Spot does.
        (
            "        light.params.x > 0.0,\n",
            2,
            "        light.params.x > 0.0 || light.params.z > 1.5,\n",
        ),
        // Its tile covers 150 degrees, so a texel is wide far from it: a
        // surface steps off itself by the texels the filter reads.
        (
            "    let world_biased = world + normal * entry.bias_params.y;\n",
            1,
            "    let world_biased = world + normal * (entry.bias_params.y + rot_area_shadow_step(light, world, normal));\n",
        ),
        (
            "            let direction = delta / sqrt(max(d2, 1e-8));\n",
            1,
            "            if light.params.x < 0.0 {\n\
             \x20               let lit = rot_area_light(light, v.world_position, highlighted, n, view, response, metallic);\n\
             \x20               if any(lit > vec3<f32>(0.0)) {\n\
             \x20                   result += lit * local_shadow_visibility(light, v.world_position, n);\n\
             \x20               }\n\
             \x20               continue;\n\
             \x20           }\n\
             \x20           let direction = delta / sqrt(max(d2, 1e-8));\n",
        ),
    ]
    .into_iter()
    .chain(light_cookies::ANCHORS)
    {
        assert_eq!(
            shader.matches(anchor).count(),
            count,
            "the surface shader has {anchor:?}"
        );
        shader = shader.replace(anchor, replacement);
    }
    shader
}

/// What `Pages::prepare` did for a view.
#[derive(Default)]
pub(super) struct Prepared {
    /// The view binds other pages than before.
    pub binding: bool,
    /// A cookie was drawn on its page.
    pub drawn: bool,
    /// The page of each picture asked for.
    pub pictures: Vec<u32>,
}

/// The pages every view shares, made for the first view that needs them.
pub(super) struct Pages {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    copy: wgpu::RenderPipeline,
    shrink: wgpu::RenderPipeline,
    smooth: wgpu::Sampler,
    /// The sky's table on the first page.
    sky_table: Option<wgpu::TextureView>,
    shelf: light_cookies::Shelf,
}

/// Repeats a sun's cookie and blends between its mips.
pub(super) fn cookie_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("cookie sampler"),
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

/// The pages' texture with the lobe tables on its first page. Without a
/// cookie it is that one page and has no mips.
fn page_texture(device: &wgpu::Device, queue: &wgpu::Queue, cookies: usize) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("light shape pages"),
        size: wgpu::Extent3d {
            width: PAGE,
            height: PAGE,
            depth_or_array_layers: 1 + cookies as u32,
        },
        mip_level_count: if cookies == 0 { 1 } else { PAGE.ilog2() + 1 },
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    for (table, texels) in LOBE_TABLES
        .as_chunks::<{ (TABLE * TABLE * 8) as usize }>()
        .0
        .iter()
        .enumerate()
    {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: (table as u32 + 1) * TABLE,
                    y: 0,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TABLE * 8),
                rows_per_image: Some(TABLE),
            },
            wgpu::Extent3d {
                width: TABLE,
                height: TABLE,
                depth_or_array_layers: 1,
            },
        );
    }
    texture
}

impl Pages {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, cookies: usize) -> Self {
        let texture = page_texture(device, queue, cookies);
        let shader = device.create_shader_module(wgpu::include_wgsl!("light_pages.wgsl"));
        let pipeline = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("light shape page"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            view: array_view(&texture),
            texture,
            copy: pipeline("copy"),
            shrink: pipeline("shrink"),
            smooth: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("cookie page sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
            sky_table: None,
            shelf: Default::default(),
        }
    }

    /// Bring the first page up to date with the sky's table, and put each
    /// cookie on a page.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bakes: &mut Bakes<'_>,
        sky_table: &wgpu::TextureView,
        cookies: &[Arc<Texture>],
    ) -> Prepared {
        if let Some(pages) = self.shelf.grow(cookies.len()) {
            self.texture = page_texture(device, queue, pages);
            self.view = array_view(&self.texture);
            self.sky_table = None;
        }
        if self.sky_table.as_ref() != Some(sky_table) {
            self.draw(device, bakes.encoder(), (0, 0, TABLE), sky_table, false);
            self.sky_table = Some(sky_table.clone());
        }
        let (pictures, fresh) = self.shelf.place(cookies);
        for index in &fresh {
            let page = pictures[*index];
            let picture = GpuTexture::new(device, queue, &cookies[*index]);
            self.draw(
                device,
                bakes.encoder(),
                (page, 0, PAGE),
                &picture.view,
                true,
            );
            for level in 1..self.texture.mip_level_count() {
                let larger = self.level(page, level - 1);
                self.draw(
                    device,
                    bakes.encoder(),
                    (page, level, PAGE >> level),
                    &larger,
                    true,
                );
            }
        }
        Prepared {
            binding: false,
            drawn: !fresh.is_empty(),
            pictures,
        }
    }

    /// One mip level of one page.
    fn level(&self, page: u32, level: u32) -> wgpu::TextureView {
        self.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_mip_level: level,
            mip_level_count: Some(1),
            base_array_layer: page,
            array_layer_count: Some(1),
            ..Default::default()
        })
    }

    /// Draw `source` over the first `size` texels of a page's level: texel
    /// for texel, or smoothly filling them.
    fn draw(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (page, level, size): (u32, u32, u32),
        source: &wgpu::TextureView,
        fill: bool,
    ) {
        let pipeline = if fill { &self.shrink } else { &self.copy };
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(source),
        }];
        if fill {
            entries.push(wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&self.smooth),
            });
        }
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light shape page"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let target = self.level(page, level);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("light shape page"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_viewport(0.0, 0.0, size as f32, size as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, size, size);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

/// A texture as binding 2 of the lighting group reads it.
pub(super) fn array_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

#[cfg(test)]
#[path = "light_shapes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "light_shapes_probe.rs"]
pub(super) mod probe;

#[cfg(test)]
#[path = "light_shapes_cost_probe.rs"]
mod cost_probe;
