//! Read back the production texture owner on devices with and without BC enabled.
use super::{GpuTexture, Texture, TextureFormat};
use glam::Vec3;
use rot_assets::{cook_cache::CookCache, cooked_texture, AssetStore, TextureRole};
use std::{collections::BTreeSet, fs, sync::Arc};
use wgpu::util::DeviceExt;

#[test]
#[ignore = "requires offscreen Vulkan"]
fn texture_bc_gpu_probe() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter =
        pollster::block_on(instance.request_adapter(&Default::default())).expect("Vulkan adapter");
    let bc = wgpu::Features::TEXTURE_COMPRESSION_BC;
    let supported = adapter.features().contains(bc);
    let fixtures = fixtures();
    // The final fallback device catches any device-independent selection cache.
    let mut first_fallback: Vec<Vec<[f32; 4]>> = Vec::new();
    for required_features in [wgpu::Features::empty(), bc, wgpu::Features::empty()] {
        if required_features.contains(bc) && !supported {
            eprintln!("BC direct probe skipped: Vulkan adapter has no BC feature");
            continue;
        }
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_features,
            ..Default::default()
        }))
        .expect("Vulkan device");
        let enabled = required_features.contains(bc);
        assert_eq!(device.features().contains(bc), enabled);
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pipeline = sample_pipeline(&device);
        let mut results = Vec::new();
        for (original, cooked) in &fixtures {
            let gpu = GpuTexture::new(&device, &queue, cooked);
            let direct = enabled && cooked.width == 20;
            let expected = match (cooked.format, direct) {
                (TextureFormat::Bc1Srgb, true) => wgpu::TextureFormat::Bc1RgbaUnormSrgb,
                (TextureFormat::Bc3Srgb, true) => wgpu::TextureFormat::Bc3RgbaUnormSrgb,
                (TextureFormat::Bc4Unorm, true) => wgpu::TextureFormat::Bc4RUnorm,
                (TextureFormat::Bc5Unorm, true) => wgpu::TextureFormat::Bc5RgUnorm,
                (TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb, false) => {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                }
                (TextureFormat::Bc4Unorm, false) => wgpu::TextureFormat::R8Unorm,
                (TextureFormat::Bc5Unorm, false) => wgpu::TextureFormat::Rg8Unorm,
                _ => unreachable!(),
            };
            assert_eq!(gpu._texture.format(), expected);
            let logical_bytes = if direct {
                cooked.payload_bytes()
            } else {
                cooked.fallback_upload_bytes()
            };
            assert_eq!(gpu.bytes as usize, logical_bytes);
            assert_eq!(gpu._texture.mip_level_count() as usize, original.mips.len());
            assert_eq!(gpu._texture.width(), original.width);
            assert_eq!(gpu._texture.height(), original.height);

            let samples = read_samples(&device, &queue, &pipeline, &gpu, cooked);
            verify_samples(original, cooked, &samples);
            if let Some(first) = first_fallback.get(results.len()) {
                for (a, b) in first.iter().zip(&samples) {
                    if enabled {
                        for (&a, &b) in a.iter().zip(b) {
                            assert!((a - b).abs() <= 0.017, "{expected:?}: {a} != {b}");
                        }
                    } else {
                        assert_eq!(a, b);
                    }
                }
            }
            results.push(samples);
        }
        if first_fallback.is_empty() {
            first_fallback = results;
        }
        assert!(pollster::block_on(scope.pop()).is_none());
        eprintln!(
            "BC texture readback passed on {:?}, BC enabled={enabled}",
            adapter.get_info()
        );
    }
}

fn fixtures() -> Vec<(Texture, Arc<Texture>)> {
    let root = tempfile::tempdir().unwrap();
    let mut store = AssetStore::open(root.path()).unwrap();
    let mut original = Vec::new();
    for (width, height) in [(20u16, 12u16), (13, 9)] {
        for (index, (role, format)) in [
            (TextureRole::BaseColor, TextureFormat::Bc1Srgb),
            (TextureRole::BaseColor, TextureFormat::Bc3Srgb),
            (TextureRole::Roughness, TextureFormat::Bc4Unorm),
            (TextureRole::Normal, TextureFormat::Bc5Unorm),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("texture-{width}-{index}");
            let path = format!("{id}.tga");
            let mut bytes = vec![0; 18];
            bytes[2] = 2; // uncompressed true color
            bytes[12..14].copy_from_slice(&width.to_le_bytes());
            bytes[14..16].copy_from_slice(&height.to_le_bytes());
            bytes[16] = 32;
            bytes[17] = 0x28; // top origin, eight straight alpha bits
            for y in 0..height {
                for x in 0..width {
                    // Distinct last row and column expose edge/border mistakes.
                    let edge = u8::from(x == width - 1) * 31 + u8::from(y == height - 1) * 29;
                    let tone = 62 + (x + y) as u8 * 3 + edge;
                    let rgba = match format {
                        TextureFormat::Bc1Srgb => [tone, tone, tone, 255],
                        TextureFormat::Bc3Srgb => {
                            let alpha = match x {
                                0 => 0,
                                1 => 255,
                                _ => 48 + (x + y) as u8 * 4,
                            };
                            [tone, tone, tone, alpha]
                        }
                        TextureFormat::Bc4Unorm => [tone, 0, 0, 255],
                        TextureFormat::Bc5Unorm => {
                            let x = (f32::from(x) / f32::from(width - 1) - 0.5) * 0.52;
                            let y = (f32::from(y) / f32::from(height - 1) - 0.5) * 0.56;
                            let z = (1.0 - x * x - y * y).sqrt();
                            let [r, g, b] = [x, y, z].map(|v| ((v + 1.0) * 127.5).round() as u8);
                            [r, g, b, 255]
                        }
                        _ => unreachable!(),
                    };
                    bytes.extend([rgba[2], rgba[1], rgba[0], rgba[3]]);
                }
            }
            fs::write(root.path().join(&path), &bytes).unwrap();
            store.import_texture(&id, &path, role).unwrap();
            original.push((id.clone(), store.texture(&id).unwrap().clone(), format));
        }
    }
    let snapshot = store
        .export_snapshot(
            &original
                .iter()
                .map(|(id, _, _)| id.clone())
                .collect::<BTreeSet<_>>(),
        )
        .unwrap();
    let mut fixtures = Vec::new();
    snapshot
        .read_verified_build_payloads(&CookCache(root.path()), |id, payload| {
            let rot_assets::ExportPayload::Bytes(bytes) = payload else {
                unreachable!();
            };
            let (_, original, expected_format) =
                original.iter().find(|(key, _, _)| key == id).unwrap();
            let cooked = cooked_texture::decode(&bytes, original.role)?;
            assert_eq!(cooked.format, *expected_format);
            fixtures.push((original.clone(), Arc::new(cooked)));
            Ok(())
        })
        .unwrap();
    fixtures
}

fn sample_pipeline(device: &wgpu::Device) -> wgpu::ComputePipeline {
    let source = format!(
        "{}\n{}",
        crate::surface_shader(),
        r#"
@group(0) @binding(3) var<storage, read> sites: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read_write> output: array<vec4<f32>>;
@group(0) @binding(5) var probe_texture: texture_2d<f32>;
@group(0) @binding(6) var probe_sampler: sampler;

@compute @workgroup_size(32) fn probe(@builtin(global_invocation_id) invocation: vec3<u32>) {
    let index = invocation.x;
    if index >= arrayLength(&sites) { return; }
    let site = sites[index];
    let level = site.z;
    let dims = textureDimensions(probe_texture, level);
    let uv = (vec2<f32>(site.xy) + 0.5) / vec2<f32>(dims);
    let sampled = textureSampleLevel(probe_texture, probe_sampler, uv, f32(level));
    output[index] = sampled;
    if site.w != 0u {
        output[index] = vec4<f32>(normalize(tangent_normal(sampled.xyz, true)), sampled.a);
    }
}
"#
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("cooked texture sample readback"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("cooked texture sample readback"),
        layout: None,
        module: &module,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    })
}

fn read_samples(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::ComputePipeline,
    gpu: &GpuTexture,
    source: &Texture,
) -> Vec<[f32; 4]> {
    let normal = u32::from(source.format == TextureFormat::Bc5Unorm);
    let mut sites = Vec::new();
    for (level, mip) in source.mips.iter().enumerate() {
        for y in 0..mip.height {
            for x in 0..mip.width {
                sites.push([x, y, level as u32, normal]);
            }
        }
    }
    let sites_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("logical texel centers and mip levels"),
        contents: bytemuck::cast_slice(&sites),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let bytes = sites.len() as u64 * 16;
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes,
        mapped_at_creation: false,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes,
        mapped_at_creation: false,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 3,
                resource: sites_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: output.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&gpu.view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups((sites.len() as u32).div_ceil(32), 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &read, 0, bytes);
    queue.submit([encoder.finish()]);
    let (send, recv) = std::sync::mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    bytemuck::cast_slice(&read.slice(..).get_mapped_range().unwrap()).to_vec()
}

fn srgb_to_linear(byte: u8) -> f32 {
    let s = f32::from(byte) / 255.0;
    if s < 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn verify_samples(original: &Texture, cooked: &Texture, samples: &[[f32; 4]]) {
    let channels = original.format.bytes_per_pixel();
    let authored = original
        .mips
        .iter()
        .flat_map(|mip| mip.bytes.chunks_exact(channels));
    for (index, (source, actual)) in authored.zip(samples).enumerate() {
        let close = |a: f32, b: f32, tolerance: f32| {
            assert!(
                (a - b).abs() <= tolerance,
                "{:?} {}×{} texel {index}: {a} != {b} (tolerance {tolerance})",
                cooked.format,
                original.width,
                original.height
            );
        };
        match cooked.format {
            TextureFormat::Bc1Srgb | TextureFormat::Bc3Srgb => {
                for channel in 0..3 {
                    close(actual[channel], srgb_to_linear(source[channel]), 0.07);
                }
                let alpha_tolerance = if matches!(source[3], 0 | 255) {
                    0.0
                } else {
                    8.0 / 255.0
                };
                close(actual[3], f32::from(source[3]) / 255.0, alpha_tolerance);
            }
            TextureFormat::Bc4Unorm => close(actual[0], f32::from(source[0]) / 255.0, 8.0 / 255.0),
            TextureFormat::Bc5Unorm => {
                let from_unorm = |value| f32::from(value) * (2.0 / 255.0) - 1.0;
                let source_normal = Vec3::new(
                    from_unorm(source[0]),
                    from_unorm(source[1]),
                    from_unorm(source[2]),
                )
                .normalize();
                let dot = source_normal.dot(Vec3::from_slice(&actual[..3]));
                assert!(
                    dot >= 5.0f32.to_radians().cos(),
                    "BC5 normal direction at texel {index}: {dot}"
                );
            }
            _ => unreachable!(),
        }
    }
}
