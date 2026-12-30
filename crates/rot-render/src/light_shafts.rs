//! Light Shafts: the sun and chosen lights seen in a scene's fog.
//!
//! Three draws over the finished scene colour, after the water and before
//! every other effect. The first follows each ray through the fog at a half
//! or a quarter of the picture's size and asks the shadow maps of the frame
//! how much light reaches it; the second averages the pattern its steps
//! follow; the third adds the light at full size, by depth. The fog itself
//! is drawn by the surface shader as ever: what is added here is the light
//! that the same fog scatters towards the camera.
//!
//! [`ViewShafts::new`] decides on the CPU. A view with nothing to show makes
//! no texture, no buffer and no pass.
use super::{frustum::Frustum, lighting_gpu::PackedLighting, HDR_COLOR};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3};
use rot_scene::{FogMode, ShaftLimit, ShaftQuality};
use std::hash::{Hash, Hasher};

/// Point and Spot lights whose glow one view draws.
pub(super) const MAX_LIGHTS: usize = 16;

/// `Shafts` in `light_shafts.wgsl`.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct Packet {
    world: [f32; 16],
    lens: [f32; 4],
    depth: [f32; 4],
    size: [f32; 4],
    counts: [u32; 4],
    fog_color_mode: [f32; 4],
    fog_params: [f32; 4],
    fog_extra: [f32; 4],
    sun: [f32; 4],
    sun_color: [f32; 4],
    lights: [u32; MAX_LIGHTS],
}

/// The pixels one marched pixel stands for each way, the sun's steps and a
/// light's.
fn detail(quality: ShaftQuality) -> [u32; 3] {
    match quality {
        ShaftQuality::Low => [4, 16, 6],
        ShaftQuality::Medium => [2, 24, 8],
        ShaftQuality::High => [2, 48, 16],
    }
}

/// The light one view's fog shows, ready for the GPU. The picture's size
/// and offset are filled in when it draws.
#[derive(Clone, Debug)]
pub(super) struct ViewShafts(Packet);

impl ViewShafts {
    /// None when the fog has no Light Shafts, thins nothing, or no light
    /// that shows in it reaches the view.
    pub fn new(
        fog: Option<rot_scene::Fog>,
        limit: Option<ShaftLimit>,
        lighting: &PackedLighting,
        (view, projection): (Mat4, Mat4),
    ) -> Option<Self> {
        let fog = fog.filter(|fog| {
            fog.light_shafts.enabled
                && fog.light_shafts.strength > 0.0
                && fog.max_opacity > 0.0
                && (fog.mode == FogMode::Linear || fog.density > 0.0)
        })?;
        let shafts = fog.light_shafts;
        let quality = match limit {
            Some(limit) => limit.apply(shafts.quality)?,
            None => shafts.quality,
        };
        let uniform = &lighting.uniform;
        let sun_color = Vec3::from_slice(&uniform.directional_color_intensity[..3]);
        let sun = uniform.mode_counts[2] != 0 && sun_color.max_element() > 0.0;
        let world = view.inverse();
        let chosen = strongest(lighting, world.w_axis.truncate(), projection * view);
        if !sun && chosen.is_empty() || !world.is_finite() {
            return None;
        }
        let ortho = projection.w_axis.w == 1.0;
        let middle = if ortho {
            projection.w_axis
        } else {
            projection.z_axis
        };
        let [scale, sun_steps, light_steps] = detail(quality);
        let (fog_color_mode, fog_params, [most, sky, ..]) =
            super::ibl_gpu::pack_fog(Some(fog), (0.0, 0.0));
        let mut lights = [0; MAX_LIGHTS];
        for (slot, index) in lights.iter_mut().zip(&chosen) {
            *slot = *index;
        }
        let [x, y, z, _] = uniform.direction_to_light;
        Some(Self(Packet {
            world: world.to_cols_array(),
            lens: [
                1.0 / projection.x_axis.x,
                1.0 / projection.y_axis.y,
                middle.x,
                middle.y,
            ],
            depth: [
                projection.z_axis.z,
                projection.w_axis.z,
                f32::from(u8::from(ortho)),
                0.0,
            ],
            size: [0.0; 4],
            counts: [scale, sun_steps, light_steps, chosen.len() as u32],
            fog_color_mode,
            fog_params,
            fog_extra: [most, sky, shafts.strength, shafts.scattering],
            sun: [x, y, z, f32::from(u8::from(sun))],
            sun_color: sun_color
                .extend(uniform.sun_excluded_layers[1] as f32)
                .to_array(),
            lights,
        }))
    }
}

/// The lights whose Light Shafts are on and whose range is in view, the
/// strongest first by colour, Intensity and how large the range looks.
fn strongest(lighting: &PackedLighting, eye: Vec3, view_projection: Mat4) -> Vec<u32> {
    if lighting.shaft_lights.is_empty() {
        return Vec::new();
    }
    let frustum = Frustum::from_view_projection(view_projection);
    let mut shown: Vec<(f32, u32)> = lighting
        .shaft_lights
        .iter()
        .filter_map(|&index| {
            let light = lighting.local_lights.get(index as usize)?;
            let [x, y, z, range] = light.position_range;
            let at = Vec3::new(x, y, z);
            let color = Vec3::from_slice(&light.color_inv_range_sq[..3]).max_element();
            let seen = color > 0.0
                && (frustum.as_ref())
                    .is_none_or(|frustum| frustum.intersects_aabb(at, Vec3::splat(range)));
            seen.then(|| {
                let near = range / at.distance(eye).max(range);
                (color * near * near, index)
            })
        })
        .collect();
    shown.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    shown.truncate(MAX_LIGHTS);
    shown.into_iter().map(|(_, index)| index).collect()
}

/// What makes a redraw of the same moment differ, which no other part of
/// the frame tells; nothing while the fog has no Light Shafts.
pub(super) fn hash(
    fog: Option<&rot_scene::Fog>,
    limit: Option<ShaftLimit>,
    lighting: &PackedLighting,
    hasher: &mut impl Hasher,
) {
    let Some(shafts) = fog.map(|fog| fog.light_shafts).filter(|s| s.enabled) else {
        return;
    };
    [shafts.strength, shafts.scattering]
        .map(f32::to_bits)
        .hash(hasher);
    (shafts.quality as u8).hash(hasher);
    limit.map(|limit| limit as u8).hash(hasher);
    lighting.shaft_lights.hash(hasher);
}

/// The text of `source` from the start of one piece to the end of another. A
/// checkout may have given the file Windows line ends.
fn piece(source: &str, from: &str, to: &str) -> String {
    let source = source.replace("\r\n", "\n");
    let start = source.find(from).expect("the surface shader's part");
    let end = source[start..].find(to).expect("the part's end") + to.len();
    source[start..start + end].to_owned()
}

/// The march, with the parts of the surface shader that read shadow maps
/// and cookies, so that there is one copy of each.
fn march_source() -> String {
    let surface = include_str!("surface.wgsl");
    let own = include_str!("light_shafts.wgsl");
    let shadows = [
        piece(
            surface,
            "struct CsmShadowUniform {",
            "local_shadows: array<LocalShadowEntry>;\n",
        ),
        piece(
            include_str!("sun_shadow.wgsl"),
            "@group(3) @binding(2)",
            "sampler_comparison;\n",
        ),
    ]
    .concat()
    .replace("@group(3)", "@group(1)");
    [
        &format!(
            "const ROT_PAGE_SIZE: f32 = {}.0;\n",
            super::light_shapes::PAGE
        ),
        &piece(surface, "struct LocalLight {", "\n};\n"),
        &shadows,
        &piece(surface, "fn csm_cascade_index(", "\n}\n"),
        &piece(surface, "fn point_face_index(", "\n}\n"),
        &include_str!("light_cookies.wgsl").replace("@group(2)", "@group(0)"),
        own.split("//#join").next().expect("the march"),
        FULLSCREEN,
    ]
    .concat()
}

const FULLSCREEN: &str = "\
@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}
";

/// The blur and the join. Under water the water stands where the fog
/// would, so the join asks `underwater.wgsl` which pixels are under it.
fn join_source(wet: bool) -> String {
    let own = include_str!("light_shafts.wgsl");
    let (shared, rest) = own.split_once("//#march").expect("the shared part");
    let (_, join) = rest.split_once("//#join").expect("the join");
    let dry = if wet {
        [
            &include_str!("underwater.wgsl").replace("@group(0)", "@group(1)"),
            "\nfn shaft_dry(pixel: vec2<f32>) -> f32 {\n    \
             return 1.0 - clamp(0.5 - lens_at(pixel).over, 0.0, 1.0);\n}\n",
        ]
        .concat()
    } else {
        format!("{FULLSCREEN}\nfn shaft_dry(pixel: vec2<f32>) -> f32 {{\n    return 1.0;\n}}\n")
    };
    [shared, &dry, join].concat()
}

struct Draw {
    march: wgpu::RenderPipeline,
    join: wgpu::RenderPipeline,
}

/// The layouts and pipelines every view shares, made with the first view
/// that shows a light in its fog.
pub(super) struct Shared {
    /// For single-sample and multisampled depth, as `draws` is.
    march_layouts: [wgpu::BindGroupLayout; 2],
    join_layouts: [wgpu::BindGroupLayout; 2],
    water_layout: wgpu::BindGroupLayout,
    smooth: [wgpu::RenderPipeline; 2],
    march_shader: wgpu::ShaderModule,
    join_shader: wgpu::ShaderModule,
    draws: [Option<Draw>; 2],
    /// The joins of a view partly under water.
    wet: [Option<wgpu::RenderPipeline>; 2],
    cookies: wgpu::Sampler,
}

/// Which pipelines a view needs.
#[derive(Clone, Copy)]
pub(super) struct Needs<'a> {
    pub samples: u32,
    pub wet: bool,
    pub shadows: &'a wgpu::BindGroupLayout,
}

impl Shared {
    pub fn new(device: &wgpu::Device) -> Self {
        use super::post_lens::uniform_entry;
        let depth_entry = |many: bool| wgpu::BindGroupLayoutEntry {
            binding: 4 + u32::from(many),
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: many,
            },
            count: None,
        };
        let layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let march_layouts = [false, true].map(|many| {
            layout(
                "Light Shafts march",
                &[
                    uniform_entry(0, size_of::<Packet>()),
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    depth_entry(many),
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    super::post_lens::sampler_entry(16),
                ],
            )
        });
        let join_layouts = [false, true].map(|many| {
            layout(
                "Light Shafts join",
                &[
                    uniform_entry(0, size_of::<Packet>()),
                    super::post_lens::texture_entry(1, false),
                    depth_entry(many),
                ],
            )
        });
        let water_layout = layout(
            "Light Shafts water",
            &[uniform_entry(0, super::underwater::PACKET_BYTES)],
        );
        let shader = |label, source: String| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let march_shader = shader("Light Shafts march", march_source());
        let join_shader = shader("Light Shafts join", join_source(false));
        let smooth = join_layouts
            .each_ref()
            .map(|layout| pipeline(device, &join_shader, "shaft_smooth", &[Some(layout)], false));
        Self {
            march_layouts,
            join_layouts,
            water_layout,
            smooth,
            march_shader,
            join_shader,
            draws: [None, None],
            wet: [None, None],
            cookies: super::light_shapes::cookie_sampler(device),
        }
    }

    /// Make what this view draws with, if no view has before.
    pub fn ready(&mut self, device: &wgpu::Device, needs: Needs<'_>) {
        let many = usize::from(needs.samples > 1);
        let kind = ["single", "many"][many];
        if self.draws[many].is_none() {
            self.draws[many] = Some(Draw {
                march: pipeline(
                    device,
                    &self.march_shader,
                    &format!("shaft_march_{kind}"),
                    &[Some(&self.march_layouts[many]), Some(needs.shadows)],
                    false,
                ),
                join: pipeline(
                    device,
                    &self.join_shader,
                    &format!("shaft_join_{kind}"),
                    &[Some(&self.join_layouts[many])],
                    true,
                ),
            });
        }
        if needs.wet && self.wet[many].is_none() {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Light Shafts join at the waterline"),
                source: wgpu::ShaderSource::Wgsl(join_source(true).into()),
            });
            self.wet[many] = Some(pipeline(
                device,
                &shader,
                &format!("shaft_join_{kind}"),
                &[Some(&self.join_layouts[many]), Some(&self.water_layout)],
                true,
            ));
        }
    }
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    entry: &str,
    groups: &[Option<&wgpu::BindGroupLayout>],
    adds: bool,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Light Shafts"),
        bind_group_layouts: groups,
        immediate_size: 0,
    });
    super::post_gpu::create_fullscreen_pipeline(
        device,
        "Light Shafts",
        shader,
        &layout,
        entry,
        HDR_COLOR,
        adds,
    )
}

/// What drawing the light over a view reads and changes.
pub(super) struct Input<'a> {
    pub shared: &'a Shared,
    pub shafts: &'a ViewShafts,
    pub size: [u32; 2],
    /// How far this draw's picture is moved, in pixels, and which of its
    /// eight draws it is (`post_taa`).
    pub jitter: Vec2,
    pub draw: u32,
    pub samples: u32,
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    /// The frame's shadow maps, lights and cookies.
    pub lit: Lit<'a>,
    /// The waters a view is partly under.
    pub water: Option<&'a wgpu::Buffer>,
}

/// What the scene was lit with, which the march reads again.
#[derive(Clone, Copy)]
pub(super) struct Lit<'a> {
    pub shadows: &'a wgpu::BindGroup,
    pub lights: &'a wgpu::Buffer,
    pub pages: &'a wgpu::TextureView,
}

struct Targets {
    size: [u32; 2],
    /// What the march draws, then the same smoothed.
    images: [wgpu::TextureView; 2],
    uniform: wgpu::Buffer,
}

/// One view's two small images and its uniform: nothing until the view
/// shows a light in its fog, and nothing again once it does not.
#[derive(Default)]
pub(super) struct LightShafts(Option<Targets>);

impl LightShafts {
    pub fn release(&mut self) {
        self.0 = None;
    }

    /// The size of this view's images, while it has them.
    #[cfg(test)]
    pub fn allocated(&self) -> Option<[u32; 2]> {
        self.0.as_ref().map(|targets| targets.size)
    }

    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: Input<'_>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) {
        let mut packet = input.shafts.0;
        let small = input
            .size
            .map(|edge| edge.div_ceil(packet.counts[0]).max(1));
        if self.0.as_ref().is_none_or(|had| had.size != small) {
            let image = |label| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: small[0],
                            height: small[1],
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: HDR_COLOR,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            self.0 = Some(Targets {
                size: small,
                images: ["Light Shafts march", "Light Shafts smoothed"].map(image),
                uniform: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Light Shafts uniform"),
                    size: size_of::<Packet>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            });
        }
        let targets = self.0.as_ref().expect("made above");
        let [width, height] = input.size.map(|edge| edge as f32);
        packet.size = [width, height, input.jitter.x, input.jitter.y];
        packet.depth[3] = input.draw as f32;
        queue.write_buffer(&targets.uniform, 0, bytemuck::bytes_of(&packet));
        let many = usize::from(input.samples > 1);
        let draw = input.shared.draws[many]
            .as_ref()
            .expect("made ready for this view");
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let texture = |binding, view| entry(binding, wgpu::BindingResource::TextureView(view));
        let group = |layout, entries: &[wgpu::BindGroupEntry<'_>]| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Light Shafts"),
                layout,
                entries,
            })
        };
        let uniform = || entry(0, targets.uniform.as_entire_binding());
        let march = group(
            &input.shared.march_layouts[many],
            &[
                uniform(),
                texture(2, input.lit.pages),
                texture(4 + many as u32, input.depth),
                entry(6, input.lit.lights.as_entire_binding()),
                entry(16, wgpu::BindingResource::Sampler(&input.shared.cookies)),
            ],
        );
        // The smoothing reads no depth, but shares the join's layout.
        let from = |image: usize| {
            group(
                &input.shared.join_layouts[many],
                &[
                    uniform(),
                    texture(1, &targets.images[image]),
                    texture(4 + many as u32, input.depth),
                ],
            )
        };
        let (smooth, join) = (from(0), from(1));
        let water = input.water.map(|buffer| {
            group(
                &input.shared.water_layout,
                &[entry(0, buffer.as_entire_binding())],
            )
        });
        let joined = match &water {
            Some(_) => input.shared.wet[many]
                .as_ref()
                .expect("made ready for this view"),
            None => &draw.join,
        };
        for (view, pipeline, groups, load) in [
            (
                &targets.images[0],
                &draw.march,
                [Some(&march), Some(input.lit.shadows)],
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            ),
            (
                &targets.images[1],
                &input.shared.smooth[many],
                [Some(&smooth), None],
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            ),
            (
                input.color,
                joined,
                [Some(&join), water.as_ref()],
                wgpu::LoadOp::Load,
            ),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Light Shafts"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timer.render(crate::profiler::GpuPass::LightShafts),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            for (index, bind) in groups.into_iter().enumerate() {
                if let Some(bind) = bind {
                    pass.set_bind_group(index as u32, bind, &[]);
                }
            }
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
#[path = "light_shafts_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "light_shafts_probe.rs"]
mod probe;
