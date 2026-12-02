//! Research-only comparison. These operators receive the same resolved game attachment.
use super::display_probe::{code_error, sdr_reference, swatches, BYTE_TOLERANCE};
use super::*;
use half::f16;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{AntiAliasing, PostProcess};
use std::fs;
use std::path::{Path, PathBuf};

const TONY_DDS: &[u8] = include_bytes!("../fixtures/sdr/tony/tony_mc_mapface.dds");
const LUT_EDGE: u32 = 48;
const DDS_HEADER: usize = 148;
const RESOLUTION: [u32; 2] = [1920, 1080];
const OUTPUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const EXPOSURES: [f32; 3] = [-2.0, 0.0, 2.0];
const VIEWS: [&str; 2] = ["gallery", "night-market"];

fn lut_payload() -> &'static [u8] {
    assert_eq!(&TONY_DDS[..4], b"DDS ");
    assert_eq!(&TONY_DDS[84..88], b"DX10");
    let header_word = |offset| u32::from_le_bytes(TONY_DDS[offset..offset + 4].try_into().unwrap());
    assert_eq!([header_word(12), header_word(16), header_word(24)], [48; 3]);
    assert_eq!(header_word(28), 1);
    assert_eq!(header_word(128), 67); // DXGI_FORMAT_R9G9B9E5_SHAREDEXP
    assert_eq!(header_word(132), 4); // D3D10_RESOURCE_DIMENSION_TEXTURE3D
    assert_eq!(header_word(140), 1);
    let payload = &TONY_DDS[DDS_HEADER..];
    assert_eq!(payload.len(), LUT_EDGE.pow(3) as usize * 4);
    payload
}

// Double-precision evaluation of the upstream HLSL sampling contract. This
// reads packed RGB9E5 on the CPU, separate from the Vulkan sampler.
fn tony_linear(rgb: [f64; 3]) -> [f64; 3] {
    let grid = rgb.map(|value| 47.0 * (value / (value + 1.0)));
    let low = grid.map(|axis| axis.floor() as usize);
    let high = low.map(|i| (i + 1).min(47));
    let t = std::array::from_fn::<_, 3, _>(|i| grid[i] - low[i] as f64);
    let payload = &TONY_DDS[DDS_HEADER..];
    let texel = |[x, y, z]: [usize; 3]| {
        let offset = 4 * ((z * 48 + y) * 48 + x);
        let word = u32::from_le_bytes(payload[offset..offset + 4].try_into().unwrap());
        let scale = 2.0_f64.powi((word >> 27) as i32 - 24);
        [0, 9, 18].map(|shift| f64::from((word >> shift) & 511) * scale)
    };
    let mut result = [0.0; 3];
    for corner in 0..8 {
        let mut address = low;
        let mut weight = 1.0;
        for axis in 0..3 {
            if corner & (1 << axis) != 0 {
                address[axis] = high[axis];
                weight *= t[axis];
            } else {
                weight *= 1.0 - t[axis];
            }
        }
        for (result, component) in result.iter_mut().zip(texel(address)) {
            *result += component * weight;
        }
    }
    result
}

#[derive(Clone, Copy, Debug)]
enum Operator {
    Neutral,
    Tony,
}

impl Operator {
    fn name(self) -> &'static str {
        match self {
            Self::Neutral => "pbr-neutral",
            Self::Tony => "tony",
        }
    }

    fn reference(self, rgb: [f64; 3], ev: f32) -> [f64; 3] {
        let rgb = rgb.map(|channel| channel.max(0.0));
        match self {
            Self::Neutral => sdr_reference(rgb, ev),
            Self::Tony => tony_linear(rgb.map(|x| x * 2.0_f64.powf(f64::from(ev)))).map(|x| {
                // A convex blend of exact 1.0 texels can round just above 1.0.
                assert!((0.0..=1.0 + 1e-12).contains(&x));
                let x = x.min(1.0);
                if x <= 0.0031308 {
                    x * 12.92
                } else {
                    1.055 * x.powf(1.0 / 2.4) - 0.055
                }
            }),
        }
    }
}

const OPERATORS: [Operator; 2] = [Operator::Neutral, Operator::Tony];

struct TonyGpu {
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
}

impl TonyGpu {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        production_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let size = wgpu::Extent3d {
            width: LUT_EDGE,
            height: LUT_EDGE,
            depth_or_array_layers: LUT_EDGE,
        };
        let lut = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("upstream Tony RGB9E5 LUT"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgb9e5Ufloat,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            lut.as_image_copy(),
            lut_payload(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(LUT_EDGE * 4),
                rows_per_image: Some(LUT_EDGE),
            },
            size,
        );
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("research LUT binding"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Tony trilinear clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("research LUT binding"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        &lut.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("research composite layout"),
            bind_group_layouts: &[Some(production_layout), Some(&layout)],
            immediate_size: 0,
        });
        let production = include_str!("composite.wgsl");
        let call = "c = pbr_neutral(c);";
        assert_eq!(production.matches(call).count(), 1);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shipping composite with Tony replacing the PBR Neutral call"),
            source: wgpu::ShaderSource::Wgsl(
                (production.replacen(call, "c = tony(c);", 1) + include_str!("matched_sdr.wgsl"))
                    .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("SDR research Tony composite"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_display_gamma"),
                compilation_options: Default::default(),
                targets: &[Some(OUTPUT.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, bind }
    }
}

fn size([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn output_texture(device: &wgpu::Device, dimensions: [u32; 2]) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("matched SDR output"),
        size: size(dimensions),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OUTPUT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn read_buffer(device: &wgpu::Device, buffer: &wgpu::Buffer) -> Vec<u8> {
    let slice = buffer.slice(..);
    let (send, recv) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        send.send(result).unwrap()
    });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let bytes = slice.get_mapped_range().unwrap().to_vec();
    buffer.unmap();
    bytes
}

pub(super) fn read_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Vec<u8> {
    let dimensions = texture.size();
    let row_size = dimensions.width * texture.format().block_copy_size(None).unwrap();
    let stride = row_size.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("matched SDR readback"),
        size: u64::from(stride) * u64::from(dimensions.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(dimensions.height),
            },
        },
        dimensions,
    );
    queue.submit([encoder.finish()]);
    let bytes = read_buffer(device, &buffer);
    if stride == row_size {
        return bytes;
    }
    bytes
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..row_size as usize].iter().copied())
        .collect()
}

fn attachment(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        depth_slice: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            store: wgpu::StoreOp::Store,
        },
    }
}

struct Composite<'a> {
    production: &'a wgpu::RenderPipeline,
    tony: &'a TonyGpu,
    scene: &'a wgpu::BindGroup,
}

impl Composite<'_> {
    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        operator: Operator,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(operator.name()),
            color_attachments: &[Some(attachment(output))],
            timestamp_writes,
            ..Default::default()
        });
        match operator {
            Operator::Neutral => pass.set_pipeline(self.production),
            Operator::Tony => {
                pass.set_pipeline(&self.tony.pipeline);
                pass.set_bind_group(1, &self.tony.bind, &[]);
            }
        }
        pass.set_bind_group(0, self.scene, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn set_exposure(queue: &wgpu::Queue, view: &ViewResources, size: [u32; 2], ev: f32) {
    let neutral_grade = [
        [1.0, ev, 0.0, 0.0],
        [0.0; 4],
        [1.0, 1.0, 0.0, 0.0],
        [0.0, 1.0 / size[0] as f32, 1.0 / size[1] as f32, 0.0],
    ];
    queue.write_buffer(&view.display_uniform, 0, bytemuck::bytes_of(&neutral_grade));
}

fn linear_pixels(bytes: &[u8]) -> impl Iterator<Item = [f64; 3]> + '_ {
    bytes.as_chunks::<8>().0.iter().map(|pixel| {
        std::array::from_fn(|channel| {
            let start = channel * 2;
            f64::from(f16::from_le_bytes([pixel[start], pixel[start + 1]]).to_f32())
        })
    })
}

fn write_ppm(path: &Path, [width, height]: [u32; 2], bytes: &[u8]) {
    let mut bytes_ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
    bytes_ppm.reserve(width as usize * height as usize * 3);
    for pixel in bytes.as_chunks::<4>().0 {
        bytes_ppm.extend_from_slice(&pixel[..3]);
    }
    fs::write(path, bytes_ppm).unwrap();
}

#[test]
fn sdr_matched_loads_authored_camera_fixtures() {
    for index in 0..VIEWS.len() {
        let scene = load_scene(index);
        assert!(scene.gameplay_camera.is_some());
        ComponentSession::new(scene.clone()).expect("authoring scene is valid");
        component_preview::project(&scene).expect("authored scene projects with camera");
    }
}

fn load_scene(index: usize) -> ComponentScene {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(match index {
        0 => "../../examples/rot-yard/gallery.scene.json",
        1 => "fixtures/sdr/night-market.scene.json",
        _ => unreachable!("two authored views in the study"),
    });
    ComponentScene::open(path).expect("authored v23 comparison scene")
}

#[test]
fn sdr_tony_reference_matches_pinned_hlsl_examples() {
    lut_payload();
    // scripts/compare_sdr_references.py --fetch with the pinned upstream DDS/HLSL.
    for (rgb, expected) in [
        ([0.0; 3], [0.000137; 3]),
        ([0.18; 3], [0.170101, 0.170021, 0.170044]),
        ([1.0; 3], [0.554443, 0.553955, 0.554688]),
        ([4.0, 1.0, 0.25], [0.948203, 0.496875, 0.255469]),
        ([4.0, 0.1, 0.1], [0.980804, 0.227250, 0.171326]),
        ([0.1, 0.1, 4.0], [0.133704, 0.283132, 0.968692]),
    ] {
        for (channel, value) in tony_linear(rgb).into_iter().zip(expected) {
            assert!(
                (channel - value).abs() <= 0.00000051,
                "{rgb:?}: {channel} != {value}"
            );
        }
    }
}

fn render_game_attachment(
    render: &egui_wgpu::RenderState,
    ctx: &egui::Context,
    scene: &ComponentScene,
) {
    let preview = component_preview::project(scene).expect("project frozen authored camera");
    let [width, height] = RESOLUTION;
    let frame =
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
    let mut navigation = NavigationOptions {
        show_controls: false,
        show_editor_grid: false,
        enabled: false,
        player_view: true,
        shader_time: Some(0.0),
        ..Default::default()
    };
    let mut egui_output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(frame),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::no_frame().show(ui, |ui| {
                let surface = allocate_viewport(ui, preview.scene(), &[], &mut navigation);
                preview.render(
                    ui,
                    &[],
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &mut navigation,
                    surface,
                );
            });
        },
    );
    let jobs = ctx.tessellate(egui_output.shapes, egui_output.pixels_per_point);
    let screen = egui_wgpu::ScreenDescriptor {
        size_in_pixels: RESOLUTION,
        pixels_per_point: egui_output.pixels_per_point,
    };
    let mut encoder = render.device.create_command_encoder(&Default::default());
    let mut renderer = render.renderer.write();
    for (id, deltas) in &egui_output.textures_delta.set {
        for delta in deltas {
            renderer.update_texture(&render.device, &render.queue, *id, delta);
        }
    }
    let callbacks =
        renderer.update_buffers(&render.device, &render.queue, &mut encoder, &jobs, &screen);
    let screen_texture = output_texture(&render.device, RESOLUTION);
    let screen_view = screen_texture.create_view(&Default::default());
    {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("offscreen game viewport"),
                color_attachments: &[Some(attachment(&screen_view))],
                ..Default::default()
            })
            .forget_lifetime();
        renderer.render(&mut pass, &jobs, &screen);
    }
    render
        .queue
        .submit(callbacks.into_iter().chain([encoder.finish()]));
    for id in &egui_output.textures_delta.free {
        renderer.free_texture(id);
    }
    egui_output.textures_delta.clear();
}

/// 256 samples per row. The last row keeps mixed sign inputs separate, each
/// signed sample followed by its explicitly nonnegative counterpart.
const SWATCH_RESOLUTION: [u32; 2] = [256, 6];

fn swatch_input() -> Vec<[u16; 4]> {
    let known: Vec<_> = swatches().collect();
    (0..SWATCH_RESOLUTION[1])
        .flat_map(|row| {
            let samples = &known;
            (0..SWATCH_RESOLUTION[0]).map(move |x| {
                let t = f64::from(x) / f64::from(SWATCH_RESOLUTION[0] - 1);
                let [r, g, b] = match row {
                    0 => [0.25 * t * t; 3],
                    1 => [0.5 * 32.0_f64.powf(t); 3],
                    2 => [0.1, 0.55, 1.0].map(|c| c * 0.5 * 64.0_f64.powf(t)),
                    3 => [1.0, 0.03, 0.4].map(|c| c * 0.5 * 64.0_f64.powf(t)),
                    4 => samples[x as usize % samples.len()],
                    _ => {
                        let colors = [
                            [-2.0, 0.125, 1.0],
                            [4.0, -1.0, 0.5],
                            [-0.5, 8.0, -0.001],
                            [-8.0, -1.0, -1.0],
                            [-0.125, 0.0, 0.0],
                        ];
                        let sample = colors[(x as usize / 2) % colors.len()];
                        if x % 2 == 0 {
                            sample
                        } else {
                            sample.map(|v: f64| v.max(0.0))
                        }
                    }
                };
                [r, g, b, 1.0].map(|channel| f16::from_f64(channel).to_bits().to_le())
            })
        })
        .collect()
}

fn uploaded_swatches(render: &egui_wgpu::RenderState) -> Resources {
    let mut resources = Resources::new(&render.device, &render.queue, OUTPUT, 1);
    assert!(resources.resize(
        &render.device,
        &render.queue,
        SWATCH_RESOLUTION,
        HDR_COLOR,
        1,
        &egui::Context::default(),
    ));
    let target = resources.primary().target.as_ref().unwrap();
    render.queue.write_texture(
        target.color.texture().as_image_copy(),
        bytemuck::cast_slice(&swatch_input()),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SWATCH_RESOLUTION[0] * 8),
            rows_per_image: Some(SWATCH_RESOLUTION[1]),
        },
        size(SWATCH_RESOLUTION),
    );
    resources
}

fn reference_error(raw: &[u8], encoded: &[u8], operator: Operator, ev: f32, stride: usize) -> u8 {
    assert_eq!(raw.len(), encoded.len() * 2);
    let mut worst = 0;
    for (index, (input, pixel)) in linear_pixels(raw)
        .zip(encoded.as_chunks::<4>().0)
        .enumerate()
        .step_by(stride)
    {
        assert_eq!(pixel[3], 255);
        let reference = operator.reference(input, ev);
        let error = code_error(pixel, reference);
        worst = worst.max(error);
        assert!(
            error <= BYTE_TOLERANCE,
            "{operator:?}, {ev:+} EV pixel {index}: {input:?} -> {pixel:?}, ref {reference:?}, {error} codes"
        );
    }
    worst
}

fn check_swatch_rows(encoded: &[u8]) {
    let pixels = encoded.as_chunks::<4>().0;
    let width = SWATCH_RESOLUTION[0] as usize;
    assert_eq!(pixels[0], [0, 0, 0, 255]);
    for ramp in pixels[..width * 2].chunks_exact(width) {
        for [r, g, b, _] in ramp {
            assert!(r.abs_diff(*g) <= 1 && g.abs_diff(*b) <= 1);
        }
        // The shipped lab tolerates one code of quantization variation.
        assert!(ramp
            .windows(2)
            .all(|p| p[1][0].saturating_add(1) >= p[0][0]));
    }
    let (pairs, remainder) = pixels[width * 5..].as_chunks::<2>();
    assert!(remainder.is_empty());
    assert!(pairs.iter().all(|[negative, clamped]| negative == clamped));
}

struct Study<'a> {
    render: &'a egui_wgpu::RenderState,
    tony: &'a TonyGpu,
    out: Option<&'a Path>,
}

impl Study<'_> {
    fn capture(&self, resources: &Resources, name: &str, exposures: &[f32], save_linear: bool) {
        let view = resources.primary();
        let target = view.target.as_ref().expect("resolved game target");
        assert_eq!(target.format, HDR_COLOR);
        let dimensions = target.size;
        let device = &self.render.device;
        let queue = &self.render.queue;
        let raw = read_texture(device, queue, target.color.texture());
        let mut range = [f64::INFINITY, f64::NEG_INFINITY];
        for rgb in linear_pixels(&raw) {
            for value in rgb {
                assert!(value.is_finite(), "non-finite scene attachment in {name}");
                range[0] = range[0].min(value);
                range[1] = range[1].max(value);
            }
        }
        let swatches = dimensions == SWATCH_RESOLUTION;
        if swatches {
            assert!(range[0] < -1.0 && range[1] >= 32.0, "{range:?}");
        } else {
            assert!(range[0] >= 0.0 && range[1] >= 2.0, "{name}: {range:?}");
            if name != "gallery" {
                assert!(
                    range[0] < 0.02,
                    "night fixture needs dark material: {range:?}"
                );
            }
        }
        if let Some(out) = self.out.filter(|_| save_linear) {
            fs::write(
                out.join(format!(
                    "{name}-{0}x{1}.rgba16f",
                    dimensions[0], dimensions[1]
                )),
                &raw,
            )
            .unwrap();
        }
        let output = output_texture(device, dimensions);
        let output_view = output.create_view(&Default::default());
        let composite = Composite {
            production: &resources.composite,
            tony: self.tony,
            scene: &target.bind,
        };
        for &ev in exposures {
            set_exposure(queue, view, dimensions, ev);
            for operator in OPERATORS {
                let mut encoder = device.create_command_encoder(&Default::default());
                composite.draw(&mut encoder, &output_view, operator, None);
                queue.submit([encoder.finish()]);
                let encoded = read_texture(device, queue, &output);
                let stride = if swatches { 1 } else { 67 };
                let error = reference_error(&raw, &encoded, operator, ev, stride);
                if swatches {
                    check_swatch_rows(&encoded);
                    let axis_control = linear_pixels(&raw)
                        .zip(encoded.as_chunks::<4>().0)
                        .map(|([r, g, b], actual)| {
                            code_error(actual, operator.reference([b, g, r], ev))
                        })
                        .max()
                        .unwrap();
                    assert!(
                        axis_control > 10,
                        "R/B axis negative control only differed by {axis_control} codes"
                    );
                }
                let pixels = encoded.as_chunks::<4>().0;
                let black = pixels.iter().filter(|p| p[..3] == [0, 0, 0]).count();
                let at_255 = pixels.iter().filter(|p| p[..3].contains(&255)).count();
                eprintln!(
                    "{name} {ev:+} EV {}: maximum reference error={error}/255, any channel at 255={at_255}/{}, black={black}, linear channel range={range:?}, reference stride={stride}",
                    operator.name(),
                    pixels.len(),
                );
                if let Some(out) = self.out {
                    write_ppm(
                        &out.join(format!("{name}-ev{ev:+}-{}.ppm", operator.name())),
                        dimensions,
                        &encoded,
                    );
                }
            }
        }
    }
}

fn renderer() -> egui_wgpu::RenderState {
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
    eprintln!(
        "Matched SDR {:?}; {RESOLUTION:?} Rec.709 RGBA16F to RGBA8Unorm + shader sRGB; LUT {} bytes",
        adapter.get_info(),
        lut_payload().len()
    );
    let renderer = egui_wgpu::Renderer::new(&device, OUTPUT, Default::default());
    egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device,
        queue,
        target_format: OUTPUT,
        renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
    }
}

fn comparison_scene(index: usize) -> ComponentScene {
    let mut scene = load_scene(index);
    // Lighting/geometry/cameras come from the authored game. The test isolates
    // picture formation by holding post effects, art filters and exposure neutral.
    scene.post_process = Some(PostProcess {
        anti_aliasing: AntiAliasing::Msaa4x,
        ..Default::default()
    });
    scene.screen_color = None;
    scene
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn sdr_matched_scene_gpu_probe() {
    let out = std::env::var_os("ROT_MATCHED_SDR_OUT").map(PathBuf::from);
    if let Some(out) = &out {
        fs::create_dir_all(out).expect("create comparison output directory");
    }
    let ctx = egui::Context::default();
    let render = renderer();
    let metrics = install(&render);
    let synthetic = uploaded_swatches(&render);
    let tony = TonyGpu::new(&render.device, &render.queue, &synthetic.composite_layout);
    // The synthetic and real Resources own structurally equivalent ABI layouts,
    // but use a candidate pipeline created against the actual game's layout.
    let swatch_study = Study {
        render: &render,
        tony: &tony,
        out: out.as_deref(),
    };
    swatch_study.capture(&synthetic, "swatches", &EXPOSURES, true);
    let game_tony = {
        let renderer = render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        TonyGpu::new(&render.device, &render.queue, &resources.composite_layout)
    };
    let game = Study {
        render: &render,
        tony: &game_tony,
        out: out.as_deref(),
    };
    for (index, view_name) in VIEWS.into_iter().enumerate() {
        let mut scene = comparison_scene(index);
        maintain_assets(&render, &ctx).unwrap();
        render_game_attachment(&render, &ctx, &scene);
        {
            let stats = metrics.lock().unwrap();
            assert!(stats.display_applied_hdr);
            assert_eq!(stats.sample_count, 4);
        }
        {
            let renderer = render.renderer.read();
            let resources = renderer.callback_resources.get::<Resources>().unwrap();
            assert_eq!(
                resources.primary().target.as_ref().unwrap().size,
                RESOLUTION
            );
            game.capture(resources, view_name, &EXPOSURES, true);
        }

        // Five deterministic positions are enough to expose large contour
        // changes in the sign gradients without involving simulation time.
        if index == 1 && out.is_some() {
            let camera_index = scene
                .objects
                .iter()
                .position(|obj| obj.id == "camera")
                .unwrap();
            for (frame, offset) in [-0.24, -0.12, 0.0, 0.12, 0.24].into_iter().enumerate() {
                scene.objects[camera_index].transform.translation[0] = offset;
                render_game_attachment(&render, &ctx, &scene);
                let renderer = render.renderer.read();
                let resources = renderer.callback_resources.get::<Resources>().unwrap();
                game.capture(resources, &format!("motion-{frame:02}"), &[0.0], false);
            }
        }
    }
}

const TIMED_PASSES: u32 = 120;
const WARM_PASSES: u32 = 16;
const TRIALS: usize = 5;

fn timed_composite(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    composite: &Composite<'_>,
    output: &wgpu::TextureView,
    operator: Operator,
) -> Vec<f64> {
    let query_count = TIMED_PASSES * 2;
    let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("SDR composite timestamps"),
        ty: wgpu::QueryType::Timestamp,
        count: query_count,
    });
    let bytes = u64::from(query_count) * wgpu::QUERY_SIZE as u64;
    let new_buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SDR composite timestamps"),
            size: bytes,
            usage,
            mapped_at_creation: false,
        })
    };
    let resolve = new_buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
    let readback = new_buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
    let mut encoder = device.create_command_encoder(&Default::default());
    for _ in 0..WARM_PASSES {
        composite.draw(&mut encoder, output, operator, None);
    }
    for index in 0..TIMED_PASSES {
        composite.draw(
            &mut encoder,
            output,
            operator,
            Some(wgpu::RenderPassTimestampWrites {
                query_set: &queries,
                beginning_of_pass_write_index: Some(index * 2),
                end_of_pass_write_index: Some(index * 2 + 1),
            }),
        );
    }
    encoder.resolve_query_set(&queries, 0..query_count, &resolve, 0);
    encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, Some(bytes));
    queue.submit([encoder.finish()]);
    let timestamps = read_buffer(device, &readback);
    let period_ns = f64::from(queue.get_timestamp_period());
    timestamps
        .as_chunks::<16>()
        .0
        .iter()
        .map(|pair| {
            let start = u64::from_le_bytes(pair[..8].try_into().unwrap());
            let end = u64::from_le_bytes(pair[8..].try_into().unwrap());
            assert!(end > start && period_ns > 0.0);
            (end - start) as f64 * period_ns / 1000.0
        })
        .collect()
}

fn quantiles_us(samples: &[f64]) -> [f64; 4] {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    [0.0, 0.5, 0.95, 1.0].map(|p| sorted[((sorted.len() - 1) as f64 * p).round() as usize])
}

#[test]
#[ignore = "requires quiet Vulkan GPU and render-pass timestamps"]
fn bench_sdr_matched_scene_gpu() {
    let render = renderer();
    let info = render.adapter.get_info();
    assert_ne!(
        info.device_type,
        wgpu::DeviceType::Cpu,
        "software adapters are not GPU timing evidence"
    );
    assert!(
        render
            .device
            .features()
            .contains(wgpu::Features::TIMESTAMP_QUERY),
        "adapter does not support render-pass timestamps"
    );
    let optional_output = std::env::var_os("ROT_MATCHED_SDR_OUT").map(PathBuf::from);
    let mut csv = String::from("view,trial,operator,pass,microseconds\n");
    let ctx = egui::Context::default();
    install(&render);
    let tony = {
        let renderer = render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        TonyGpu::new(&render.device, &render.queue, &resources.composite_layout)
    };
    let output = output_texture(&render.device, RESOLUTION).create_view(&Default::default());
    for (index, view_name) in VIEWS.into_iter().enumerate() {
        maintain_assets(&render, &ctx).unwrap();
        render_game_attachment(&render, &ctx, &comparison_scene(index));
        let renderer = render.renderer.read();
        let resources = renderer.callback_resources.get::<Resources>().unwrap();
        let view = resources.primary();
        let target = view.target.as_ref().unwrap();
        assert_eq!(target.size, RESOLUTION);
        assert_eq!(target.format, HDR_COLOR);
        set_exposure(&render.queue, view, RESOLUTION, 0.0);
        let composite = Composite {
            production: &resources.composite,
            tony: &tony,
            scene: &target.bind,
        };
        for trial in 0..TRIALS {
            let order = if (trial + index) % 2 == 0 {
                OPERATORS
            } else {
                [Operator::Tony, Operator::Neutral]
            };
            for operator in order {
                let elapsed =
                    timed_composite(&render.device, &render.queue, &composite, &output, operator);
                let [min, median, p95, max] = quantiles_us(&elapsed);
                eprintln!(
                    "{view_name} trial {} {}: {TIMED_PASSES} passes, {WARM_PASSES} warmup, min/median/p95/max {:.2}/{:.2}/{:.2}/{:.2} us",
                    trial + 1,
                    operator.name(),
                    min,
                    median,
                    p95,
                    max,
                );
                if optional_output.is_some() {
                    use std::fmt::Write;
                    for (pass, microseconds) in elapsed.into_iter().enumerate() {
                        writeln!(
                            &mut csv,
                            "{view_name},{},{},{pass},{microseconds}",
                            trial + 1,
                            operator.name()
                        )
                        .unwrap();
                    }
                }
            }
        }
    }
    if let Some(out) = optional_output {
        fs::create_dir_all(&out).expect("create timing output directory");
        fs::write(out.join("composite-microseconds.csv"), csv)
            .expect("write raw paired trial measurements");
    }
}
