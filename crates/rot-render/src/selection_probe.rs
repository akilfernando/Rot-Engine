//! Visible-fragment selection contract in the existing opt-in Vulkan probe.
//! No golden screenshots: selection must leave occluders and material interiors alone.
use super::*;

pub(super) fn verify(device: &wgpu::Device, queue: &wgpu::Queue) {
    let mesh = Arc::new(
        rot_assets::parse_obj(
            b"v -1 -1 0.5\nv 1 -1 0.5\nv 1 1 0.5\nv -1 1 0.5\nf 1 2 3\nf 1 3 4\n",
        )
        .unwrap(),
    );
    let context = egui::Context::default();
    let mut failures = Vec::new();
    for (name, display, output, samples) in [
        ("legacy", rot_scene::DisplayProfile::LegacySdr, COLOR, 1),
        (
            "hdr-low",
            rot_scene::DisplayProfile::SurfaceHdr {
                exposure_stops: -8.,
            },
            COLOR,
            4,
        ),
        (
            "hdr-high-gamma",
            rot_scene::DisplayProfile::SurfaceHdr { exposure_stops: 8. },
            wgpu::TextureFormat::Rgba8Unorm,
            4,
        ),
    ] {
        let mut r = Resources::new(device, queue, output, samples);
        r.enable_hdr(device, samples);
        let metrics = r.primary().metrics.clone();
        let mut resources = egui_wgpu::CallbackResources::default();
        let effect = PreparedScreenColor::new(
            device,
            &r.composite_layout,
            output,
            "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
                return vec3(0.0, 1.0, 1.0);
            }",
        )
        .unwrap();
        resources.insert(r);
        let mut images = Vec::new();
        let mut initial_uploads = None;
        for (selected, editor, screen_color) in [
            (false, false, None),
            (true, true, None),
            (false, false, None),
            (true, false, None),
            (true, true, Some(effect)),
        ] {
            context
                .run_pass(egui::RawInput::default(), |_| {})
                .drop_without_applying_deltas();
            material_probe::complete_submitted_assets(device, queue, &context, &mut resources);
            let groups = (0..4)
                .map(|index| {
                    // Three differently colored selected surfaces and one nearer,
                    // unselected occluder covering the right half of the center one.
                    let (x, width, z) = if index == 3 {
                        (0.10, 0.10, -0.2)
                    } else {
                        ((index as f32 - 1.) * 0.64, 0.25, 0.)
                    };
                    let color = [
                        [1., 1., 1., 1.],
                        [0., 0., 0., 1.],
                        [0.18, 0.85, 0.57, 1.],
                        [0.3, 0.1, 0.6, 1.],
                    ][index];
                    let matrix = Mat4::from_scale_rotation_translation(
                        Vec3::new(width, 0.65, 1.),
                        Quat::IDENTITY,
                        Vec3::new(x, 0., z),
                    );
                    DrawGroup {
                        alpha_mode: rot_scene::AlphaMode::Opaque,
                        double_sided: false,
                        key: Some("selection-plane".into()),
                        primitive: None,
                        binding: BindingKey::default(),
                        texture: None,
                        roughness: None,
                        metallic: None,
                        normal: None,
                        emissive: None,
                        occlusion: None,
                        layers: Default::default(),
                        layer_normals: Default::default(),
                        lod_bounds: None,
                        occluder_hint: Default::default(),
                        mesh: Some(mesh.clone()),
                        range: index as u32..index as u32 + 1,
                        visible_range: index as u32..index as u32 + 1,
                        instances: vec![Instance {
                            uv_transform: [1.0, 1.0, 0.0, 0.0],
                            emission_color: [0.0; 4],
                            pbr_params: [0.0, 1.0, 1.0, 0.0],
                            pbr_maps: [0.0; 4],
                            model: matrix.to_cols_array_2d(),
                            normal: Mat3::from_mat4(matrix)
                                .inverse()
                                .transpose()
                                .to_cols_array_2d()
                                .map(|v| [v[0], v[1], v[2], 0.]),
                            color,
                            base_color: [
                                color[0],
                                color[1],
                                color[2],
                                if selected && index < 3 { 0.35 } else { 0. },
                            ],
                            response: [1., 0.5, 0., f32::from(u8::from(editor && index < 3))],
                        }],
                        casts_shadows: true,
                        fade: Default::default(),
                        terrain: None,
                    }
                })
                .collect();
            let callback = SceneCallback {
                motion: None,
                flares: None,
                underwater: None,
                velocity: None,
                particles: None,
                background: None,
                skin_matrices: Vec::new(),
                sky: None,
                sky_image: None,
                reflection_probes: Default::default(),
                light_probes: Default::default(),
                baked_lighting: Default::default(),
                fog: None,
                post_process: None,
                post_extras: Default::default(),
                shading_mode: ShadingMode::Lit,
                screen_color,
                inv_camera: Mat4::IDENTITY.to_cols_array(),
                show_editor_grid: false,
                groups,
                camera: Mat4::IDENTITY.to_cols_array(),
                cluster_camera: ClusterCamera::default(),
                camera_view: Mat4::IDENTITY.to_cols_array(),
                camera_projection: Mat4::IDENTITY.to_cols_array(),
                camera_eye_mode: [0., 0., 2., 0.],
                display,
                lighting: PackedLighting::legacy(),
                size: egui::vec2(256., 192.),
                cpu_us: 0.,
                culled_objects: 0,
                shadow: None,
                context: context.clone(),
                receipt: FrameReceipt::default(),
                prepared: std::sync::atomic::AtomicBool::new(false),
                debug_lines: None,
                quality: Default::default(),
                fixed_size: None,
                shadow_distance: None,
                wind: [0.0; 4],
            };
            let bytes = render(device, queue, &mut resources, &callback, output);
            if initial_uploads.is_none() {
                let m = metrics.lock().unwrap();
                initial_uploads = Some((m.target_allocations, m.mesh_uploads, m.texture_uploads));
            }
            if let Some(dir) = std::env::var_os("ROT_SELECTION_PROBE_OUTPUT") {
                let path = std::path::Path::new(&dir).join(format!("{name}-{}.ppm", images.len()));
                let mut ppm = b"P6\n256 192\n255\n".to_vec();
                ppm.extend(
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .flat_map(|p| p[..3].iter().copied()),
                );
                std::fs::write(path, ppm).unwrap();
            }
            images.push(bytes);
        }
        assert_eq!(
            images[0], images[2],
            "{name}: clearing selection restores every runtime pixel"
        );
        let pixel = |image: usize, x: usize, y: usize| {
            &images[image][(y * 256 + x) * 4..(y * 256 + x + 1) * 4]
        };
        if name == "legacy" {
            assert!(
                pixel(3, 112, 96)[0] > 100,
                "runtime selection must retain legacy whitening without editor opt-in"
            );
        }
        // White, black and mint all receive the same exposure-independent red
        // contour; their centers and the nearer occluder remain pixel-identical.
        for x in [14, 96, 178] {
            let p = pixel(1, x, 96);
            assert_eq!(
                pixel(4, x, 96),
                p,
                "{name}: effect must precede the selection contour"
            );
            if !(p[0].saturating_sub(p[1]) > 100 && p[0].saturating_sub(p[2]) > 100) {
                failures.push(format!("{name}: missing Rot-red contour at {x}: {p:?}"));
            }
        }
        assert_eq!(
            pixel(4, 112, 96),
            [0, 255, 255, 255],
            "{name}: effect colors the selected interior"
        );
        for x in [45, 112, 136, 210] {
            assert_eq!(
                pixel(0, x, 96),
                pixel(1, x, 96),
                "{name}: interior/occluder {x}"
            );
        }
        for y in 0..192 {
            for x in 0..256 {
                // Far outside the geometry and inside the nearer occluder.
                if !(30..=162).contains(&y) || (129..151).contains(&x) {
                    assert_eq!(
                        pixel(0, x, y),
                        pixel(1, x, y),
                        "{name}: selection must not bleed through/outside visible geometry {x},{y}"
                    );
                }
            }
        }
        let m = metrics.lock().unwrap();
        assert_eq!(
            (m.target_allocations, m.mesh_uploads, m.texture_uploads),
            initial_uploads.unwrap(),
            "selection must reuse targets, geometry and textures"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    eprintln!("GPU selection: Rot-red contour on white/black/mint surfaces, HDR exposure extremes, output transfer, occlusion, interior/clear equivalence and zero selection resource uploads passed");
}

pub(super) fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut egui_wgpu::CallbackResources,
    callback: &SceneCallback,
    output: wgpu::TextureFormat,
) -> Vec<u8> {
    render_sized(device, queue, resources, callback, output, [256, 192])
}

pub(super) fn render_sized(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut egui_wgpu::CallbackResources,
    callback: &SceneCallback,
    output: wgpu::TextureFormat,
    [width, height]: [u32; 2],
) -> Vec<u8> {
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
    render_surface(
        device,
        queue,
        resources,
        callback,
        output,
        egui::PaintCallbackInfo {
            viewport: rect,
            clip_rect: rect,
            pixels_per_point: 1.0,
            screen_size_px: [width, height],
        },
    )
}

pub(super) fn render_surface(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    resources: &mut egui_wgpu::CallbackResources,
    callback: &SceneCallback,
    output: wgpu::TextureFormat,
    info: egui::PaintCallbackInfo,
) -> Vec<u8> {
    let [width, height] = info.screen_size_px;
    let row_bytes = width * 4;
    let bpr = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let image = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("selection final display readback"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: output,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = image.create_view(&Default::default());
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("selection readback"),
        size: u64::from(bpr) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let extra = callback.prepare(
        device,
        queue,
        &egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: info.pixels_per_point,
        },
        &mut encoder,
        resources,
    );
    assert!(callback.prepared.load(std::sync::atomic::Ordering::Relaxed));
    {
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("production probe composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            })
            .forget_lifetime();
        let viewport = info.viewport_in_pixels();
        let clip = info.clip_rect_in_pixels();
        pass.set_viewport(
            viewport.left_px as f32,
            viewport.top_px as f32,
            viewport.width_px as f32,
            viewport.height_px as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(
            clip.left_px as u32,
            clip.top_px as u32,
            clip.width_px as u32,
            clip.height_px as u32,
        );
        callback.paint(info, &mut pass, resources);
    }
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &image,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &read,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bpr),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
    let (send, recv) = std::sync::mpsc::channel();
    read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    recv.recv().unwrap().unwrap();
    let mapped = read.slice(..).get_mapped_range().unwrap();
    let mut bytes = Vec::with_capacity((row_bytes * height) as usize);
    for row in mapped.chunks(bpr as usize).take(height as usize) {
        bytes.extend_from_slice(&row[..row_bytes as usize]);
    }
    drop(mapped);
    read.unmap();
    bytes
}
