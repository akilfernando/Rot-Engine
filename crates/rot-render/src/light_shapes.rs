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
use super::lighting_gpu::LocalLightGpu;
use rot_scene::{AreaShape, Transform};

/// The width of a page, which the shader knows as `ROT_PAGE_SIZE`.
const PAGE: u32 = 512;
/// The width of each table on the first page.
const TABLE: u32 = 64;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
static LOBE_TABLES: &[u8] = include_bytes!("../assets/area-light-table.bin");

/// The rows a view's lights add after its local lights.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shapes {
    pub rows: Vec<LocalLightGpu>,
    /// Whether the scene holds an Area Light, on or off, so turning one on
    /// during Play waits for no shader.
    pub used: bool,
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
        "const ROT_PAGE_SIZE: f32 = {PAGE}.0;\n{}fn shade(",
        include_str!("light_shapes.wgsl")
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
    ] {
        assert_eq!(
            shader.matches(anchor).count(),
            count,
            "the surface shader has {anchor:?}"
        );
        shader = shader.replace(anchor, replacement);
    }
    shader
}

/// The pages every view shares, made for the first view that needs them.
pub(super) struct Pages {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    copy: wgpu::RenderPipeline,
    /// The sky's table on the first page.
    sky_table: Option<wgpu::TextureView>,
}

impl Pages {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("light shape pages"),
            size: wgpu::Extent3d {
                width: PAGE,
                height: PAGE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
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
        let shader = device.create_shader_module(wgpu::include_wgsl!("light_pages.wgsl"));
        let copy = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("light shape table copy"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("copy"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            view: array_view(&texture),
            texture,
            copy,
            sky_table: None,
        }
    }

    /// Bring the first page up to date with the sky's table.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        sky_table: &wgpu::TextureView,
    ) {
        if self.sky_table.as_ref() == Some(sky_table) {
            return;
        }
        let target = self.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            mip_level_count: Some(1),
            array_layer_count: Some(1),
            ..Default::default()
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("light shape table copy"),
            layout: &self.copy.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(sky_table),
            }],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("light shape table copy"),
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
        pass.set_viewport(0.0, 0.0, TABLE as f32, TABLE as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, TABLE, TABLE);
        pass.set_pipeline(&self.copy);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        self.sky_table = Some(sky_table.clone());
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
mod probe;
