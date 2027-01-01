//! The two ways a mirror can learn what the surface at each pixel is, timed
//! on plain layers: three more colour targets in the scene pass, or a pass
//! of its own with one packed target that keeps the pixels whose depth the
//! scene pass left. Neither is the engine's own code: the shading is a stand
//! in, so the difference between the ways is what to read, not a frame time.
use crate::particle_probe::Harness;

const SIZE: [u32; 2] = [1920, 1080];
const ROUNDS: usize = 60;
/// Layers over the whole picture, drawn back to front, and quads in each.
const LAYERS: u32 = 2;
const GRID: [u32; 2] = [96, 54];

const SHADER: &str = "
struct Seen {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
};
@group(0) @binding(0) var scene_depth: DEPTH;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@vertex fn vs(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> Seen {
    let quad = vertex / 6u;
    let corner = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0))[vertex % 6u];
    let uv = (vec2<f32>(f32(quad % GRID_X), f32(quad / GRID_X)) + corner) / vec2<f32>(f32(GRID_X), f32(GRID_Y));
    var o: Seen;
    let depth = 0.9 - 0.1 * f32(index) - 0.05 * uv.x;
    o.position = vec4<f32>(uv * 2.0 - vec2<f32>(1.0), depth, 1.0);
    o.uv = uv * 7.0 + vec2<f32>(f32(index));
    o.layer = index;
    return o;
}
// What both ways read for the surface: four textures, as a material with a
// colour, a normal, a roughness and a metallic map has.
fn surface(uv: vec2<f32>) -> array<vec4<f32>, 4> {
    return array<vec4<f32>, 4>(
        textureSample(picture, smooth_sampler, uv),
        textureSample(picture, smooth_sampler, uv * 1.3 + vec2<f32>(0.1)),
        textureSample(picture, smooth_sampler, uv * 1.7 + vec2<f32>(0.2)),
        textureSample(picture, smooth_sampler, uv * 2.1 + vec2<f32>(0.3)));
}
fn normal_of(raw: vec4<f32>) -> vec3<f32> {
    return normalize(raw.xyz * 2.0 - vec3<f32>(1.0) + vec3<f32>(0.0, 0.0, 1.0));
}
// The rest of the light on a surface, which only the scene pass works out.
fn lit(read: array<vec4<f32>, 4>, uv: vec2<f32>) -> vec4<f32> {
    let n = normal_of(read[1]);
    var sum = vec3<f32>(0.0);
    for (var light = 0u; light < 12u; light++) {
        let to = normalize(vec3<f32>(sin(f32(light)), cos(f32(light)), 0.5) - vec3<f32>(uv, 0.0));
        sum += read[0].rgb * pow(max(dot(n, to), 0.0), 1.0 + 60.0 * read[2].x);
    }
    return vec4<f32>(sum, 1.0);
}
@fragment fn plain(v: Seen) -> @location(0) vec4<f32> {
    return lit(surface(v.uv), v.uv);
}
struct Wide {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) baked: vec4<f32>,
    @location(3) weight: vec4<f32>,
};
@fragment fn wide(v: Seen) -> Wide {
    let read = surface(v.uv);
    return Wide(lit(read, v.uv), vec4<f32>(normal_of(read[1]), read[2].x), read[0] * read[3], read[3]);
}
@fragment fn own(v: Seen) -> @location(0) vec4<u32> {
    let read = surface(v.uv);
    let slope = abs(dpdx(v.position.z)) + abs(dpdy(v.position.z));
    var mask = 0u;
    for (var index = 0; index < SAMPLES; index++) {
        let there = textureLoad(scene_depth, vec2<i32>(v.position.xy), index);
        mask |= u32(abs(there - v.position.z) <= slope + 1e-6) << u32(index);
    }
    if mask == 0u {
        discard;
    }
    let n = normal_of(read[1]);
    let baked = read[0] * read[3];
    return vec4<u32>(pack2x16snorm(n.xy), pack2x16float(baked.rg),
        (pack2x16float(vec2<f32>(baked.b, 0.0)) & 0xffffu) | (mask << 16u), pack4x8unorm(read[3]));
}
";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Plain,
    Wide,
    Own,
}

const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const WIDE: [wgpu::TextureFormat; 4] = [HDR, HDR, HDR, wgpu::TextureFormat::Rgba8Unorm];

fn source(samples: u32) -> String {
    let depth = if samples > 1 {
        "texture_depth_multisampled_2d"
    } else {
        "texture_depth_2d"
    };
    SHADER
        .replace("DEPTH", depth)
        .replace("SAMPLES", &format!("{samples}"))
        .replace("GRID_X", &format!("{}u", GRID[0]))
        .replace("GRID_Y", &format!("{}u", GRID[1]))
}

fn target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    samples: u32,
    read: bool,
) -> wgpu::TextureView {
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if read {
        usage |= wgpu::TextureUsages::TEXTURE_BINDING;
    }
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("Reflection input benchmark"),
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

struct Bench {
    pipelines: [wgpu::RenderPipeline; 3],
    /// Without the depth, for the pass that is attached to it, and with it.
    binds: [wgpu::BindGroup; 2],
    depth: wgpu::TextureView,
    colors: Vec<wgpu::TextureView>,
    resolved: Option<wgpu::TextureView>,
    packed: wgpu::TextureView,
    queries: wgpu::QuerySet,
    ticks: wgpu::Buffer,
    read: wgpu::Buffer,
}

impl Bench {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, samples: u32) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Reflection input benchmark"),
            source: wgpu::ShaderSource::Wgsl(source(samples).into()),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                ),
                entry(
                    1,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    2,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |way: Way| {
            let (entry, formats, count) = match way {
                Way::Plain => ("plain", &WIDE[..1], samples),
                Way::Wide => ("wide", &WIDE[..], samples),
                Way::Own => ("own", &[wgpu::TextureFormat::Rgba32Uint][..], 1),
            };
            let targets: Vec<_> = formats
                .iter()
                .map(|&format| Some(wgpu::ColorTargetState::from(format)))
                .collect();
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                primitive: Default::default(),
                depth_stencil: (way != Way::Own).then(|| wgpu::DepthStencilState {
                    format: crate::DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        };
        let picture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 256,
                height: 256,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texels: Vec<u8> = (0..256u32 * 256 * 4)
            .map(|index| (index.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        queue.write_texture(
            picture.as_image_copy(),
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256 * 4),
                rows_per_image: None,
            },
            picture.size(),
        );
        let picture = picture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let depth = target(device, crate::DEPTH, samples, true);
        let unused = target(device, crate::DEPTH, samples, true);
        let bind = |depth: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&picture),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            pipelines: [Way::Plain, Way::Wide, Way::Own].map(pipeline),
            binds: [bind(&unused), bind(&depth)],
            depth,
            colors: WIDE
                .iter()
                .map(|&format| target(device, format, samples, true))
                .collect(),
            resolved: (samples > 1).then(|| target(device, HDR, 1, true)),
            packed: target(device, wgpu::TextureFormat::Rgba32Uint, 1, true),
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: None,
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            ticks: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
        }
    }

    /// Milliseconds from the start of the scene pass to the end of the last.
    fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, way: Way) -> f64 {
        let mut encoder = device.create_command_encoder(&Default::default());
        let clear = |view, resolve_target| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let vertices = 0..GRID[0] * GRID[1] * 6;
        let count = if way == Way::Wide { 4 } else { 1 };
        let colors: Vec<_> = (self.colors[..count].iter().enumerate())
            .map(|(index, view)| clear(view, self.resolved.as_ref().filter(|_| index == 0)))
            .collect();
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &colors,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                    query_set: &self.queries,
                    beginning_of_pass_write_index: Some(0),
                    end_of_pass_write_index: (way != Way::Own).then_some(1),
                }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipelines[usize::from(way == Way::Wide)]);
            pass.set_bind_group(0, &self.binds[0], &[]);
            pass.draw(vertices.clone(), 0..LAYERS);
        }
        if way == Way::Own {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("own"),
                color_attachments: &[clear(&self.packed, None)],
                depth_stencil_attachment: None,
                timestamp_writes: Some(wgpu::RenderPassTimestampWrites {
                    query_set: &self.queries,
                    beginning_of_pass_write_index: None,
                    end_of_pass_write_index: Some(1),
                }),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipelines[2]);
            pass.set_bind_group(0, &self.binds[1], &[]);
            pass.draw(vertices, 0..LAYERS);
        }
        encoder.resolve_query_set(&self.queries, 0..2, &self.ticks, 0);
        encoder.copy_buffer_to_buffer(&self.ticks, 0, &self.read, 0, 16);
        queue.submit([encoder.finish()]);
        self.read
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.expect("mapped"));
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let ticks: [u64; 2] = {
            let view = self.read.slice(..).get_mapped_range().expect("mapped");
            *bytemuck::from_bytes(&view)
        };
        self.read.unmap();
        (ticks[1].saturating_sub(ticks[0])) as f64 * f64::from(queue.get_timestamp_period()) / 1e6
    }
}

#[test]
fn both_ways_of_the_benchmark_are_valid_shaders() {
    for samples in [1, 4] {
        super::tests::valid(&source(samples));
    }
}

#[test]
#[ignore = "benchmark: wider scene pass or a pass of its own for mirrors, 1080p, 1 and 4 samples"]
fn bench_reflection_input() {
    let harness = Harness::new([64, 64], 1);
    let (device, queue) = (&harness.render.device, &harness.render.queue);
    let load = || std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    eprintln!(
        "{} at {}x{}, {LAYERS} layers, median of {ROUNDS} rounds, load {}",
        harness.render.adapter.get_info().name,
        SIZE[0],
        SIZE[1],
        load().trim()
    );
    let ways = [Way::Plain, Way::Wide, Way::Own];
    for samples in [1, 4] {
        let bench = Bench::new(device, queue, samples);
        let mut times: [Vec<f64>; 3] = Default::default();
        for round in 0..ROUNDS + 5 {
            for step in 0..3 {
                let way = (round + step) % 3;
                let time = bench.draw(device, queue, ways[way]);
                if round >= 5 {
                    times[way].push(time);
                }
            }
        }
        let [plain, wide, own] = times.map(|mut times| {
            times.sort_by(f64::total_cmp);
            assert!(times[ROUNDS / 2] > 0.0, "the passes were timed");
            times[ROUNDS / 2]
        });
        eprintln!(
            "{samples} samples: scene {plain:.2} ms; three more targets +{:.2} ms; a pass of its own +{:.2} ms",
            wide - plain,
            own - plain
        );
    }
    eprintln!("load {}", load().trim());
}
