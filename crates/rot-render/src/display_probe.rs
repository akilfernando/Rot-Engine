//! Quantitative SDR output check using the actual display composite.
use super::{configure_setup, Resources, HDR_COLOR};
use eframe::{egui, egui_wgpu};

const EXPOSURES: [f32; 3] = [-1.0, 0.0, 1.0];
// Binary fractions clear exactly into RGBA16F. At 0 EV the pairs bracket
// the toe transition (0.08) and highlight knee (0.8 before the offset).
const GRAYS: &[f64] = &[
    0.0,
    1.0 / 128.0,
    1.0 / 64.0,
    1.0 / 32.0,
    5.0 / 64.0,
    21.0 / 256.0,
    185.0 / 1024.0,
    0.5,
    51.0 / 64.0,
    103.0 / 128.0,
    1.0,
    4.0,
    16.0,
];
const COLORS: &[[f64; 3]] = &[
    [0.75, 0.125, 0.03125],
    [0.0625, 1.0, 0.25],
    [0.125, 0.25, 4.0],
    [8.0, 2.0, 0.5],
    [0.0, 0.5, 1.0],
];
pub(super) const BYTE_TOLERANCE: u8 = 1;
const FLOAT_TOLERANCE: f64 = 0.00002;

pub(super) fn swatches() -> impl Iterator<Item = [f64; 3]> {
    GRAYS
        .iter()
        .map(|&gray| [gray; 3])
        .chain(COLORS.iter().copied())
}

// Independent f64 evaluation of the pin's published equations (CC-BY-4.0).
// Khronos Group, Inc. (2024), PBR Neutral Specification:
// https://github.com/KhronosGroup/ToneMapping/blob/180b1a7bddec33f73fe41712a2963cc3ad8e5547/PBR_Neutral/README.md#pbr-neutral-specification
pub(super) fn sdr_reference(scene: [f64; 3], stops: f32) -> [f64; 3] {
    const FRESNEL: f64 = 0.04;
    const KNEE: f64 = 0.8 - FRESNEL;
    let exposed = scene.map(|channel| channel * 2.0_f64.powf(f64::from(stops)));
    let floor = exposed.into_iter().fold(f64::INFINITY, f64::min);
    let toe = if floor <= 2.0 * FRESNEL {
        floor - floor.powi(2) / (4.0 * FRESNEL)
    } else {
        FRESNEL
    };
    let corrected = exposed.map(|channel| channel - toe);
    let peak = corrected.into_iter().fold(0.0_f64, f64::max);
    let linear = if peak <= KNEE {
        corrected
    } else {
        let ceiling = 1.0 - (1.0 - KNEE).powi(2) / (peak + 1.0 - 2.0 * KNEE);
        let chroma = (1.0 + 0.15 * (peak - ceiling)).recip();
        corrected.map(|channel| ceiling * (chroma * channel / peak + (1.0 - chroma)))
    };
    // Standard sRGB encoding, independent of the renderer's framebuffer path.
    // https://www.w3.org/Graphics/Color/srgb
    linear.map(|channel| {
        assert!(channel.is_finite() && (0.0..=1.0).contains(&channel));
        if channel <= 0.0031308 {
            channel * 12.92
        } else {
            1.055 * channel.powf(1.0 / 2.4) - 0.055
        }
    })
}

/// Each output pixel samples one clear of the existing half-float scene
/// attachment. Use the real prepared composite pipeline and bind group.
fn composite_swatches(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
) -> Vec<u8> {
    let mut resources = Resources::new(device, queue, format, 1);
    assert!(resources.resize(
        device,
        queue,
        [1, 1],
        HDR_COLOR,
        1,
        &egui::Context::default()
    ));
    let view = resources.primary();
    let target = view.target.as_ref().unwrap();
    let size = wgpu::Extent3d {
        width: (GRAYS.len() + COLORS.len()) as u32,
        height: EXPOSURES.len() as u32,
        depth_or_array_layers: 1,
    };
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("SDR swatches"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let output_view = output.create_view(&Default::default());
    for (y, exposure) in EXPOSURES.into_iter().enumerate() {
        // Surface HDR processing, PBR Neutral ID zero, neutral grading, and
        // no AO, bloom, FXAA, selection, screen color script or debug bypass.
        let display = [
            [1.0, exposure, 0.0, 0.0],
            [0.0; 4],
            [1.0, 1.0, 0.0, 0.0],
            [0.0, 1.0, 1.0, 0.0],
        ];
        queue.write_buffer(&view.display_uniform, 0, bytemuck::bytes_of(&display));
        let mut encoder = device.create_command_encoder(&Default::default());
        for (x, [r, g, b]) in swatches().enumerate() {
            let attachment = |view, load| wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            };
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("known linear-light input"),
                color_attachments: &[Some(attachment(
                    &target.color,
                    wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                ))],
                ..Default::default()
            }));
            let load = if x == 0 && y == 0 {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("production SDR display composite"),
                color_attachments: &[Some(attachment(&output_view, load))],
                ..Default::default()
            });
            pass.set_pipeline(&resources.composite);
            pass.set_bind_group(0, &target.bind, &[]);
            pass.set_viewport(x as f32, y as f32, 1.0, 1.0, 0.0, 1.0);
            pass.draw(0..3, 0..1);
        }
        // The uniform is shared by this row's draws. Submit before writing
        // the next exposure so the queue cannot batch them with the wrong EV.
        queue.submit([encoder.finish()]);
    }

    let row_bytes = size.width * format.block_copy_size(None).unwrap();
    let stride = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("SDR swatch readback"),
        size: u64::from(stride) * u64::from(size.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    let (send, recv) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let mapped = readback.slice(..).get_mapped_range().unwrap();
    let bytes = mapped
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..row_bytes as usize].iter().copied())
        .collect();
    drop(mapped);
    readback.unmap();
    bytes
}

fn expected_samples() -> impl Iterator<Item = (f32, [f64; 3])> {
    EXPOSURES
        .into_iter()
        .flat_map(|ev| swatches().map(move |swatch| (ev, swatch)))
}

pub(super) fn code_error(pixel: &[u8; 4], reference: [f64; 3]) -> u8 {
    pixel[..3]
        .iter()
        .zip(reference)
        .map(|(actual, expected)| actual.abs_diff((expected * 255.0).round() as u8))
        .max()
        .unwrap()
}

#[test]
#[ignore = "requires GPU Vulkan adapter"]
fn sdr_display_reference_gpu_probe() {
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
    let info = adapter.get_info();
    eprintln!(
        "SDR display reference: {} ({:?}), {}",
        info.name, info.backend, info.driver_info
    );

    let width = GRAYS.len() + COLORS.len();
    for format in [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let bytes = composite_swatches(&device, &queue, format);
        let pixels = bytes.as_chunks::<4>().0;
        assert_eq!(pixels.len(), width * EXPOSURES.len());
        let mut worst = 0;
        for (pixel, (ev, swatch)) in pixels.iter().zip(expected_samples()) {
            let reference = sdr_reference(swatch, ev);
            let error = code_error(pixel, reference);
            worst = worst.max(error);
            assert_eq!(pixel[3], 255);
            assert!(error <= BYTE_TOLERANCE, "{format:?} {ev:+} EV {swatch:?}: GPU {pixel:?}, reference {reference:?}, error {error} codes");
        }
        // Dropping the +1 EV multiplier would instead return the real 0 EV row.
        let wrong_ev_error = pixels[width..2 * width]
            .iter()
            .zip(swatches())
            .map(|(pixel, swatch)| code_error(pixel, sdr_reference(swatch, 1.0)))
            .max()
            .unwrap();
        assert!(
            wrong_ev_error > 10,
            "exposure negative control: {wrong_ev_error} codes"
        );
        eprintln!("{format:?}: max reference error {worst} of 255; wrong-EV control {wrong_ev_error} codes");
    }

    // Capture the same manually encoded SDR result before integer conversion.
    let float_bytes = composite_swatches(&device, &queue, wgpu::TextureFormat::Rgba32Float);
    let floats = float_bytes.as_chunks::<16>().0;
    assert_eq!(floats.len(), width * EXPOSURES.len());
    let mut worst = 0.0_f64;
    for (index, (bytes, (ev, swatch))) in floats.iter().zip(expected_samples()).enumerate() {
        let channels = bytes.as_chunks::<4>().0;
        let pixel: [f64; 4] = std::array::from_fn(|i| f64::from(f32::from_le_bytes(channels[i])));
        let reference = sdr_reference(swatch, ev);
        for (actual, expected) in pixel[..3].iter().zip(reference) {
            assert!(actual.is_finite() && (0.0..=1.0).contains(actual));
            let error = (actual - expected).abs();
            worst = worst.max(error);
            assert!(
                error <= FLOAT_TOLERANCE,
                "float {ev:+} EV {swatch:?}: GPU {pixel:?}, reference {reference:?}"
            );
        }
        assert_eq!(pixel[3], 1.0);
        let column = index % width;
        if column < GRAYS.len() {
            assert_eq!(pixel[0], pixel[1]);
            assert_eq!(pixel[1], pixel[2]);
            if column == 0 {
                assert_eq!(pixel[0], 0.0);
            } else {
                let previous_red = f32::from_le_bytes(floats[index - 1][..4].try_into().unwrap());
                assert!(
                    pixel[0] >= f64::from(previous_red),
                    "gray ramp reverses at {ev:+} EV {swatch:?}"
                );
            }
        }
    }
    eprintln!("Rgba32Float SDR diagnostic: max reference error {worst:.9}");
}
