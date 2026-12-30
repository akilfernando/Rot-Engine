//! What a view sees while its near plane is in a Water with Underwater on.
//!
//! The pass runs over the finished scene colour, before every other effect.
//! For each pixel it follows the ray from the near plane to the scene's
//! depth and fades the part inside water to that water's colour. A pixel
//! whose near plane point is in no water is left as it is, so a view that is
//! half under has a line where the near plane cuts the surface, as it is
//! drawn: flat triangles between the waves at the corners of its grid.
//!
//! [`ViewWater::new`] decides on the CPU. Unless a corner of the near plane
//! may be in a water, the view makes no texture, no buffer and no pass.
use super::DrawScene;
use bytemuck::{Pod, Zeroable};
use glam::{DMat2, Mat4, Vec2};
use std::sync::Arc;

/// Waters one view can be in or look through at once: `View` in
/// `underwater.wgsl`.
const MAX_WATERS: usize = 8;
/// The natural logarithm of the 5% that Visibility leaves.
const VISIBLE_LOSS: f32 = 3.0;

/// `Water` in `underwater.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct WaterPacket {
    rows: [[f32; 4]; 3],
    rest: [f32; 4],
    color: [f32; 4],
    tall: [f32; 4],
    by_x: [f32; 4],
    by_z: [f32; 4],
    phase: [f32; 4],
    column: [f32; 4],
    row: [f32; 4],
    corner: [f32; 4],
}

pub(super) const PACKET_BYTES: usize = size_of::<Packet>();

/// `View` in `underwater.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Packet {
    world: [f32; 16],
    lens: [f32; 4],
    depth: [f32; 4],
    size: [f32; 4],
    fog_color_mode: [f32; 4],
    fog_params: [f32; 4],
    more: [f32; 4],
    waters: [WaterPacket; MAX_WATERS],
}

/// The waters a view is in, ready for the GPU. The picture's size, its
/// offset and ambient occlusion are filled in when it draws.
#[derive(Clone, Debug)]
pub(super) struct ViewWater(Packet);

impl ViewWater {
    /// None when no part of the view's near plane is in a water with
    /// Underwater on, in an orthographic view, which has no one eye to be
    /// under water, and in Legacy SDR, which has no HDR picture to change.
    pub fn new(
        draw: &DrawScene<'_>,
        (view, projection): (Mat4, Mat4),
        time: f32,
    ) -> Option<Arc<Self>> {
        let perspective = projection.w_axis.w == 0.0 && projection.z_axis.w == -1.0;
        if draw.waters.is_empty()
            || !perspective
            || !matches!(
                draw.scene.display,
                rot_scene::DisplayProfile::SurfaceHdr { .. }
            )
        {
            return None;
        }
        let world = view.inverse();
        // Where depth is 0.
        let near = projection.w_axis.z / projection.z_axis.z;
        let lens = [
            1.0 / projection.x_axis.x,
            1.0 / projection.y_axis.y,
            projection.z_axis.x,
            projection.z_axis.y,
        ];
        if !world.is_finite() || !near.is_finite() || !lens.iter().all(|v| v.is_finite()) {
            return None;
        }
        // The near plane's middle and corners, a little further out for the
        // waterline just above a surface.
        let points = [
            (0.0, 0.0),
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ]
        .map(|(x, y): (f32, f32)| {
            let x = (x * 1.02 + lens[2]) * lens[0] * near;
            let y = (y * 1.02 + lens[3]) * lens[1] * near;
            world.transform_point3(glam::vec3(x, y, -near)).as_dvec3()
        });
        let radius = (points.iter())
            .map(|point| point.distance(points[0]))
            .fold(0.0, f64::max);
        let shown: Vec<_> = (draw.waters.iter())
            .filter(|water| !draw.skips(&water.owner_id))
            .map(|water| &water.volume)
            .collect();
        let (mut waters, others): (Vec<_>, Vec<_>) = shown
            .into_iter()
            .partition(|water| water.may_hold(&points, radius, time));
        if waters.is_empty() {
            return None;
        }
        // Half the picture below every trough, the line cannot show.
        let deep = waters.len() == 1 && waters[0].holds_deep(&points, radius);
        // Then the nearest others: a ray may leave one water into the next.
        let mut others: Vec<(f64, _)> = others
            .into_iter()
            .map(|water| (water.distance(points[0]), water))
            .collect();
        others.sort_by(|a, b| a.0.total_cmp(&b.0));
        waters.extend(others.into_iter().map(|(_, water)| water));
        waters.truncate(MAX_WATERS);
        let mut packets = [WaterPacket::default(); MAX_WATERS];
        for (packet, volume) in packets.iter_mut().zip(&waters) {
            let water = &volume.water;
            let rest = volume.rest().as_vec3();
            let [r, g, b] = water.underwater_color;
            let waves = water.wave_sum(time);
            let with = |[a, b, c]: [f32; 3], d: f32| [a, b, c, d];
            let (cells, counts) = volume.cells();
            let corner = DMat2::from_cols(cells[0].truncate(), cells[1].truncate())
                .transpose()
                .inverse()
                .as_mat2();
            *packet = WaterPacket {
                rows: volume.box_rows().map(|row| row.as_vec4().to_array()),
                rest: [
                    rest.x,
                    rest.y,
                    rest.z,
                    VISIBLE_LOSS / water.underwater_visibility,
                ],
                color: [r, g, b, water.underwater_distortion],
                tall: with(waves.height, water.wave_height),
                by_x: with(waves.by_x, 0.0),
                by_z: with(waves.by_z, 0.0),
                phase: with(waves.phase, water.wave_length),
                column: with(cells[0].as_vec3().to_array(), counts[0] as f32),
                row: with(cells[1].as_vec3().to_array(), counts[1] as f32),
                corner: corner.to_cols_array(),
            };
        }
        packets[0].by_x[3] = f32::from(u8::from(deep));
        let (fog_color_mode, fog_params, fog_extra) =
            super::ibl_gpu::pack_fog(draw.scene.fog, (0.0, 0.0));
        Some(Arc::new(Self(Packet {
            world: world.to_cols_array(),
            lens,
            depth: [projection.z_axis.z, projection.w_axis.z, near, time],
            size: [0.0; 4],
            fog_color_mode,
            fog_params,
            more: [fog_extra[0], waters.len() as f32, 0.0, 0.0],
            waters: packets,
        })))
    }

    /// Whether the whole picture is deep under one water.
    pub fn is_deep(&self) -> bool {
        self.0.waters[0].by_x[3] > 0.5
    }

    /// What makes a redraw of the same moment differ.
    pub fn hash(&self, hasher: &mut impl std::hash::Hasher) {
        hasher.write(bytemuck::bytes_of(&self.0));
    }
}

/// The pipelines every view shares, made with the first view under water.
pub(super) struct Shared {
    /// For single-sample and multisampled depth.
    draw: [(wgpu::BindGroupLayout, wgpu::RenderPipeline); 2],
}

impl Shared {
    pub fn new(device: &wgpu::Device) -> Self {
        use super::post_lens::{fullscreen, sampler_entry, texture_entry, uniform_entry};
        let shader = device.create_shader_module(wgpu::include_wgsl!("underwater.wgsl"));
        let draw = [(4, false, "fs_single"), (5, true, "fs_many")].map(
            |(binding, multisampled, entry)| {
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Underwater"),
                    entries: &[
                        uniform_entry(0, size_of::<Packet>()),
                        texture_entry(1, true),
                        sampler_entry(2),
                        texture_entry(3, true),
                        wgpu::BindGroupLayoutEntry {
                            binding,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Depth,
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled,
                            },
                            count: None,
                        },
                    ],
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("Underwater"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                let pipeline =
                    fullscreen(device, "Underwater", &shader, &pipeline_layout, entry, 1);
                (layout, pipeline)
            },
        );
        Self { draw }
    }
}

/// What drawing the water over a view reads and changes.
pub(super) struct Input<'a> {
    pub shared: &'a Shared,
    pub water: &'a ViewWater,
    pub sampler: &'a wgpu::Sampler,
    pub size: [u32; 2],
    /// How far this draw's picture is moved, in pixels (`post_taa`).
    pub jitter: Vec2,
    pub samples: u32,
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    /// Ambient occlusion, where the view has it: it is darkened in here, so
    /// that it fades with the scene, and must not be again.
    pub ao: Option<&'a wgpu::TextureView>,
    /// Bound where a view has none; never read.
    pub no_ao: &'a wgpu::TextureView,
}

struct Targets {
    size: [u32; 2],
    /// The scene as it was, which the pass reads while it writes the scene.
    scene: wgpu::TextureView,
    uniform: wgpu::Buffer,
}

/// One view's copy of the scene and its uniform: nothing until the view is
/// under water, and nothing again once it is out.
#[derive(Default)]
pub(super) struct Underwater(Option<Targets>);

impl Underwater {
    pub fn release(&mut self) {
        self.0 = None;
    }

    /// What the last run drew with, while the view is under water.
    pub fn uniform(&self) -> Option<&wgpu::Buffer> {
        self.0.as_ref().map(|targets| &targets.uniform)
    }

    #[cfg(test)]
    pub fn allocated(&self) -> bool {
        self.0.is_some()
    }

    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: Input<'_>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) {
        let extent = wgpu::Extent3d {
            width: input.size[0],
            height: input.size[1],
            depth_or_array_layers: 1,
        };
        if self.0.as_ref().is_none_or(|had| had.size != input.size) {
            self.0 = Some(Targets {
                size: input.size,
                scene: device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("Underwater scene"),
                        size: extent,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: super::HDR_COLOR,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                    .create_view(&Default::default()),
                uniform: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Underwater uniform"),
                    size: size_of::<Packet>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            });
        }
        let targets = self.0.as_ref().expect("made above");
        let [width, height] = input.size.map(|edge| edge as f32);
        let mut packet = input.water.0;
        packet.size = [width, height, input.jitter.x, input.jitter.y];
        packet.more[2] = (height / 900.0).max(0.75);
        packet.more[3] = f32::from(u8::from(input.ao.is_some()));
        queue.write_buffer(&targets.uniform, 0, bytemuck::bytes_of(&packet));
        let many = usize::from(input.samples > 1);
        let (layout, pipeline) = &input.shared.draw[many];
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Underwater"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: targets.uniform.as_entire_binding(),
                },
                texture(1, &targets.scene),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(input.sampler),
                },
                texture(3, input.ao.unwrap_or(input.no_ao)),
                texture(4 + many as u32, input.depth),
            ],
        });
        encoder.copy_texture_to_texture(
            input.color.texture().as_image_copy(),
            targets.scene.texture().as_image_copy(),
            extent,
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Underwater"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: input.color,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes: timer.render(crate::profiler::GpuPass::Underwater),
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
#[path = "underwater_probe.rs"]
mod probe;
