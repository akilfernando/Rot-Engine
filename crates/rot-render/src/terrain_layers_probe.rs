//! GPU probe: painted terrain layers blend by vertex colour in Surface HDR,
//! show their base in Legacy SDR, and draws without the flag still multiply
//! by vertex colour.
use super::super::*;

/// Vertex colour of each strip, left to right: all base, each layer in
/// turn, and half base, half layer 1.
const STRIPS: [[f32; 3]; 5] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [0.5, 0.0, 0.0],
];
const SIDE: u32 = 64;

fn solid(rgb: [u8; 3]) -> Arc<rot_assets::Texture> {
    Arc::new(rot_assets::Texture {
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 1,
        height: 1,
        mips: vec![rot_assets::TextureMip {
            width: 1,
            height: 1,
            bytes: vec![rgb[0], rgb[1], rgb[2], 255],
        }],
    })
}

/// Five side-by-side quads covering the view, each with one vertex colour.
fn strips() -> Arc<rot_assets::Mesh> {
    let mut vertices = Vec::new();
    let mut colors = Vec::new();
    let mut indices = Vec::new();
    for (index, rgb) in STRIPS.iter().enumerate() {
        let width = 2.0 / STRIPS.len() as f32;
        let (left, right) = (
            -1.0 + index as f32 * width,
            -1.0 + (index + 1) as f32 * width,
        );
        let first = vertices.len() as u32;
        for [x, y] in [[left, -1.0], [right, -1.0], [right, 1.0], [left, 1.0]] {
            vertices.push(rot_assets::Vertex {
                position: [x, y, 0.5],
                normal: [0.0, 0.0, 1.0],
            });
            let [r, g, b] = rgb.map(|value| (value * f32::from(u16::MAX)).round() as u16);
            colors.push([r, g, b, u16::MAX]);
        }
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    Arc::new(rot_assets::Mesh {
        texcoords: Some(vec![[0.5, 0.5]; vertices.len()]),
        vertices,
        indices,
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: Some(colors),
    })
}

fn instance(layered: bool) -> Instance {
    Instance {
        uv_transform: [1.0, 1.0, 0.0, 0.0],
        emission_color: [0.0; 4],
        pbr_params: [0.0, 1.0, 1.0, 1.0],
        pbr_maps: [0.0, 0.0, 0.0, -1.0],
        model: Mat4::IDENTITY.to_cols_array_2d(),
        normal: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, f32::from(u8::from(layered))],
        ],
        color: [1.0; 4],
        base_color: [1.0, 1.0, 1.0, 0.0],
        // Unlit: the albedo is the stored colour.
        response: [2.0, 0.0, 0.0, 0.0],
    }
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

/// Draw the strips with the Surface HDR pipeline and read linear RGB back
/// at the middle of each strip.
fn render_surface(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    r: &Resources,
    key: &BindingKey,
) -> Vec<[f32; 3]> {
    let gpu = &r.meshes["diagnostic"];
    let image = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain layer readback"),
        size: wgpu::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HDR_COLOR,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain layer depth"),
        size: image.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let row = SIDE * 8;
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("terrain layer pixels"),
        size: u64::from(row * SIDE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let view = image.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("terrain layer surface render"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(r.hdr_pipelines[&1].for_mesh(gpu, false, rot_scene::AlphaMode::Opaque));
        pass.set_bind_group(0, &r.primary().camera_bind, &[]);
        pass.set_bind_group(1, r.materials.bind(key), &[]);
        pass.set_bind_group(2, &r.primary().lighting.bind, &[]);
        pass.set_bind_group(3, r.primary().shadows.bind(), &[]);
        pass.set_vertex_buffer(0, gpu.vertices.slice(..));
        pass.set_vertex_buffer(1, gpu.uvs.as_ref().unwrap_or(&r.zero_uv).slice(..));
        pass.set_vertex_buffer(
            2,
            gpu.tangents
                .as_ref()
                .unwrap_or(&r.default_tangent)
                .slice(..),
        );
        pass.set_vertex_buffer(3, gpu.skin.as_ref().unwrap_or(&r.default_skin).slice(..));
        pass.set_index_buffer(gpu.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..gpu.count, 0, 0..1);
    }
    encoder.copy_texture_to_buffer(
        image.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(SIDE),
            },
        },
        image.size(),
    );
    queue.submit([encoder.finish()]);
    let (send, recv) = std::sync::mpsc::channel();
    read.slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
    read.unmap();
    let strip = SIDE as usize / STRIPS.len();
    (0..STRIPS.len())
        .map(|index| {
            let (x, y) = (index * strip + strip / 2, SIDE as usize / 2);
            let at = y * row as usize + x * 8;
            std::array::from_fn(|channel| {
                half_to_f32(u16::from_le_bytes([
                    bytes[at + channel * 2],
                    bytes[at + channel * 2 + 1],
                ]))
            })
        })
        .collect()
}

fn assert_strips(actual: &[[f32; 3]], expected: [[f32; 3]; 5], what: &str) {
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert!(
            actual
                .iter()
                .zip(expected)
                .all(|(a, e)| (a - e).abs() <= 0.01),
            "{what}: strip {index} expected {expected:?}, read {actual:?}"
        );
    }
}

#[test]
#[ignore = "GPU probe: needs a Vulkan adapter"]
fn terrain_layers_gpu_probe() {
    let gpu = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        flags: wgpu::InstanceFlags::VALIDATION,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(gpu.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("a Vulkan adapter");
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let errors = Arc::new(Mutex::new(Vec::new()));
    let recorded = errors.clone();
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        recorded.lock().unwrap().push(error.to_string());
    }));
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, 1);
    // Base white; layers yellow, cyan and magenta: none of them is a
    // vertex colour, so a blend and a multiply cannot be confused.
    let textures = [
        solid([255, 255, 255]),
        solid([255, 255, 0]),
        solid([0, 255, 255]),
        solid([255, 0, 255]),
    ];
    let layered = BindingKey {
        texture: Some("ground".into()),
        layers: [
            Some("yellow".into()),
            Some("cyan".into()),
            Some("magenta".into()),
        ],
        ..Default::default()
    };
    let plain = BindingKey {
        texture: Some("ground".into()),
        ..Default::default()
    };
    let inputs = |key: &BindingKey| MaterialTextureInputs {
        texture: Some(&textures[0]),
        layers: if key.layers[0].is_some() {
            [Some(&textures[1]), Some(&textures[2]), Some(&textures[3])]
        } else {
            [None; 3]
        },
        ..Default::default()
    };
    r.materials.prepare(
        &device,
        &queue,
        [(&layered, inputs(&layered)), (&plain, inputs(&plain))].into_iter(),
    );
    let mesh = strips();
    assert!(prepare_mesh(&device, &mut r.meshes, "diagnostic", &mesh).is_some());
    let identity = Mat4::IDENTITY.to_cols_array();
    queue.write_buffer(&r.primary().camera, 0, bytemuck::cast_slice(&identity));

    // Surface HDR, flagged: each strip shows the layer its colour selects.
    queue.write_buffer(
        &r.primary().instances,
        0,
        bytemuck::bytes_of(&instance(true)),
    );
    let blended = render_surface(&device, &queue, &r, &layered);
    assert!(
        errors.lock().unwrap().is_empty(),
        "validation errors: {:?}",
        errors.lock().unwrap()
    );
    assert_strips(
        &blended,
        [
            [1.0, 1.0, 1.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 0.5],
        ],
        "layered surface",
    );
    // Without the flag the same mesh multiplies the base by vertex colour,
    // as every draw did before layers.
    queue.write_buffer(
        &r.primary().instances,
        0,
        bytemuck::bytes_of(&instance(false)),
    );
    let tinted = render_surface(&device, &queue, &r, &plain);
    assert_strips(
        &tinted,
        [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.5, 0.0, 0.0],
        ],
        "unflagged surface",
    );
    // Legacy SDR: a layered draw shows its base only; an unflagged one
    // still multiplies. Through the shared material probe's renderer.

    let sdr = |r: &mut Resources, layered_draw: bool, key: &BindingKey| {
        queue.write_buffer(
            &r.primary().instances,
            0,
            bytemuck::bytes_of(&instance(layered_draw)),
        );
        let bytes = super::super::material_probe::render(&device, &queue, r, key);
        (0..STRIPS.len())
            .map(|index| {
                // material_probe::render draws at 64 by 64.
                let x = (index * 64 + 32) / STRIPS.len();
                let at = (32 * 64 + x) * 4;
                [0, 1, 2].map(|channel| i32::from(bytes[at + channel]))
            })
            .collect::<Vec<_>>()
    };
    let base_only = sdr(&mut r, true, &layered);
    assert!(
        base_only
            .iter()
            .all(|rgb| rgb.iter().all(|&value| (value - 255).abs() <= 2)),
        "legacy layered draws show the white base: {base_only:?}"
    );
    let multiplied = sdr(&mut r, false, &plain);
    assert!(
        multiplied[0].iter().all(|&value| value <= 2)
            && (multiplied[1][0] - 255).abs() <= 2
            && multiplied[1][1] <= 2
            && (multiplied[3][2] - 255).abs() <= 2
            && multiplied[3][0] <= 2,
        "legacy unflagged draws multiply by vertex colour: {multiplied:?}"
    );
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let errors = errors.lock().unwrap();
    assert!(errors.is_empty(), "validation errors: {errors:?}");
    eprintln!("GPU probe: terrain layers blend by vertex colour in Surface HDR, show the base in Legacy SDR, and unflagged draws still multiply by vertex colour");
}
