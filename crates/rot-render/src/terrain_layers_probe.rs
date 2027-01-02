//! GPU probe: painted terrain layers blend by vertex colour in Surface HDR,
//! show their base in Legacy SDR, and draws without the flag still multiply
//! by vertex colour. Each layer repeats at its own tiling multiplier.
use super::super::material_gpu::LAYER_TILING_WORD;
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
        sampling: Default::default(),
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

/// A two-texel black and white checker and its one-texel mip, as an
/// imported texture has.
fn checker() -> Arc<rot_assets::Texture> {
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::BaseColor,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
        width: 2,
        height: 1,
        mips: vec![
            rot_assets::TextureMip {
                width: 2,
                height: 1,
                bytes: vec![0, 0, 0, 255, 255, 255, 255, 255],
            },
            rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: vec![0, 0, 0, 255],
            },
        ],
    })
}

/// One quad covering the view, U running 0 to 1 left to right, painted
/// `rgb` (the shares of layers 1 to 3).
fn row(rgb: [f32; 3]) -> Arc<rot_assets::Mesh> {
    let [r, g, b] = rgb.map(|value| (value * f32::from(u16::MAX)).round() as u16);
    Arc::new(rot_assets::Mesh {
        vertices: [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .map(|[x, y]| rot_assets::Vertex {
                position: [x, y, 0.5],
                normal: [0.0, 0.0, 1.0],
            })
            .to_vec(),
        texcoords: Some(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        indices: vec![0, 1, 2, 0, 2, 3],
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: Some(vec![[r, g, b, u16::MAX]; 4]),
        shapes: Vec::new(),
        terrain: false,
    })
}

/// Where the middle row turns from dark to light or back.
fn colour_changes(row: &[[f32; 3]]) -> usize {
    row.windows(2)
        .filter(|pair| (pair[0][0] > 0.5) != (pair[1][0] > 0.5))
        .count()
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
        shapes: Vec::new(),
        terrain: false,
    })
}

fn instance(layered: bool) -> Instance {
    tiled_instance(layered, [1.0, 1.0, 0.0, 0.0])
}

fn tiled_instance(layered: bool, uv_transform: [f32; 4]) -> Instance {
    Instance {
        uv_transform,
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
    let row = render_row(device, queue, r, "diagnostic", None, key);
    let strip = SIDE as usize / STRIPS.len();
    (0..STRIPS.len())
        .map(|index| row[index * strip + strip / 2])
        .collect()
}

/// Draw a prepared mesh with the Surface HDR pipeline, or with a surface
/// function's bank, and read linear RGB back along the middle row.
fn render_row(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    r: &Resources,
    mesh: &str,
    surface: Option<&str>,
    key: &BindingKey,
) -> Vec<[f32; 3]> {
    let gpu = &r.meshes[mesh];
    let bank = match surface {
        Some(source) => r
            .surface_banks
            .get(1, source)
            .expect("the function compiled"),
        None => &r.hdr_pipelines[&1],
    };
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
        pass.set_pipeline(bank.for_mesh(gpu, false, rot_scene::AlphaMode::Opaque));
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
    (0..SIDE as usize)
        .map(|x| {
            let at = SIDE as usize / 2 * row as usize + x * 8;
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
    let tiling = per_layer_tiling(&device, &queue, &mut r);
    let normals = layer_normals(&device, &queue, &mut r);
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let errors = errors.lock().unwrap();
    assert!(errors.is_empty(), "validation errors: {errors:?}");
    eprintln!("GPU probe: terrain layers blend by vertex colour in Surface HDR, show the base in Legacy SDR, and unflagged draws still multiply by vertex colour; {tiling}; {normals}");
}

/// Per-layer tiling: a checker on the base and on layer 1, drawn across the
/// view at a material Tiling of 4 with an offset that keeps texel edges off
/// pixel centres. Returns the probe's summary line.
fn per_layer_tiling(device: &wgpu::Device, queue: &wgpu::Queue, r: &mut Resources) -> String {
    let checker = checker();
    let mut material = rot_scene::OpaqueMaterial {
        base_color_texture: Some("checker".into()),
        terrain_layers: vec!["checker".into()],
        ..Default::default()
    };
    let key = |material: &rot_scene::OpaqueMaterial| BindingKey {
        texture: Some("checker".into()),
        layers: [Some("checker".into()), None, None],
        surface: material.surface_shader.as_deref().map(str::to_owned),
        parameters: super::parameters(material),
        ..Default::default()
    };
    let trunk = key(&material);
    material.terrain_layer_tiling = vec![1.0];
    let one = key(&material);
    assert_eq!(one, trunk, "a multiplier of 1 is the trunk's binding");
    material.terrain_layer_tiling = vec![2.0];
    let double = key(&material);
    // Four f32 parameters beside the multiplier, on the same layered material.
    let source = "fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, a: f32, b: f32, c: f32, d: f32) -> vec3<f32> { return vec3(a, b, c + d); }";
    material.surface_shader = Some(source.into());
    material.shader_parameters = [("a", 0.2), ("b", 0.4), ("c", 0.3), ("d", 0.5)]
        .map(|(name, value)| (name.to_owned(), [value, 0.0, 0.0, 0.0]))
        .into();
    let shaded = key(&material);
    assert_eq!(
        shaded.parameters[LAYER_TILING_WORD],
        2.0_f32.to_bits(),
        "the multiplier sits after the parameters"
    );
    let inputs = MaterialTextureInputs {
        texture: Some(&checker),
        layers: [Some(&checker), None, None],
        ..Default::default()
    };
    r.materials.prepare(
        device,
        queue,
        [&trunk, &double, &shaded]
            .into_iter()
            .map(|key| (key, inputs)),
    );
    for (name, rgb) in [("base", [0.0; 3]), ("layer1", [1.0, 0.0, 0.0])] {
        assert!(prepare_mesh(device, &mut r.meshes, name, &row(rgb)).is_some());
    }
    queue.write_buffer(
        &r.primary().instances,
        0,
        bytemuck::bytes_of(&tiled_instance(true, [4.0, 1.0, 0.1, 0.0])),
    );
    let built = |r: &Resources| {
        let bank = &r.hdr_pipelines[&1];
        bank.built_variant_count() + bank.painted_variant_count()
    };
    let base = render_row(device, queue, r, "base", None, &trunk);
    let at_one = render_row(device, queue, r, "layer1", None, &trunk);
    let pipelines = built(r);
    let at_two = render_row(device, queue, r, "layer1", None, &double);
    let base_at_two = render_row(device, queue, r, "base", None, &double);
    assert_eq!(built(r), pipelines, "a new multiplier builds no pipeline");
    let changes = [&base, &at_one, &at_two, &base_at_two].map(|row| colour_changes(row));
    // Texel edges at 0.5 steps of U from 0.1 to 4.1: eight changes. The
    // layer ignores the 0.1 Offset (P5B-228): edges from 0 to 4 give seven
    // inside the view, and from 0 to 8 at a multiplier of 2, fifteen.
    assert_eq!(changes[0], 8, "the base at the material's Tiling: {base:?}");
    assert_eq!(changes[1], 7, "a multiplier of 1 repeats as the base does");
    assert_eq!(changes[2], 15, "a multiplier of 2 doubles the repeats");
    assert_eq!(base_at_two, base, "the base keeps the material's Tiling");
    // A different Offset moves the base but leaves the layer's pattern.
    queue.write_buffer(
        &r.primary().instances,
        0,
        bytemuck::bytes_of(&tiled_instance(true, [4.0, 1.0, 0.35, 0.2])),
    );
    let base_moved = render_row(device, queue, r, "base", None, &trunk);
    let layer_moved = render_row(device, queue, r, "layer1", None, &trunk);
    assert_ne!(base_moved, base, "the Offset moves the base");
    assert_eq!(layer_moved, at_one, "the Offset leaves the layer's pattern");
    queue.write_buffer(
        &r.primary().instances,
        0,
        bytemuck::bytes_of(&tiled_instance(true, [4.0, 1.0, 0.1, 0.0])),
    );
    // The surface function still reads its four parameters.
    let layout = r.pipeline_layouts[0].clone();
    r.surface_banks.ensure(
        device,
        &layout,
        (1, crate::LocalVariant::default()),
        source,
        Vec::new(),
        &eframe::egui::Context::default(),
    );
    r.surface_banks.finish_pending();
    let read = render_row(device, queue, r, "layer1", Some(source), &shaded);
    assert!(
        read.iter().all(|rgb| rgb
            .iter()
            .zip([0.2, 0.4, 0.8])
            .all(|(a, e)| (a - e).abs() <= 0.01)),
        "parameters a, b, c + d beside a multiplier: {:?}",
        read[SIDE as usize / 2]
    );
    format!(
        "layer tiling 1 and 2 give {} and {} colour changes, {pipelines} pipeline variant(s) throughout, four parameters read {:?}",
        changes[1],
        changes[2],
        read[SIDE as usize / 2]
    )
}

/// A normal map of upright ridges: one texel leans toward +U, the next
/// toward -U, 45 degrees each, and the one-texel mip is flat.
fn ridges() -> Arc<rot_assets::Texture> {
    Arc::new(rot_assets::Texture {
        sampling: Default::default(),
        role: rot_assets::TextureRole::Normal,
        format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::Normal),
        width: 2,
        height: 1,
        mips: vec![
            rot_assets::TextureMip {
                width: 2,
                height: 1,
                bytes: vec![218, 128, 218, 255, 38, 128, 218, 255],
            },
            rot_assets::TextureMip {
                width: 1,
                height: 1,
                bytes: vec![128, 128, 255, 255],
            },
        ],
    })
}

/// Brightest minus darkest red along a row.
fn contrast(row: &[[f32; 3]]) -> f32 {
    let (low, high) = row.iter().fold((f32::MAX, f32::MIN), |(low, high), rgb| {
        (low.min(rgb[0]), high.max(rgb[0]))
    });
    high - low
}

/// Layer normal maps, lit from the side by a sun toward +U: a strip
/// painted fully with a layer whose normal map is ridged shows the ridges,
/// the same strip without the map is even, a half blend with the flat base
/// shows about half the contrast, and the base's own Normal map shows the
/// same ridges. Once a layer has a map, a layer without one is flat.
/// Returns the probe's summary.
fn layer_normals(device: &wgpu::Device, queue: &wgpu::Queue, r: &mut Resources) -> String {
    let white = solid([255, 255, 255]);
    let ridge = ridges();
    let mut sun = rot_scene::Light::directional(None);
    sun.intensity = 1.0;
    let mut packet = PackedLighting::try_pack(&rot_scene::Lighting::Authored {
        ambient: rot_scene::Ambient {
            color: [0.0; 3],
            intensity: 0.0,
        },
        lights: BTreeMap::from([("sun".to_owned(), sun)]),
    })
    .unwrap()
    .uniform;
    let to_light = Vec3::new(0.6, 0.0, 0.8);
    packet.direction_to_light = [to_light.x, to_light.y, to_light.z, 0.0];
    r.primary_mut().lighting.prepare(queue, &packet);
    // Two white layers over a white base; only the normals differ.
    let key = |base: Option<&str>, normals: [Option<&str>; 2]| {
        let material = rot_scene::OpaqueMaterial {
            base_color_texture: Some("white".into()),
            normal_texture: base.map(str::to_owned),
            terrain_layers: vec!["white".into(), "white".into()],
            terrain_layer_normals: normals.map(|id| id.map(str::to_owned)).to_vec(),
            ..Default::default()
        };
        let bound = [normals[0], normals[1], None];
        BindingKey {
            texture: Some("white".into()),
            normal: base.map(str::to_owned),
            layers: [Some("white".into()), Some("white".into()), None],
            layer_normals: bound.map(|id| id.map(str::to_owned)),
            parameters: super::binding_parameters(&material, &bound),
            ..Default::default()
        }
    };
    let plain = key(None, [None, None]);
    let layered = key(None, [Some("ridge"), None]);
    let based = key(Some("ridge"), [None, None]);
    let unmapped = key(Some("ridge"), [None, Some("ridge")]);
    let keys = [&plain, &layered, &based, &unmapped];
    r.materials.prepare(
        device,
        queue,
        keys.into_iter().map(|key| {
            (
                key,
                MaterialTextureInputs {
                    texture: Some(&white),
                    normal: key.normal.as_ref().map(|_| &ridge),
                    layers: [Some(&white), Some(&white), None],
                    layer_normals: key
                        .layer_normals
                        .each_ref()
                        .map(|id| id.as_ref().map(|_| &ridge)),
                    ..Default::default()
                },
            )
        }),
    );
    assert!(prepare_mesh(device, &mut r.meshes, "half", &row([0.5, 0.0, 0.0])).is_some());
    let draw = |mesh: &str, key: &BindingKey| {
        let mapped = key.normal.is_some() || key.layer_normals.iter().any(Option::is_some);
        let mut lit = tiled_instance(true, [4.0, 1.0, 0.0, 0.0]);
        // Diffuse response, Normal map state and strength 1.
        lit.response = [0.0; 4];
        lit.pbr_maps = [0.0, f32::from(u8::from(mapped)), 0.0, -1.0];
        queue.write_buffer(&r.primary().instances, 0, bytemuck::bytes_of(&lit));
        render_row(device, queue, r, mesh, None, key)
    };
    let ridged = draw("layer1", &layered);
    let even = draw("layer1", &plain);
    let half = draw("half", &layered);
    let base = draw("base", &based);
    let base_even = draw("base", &plain);
    let flat_layer = draw("layer1", &unmapped);
    let mean = even.iter().map(|rgb| rgb[0]).sum::<f32>() / even.len() as f32;
    let (low, high) = ridged
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), rgb| {
            (low.min(rgb[0]), high.max(rgb[0]))
        });
    let [ridged, even, half, base, base_even, flat_layer] =
        [&ridged, &even, &half, &base, &base_even, &flat_layer].map(|row| contrast(row));
    assert!(mean > 0.2, "the sun lights the flat strip: {mean}");
    assert!(even < 0.02, "without the map the strip is even: {even}");
    assert!(
        high > mean + 0.15 && low < mean - 0.15,
        "the ridged layer is brighter and darker than the flat strip ({mean}): {low}..{high}"
    );
    assert!(
        (0.35 * ridged..0.7 * ridged).contains(&half),
        "a half blend with the flat base has about half the contrast: {half} of {ridged}"
    );
    assert!(base_even < 0.02, "a flat base is even: {base_even}");
    assert!(
        (ridged - base).abs() < 0.1 * ridged,
        "the base Normal map shows the same ridges: {base} and {ridged}"
    );
    assert!(
        flat_layer < 0.02,
        "a layer without a map is flat over a ridged base: {flat_layer}"
    );
    format!(
        "a ridged layer normal map gives contrast {ridged:.3} (flat {even:.3}), a half blend {half:.3}, the base Normal map {base:.3}, a layer without a map {flat_layer:.3}"
    )
}
