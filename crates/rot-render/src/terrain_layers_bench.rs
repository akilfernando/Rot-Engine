//! GPU cost of the hills sample's terrain at 1920 × 1080: the terrain drawn
//! with its real material, textures and mesh by the Surface HDR pipeline,
//! looking straight down so every pixel is ground. Run on a copy of
//! `examples/content/terrain` (opening a project may write caches):
//!
//! ```sh
//! ROT_TERRAIN_BENCH=target/tmp/terrain cargo test -p rot-render \
//!     bench_terrain_layers_gpu -- --ignored --nocapture
//! ```
use super::super::*;

const SIZE: [u32; 2] = [1920, 1080];
/// Full-screen terrain passes per timed submission.
const PASSES: usize = 40;
const ROUNDS: usize = 7;

#[test]
#[ignore = "GPU benchmark: needs a Vulkan adapter and ROT_TERRAIN_BENCH"]
fn bench_terrain_layers_gpu() {
    let Ok(root) = std::env::var("ROT_TERRAIN_BENCH") else {
        eprintln!("set ROT_TERRAIN_BENCH to a copy of examples/content/terrain");
        return;
    };
    let root = std::path::PathBuf::from(root);
    let component =
        rot_scene::component_scene::ComponentScene::open(root.join("hills.scene.json")).unwrap();
    let preview = component_preview::project(&component).unwrap();
    let scene = preview.scene();
    let (store, issues) = rot_assets::AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let meshes = store.mesh_snapshots();
    let textures = store.texture_snapshots();
    let terrain = scene
        .objects
        .iter()
        .find(|object| object.material.as_deref() == Some("ground"))
        .expect("the hills terrain");
    let mut only = scene.clone();
    only.objects = vec![terrain.clone()];
    let groups = build_draw_groups::<false>(
        &DrawScene::from(&only),
        &only,
        &meshes,
        &textures,
        &[],
        false,
        Mat4::IDENTITY,
        [0.0, 0.0, 1.0, 1.0],
        false,
    )
    .groups;
    let group = groups.first().expect("one terrain group");
    let instance = group.instances[0];
    let mesh = group.mesh.as_ref().expect("the terrain mesh");
    let model = Mat4::from_cols_array_2d(&instance.model);
    let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for vertex in &mesh.vertices {
        let world = model.transform_point3(Vec3::from_array(vertex.position));
        low = low.min(world);
        high = high.max(world);
    }
    let centre = (low + high) * 0.5;
    let half = (high - low) * 0.5;
    // Straight down from high enough that the frame stays inside the ground.
    let fov = 50f32.to_radians();
    let aspect = SIZE[0] as f32 / SIZE[1] as f32;
    let reach = half.x.min(half.z) * 0.85;
    let height = reach / (aspect * (fov * 0.5).tan());
    let eye = Vec3::new(centre.x, high.y + height, centre.z);
    let view = Mat4::look_at_rh(eye, Vec3::new(centre.x, low.y, centre.z), Vec3::NEG_Z);
    let projection = Mat4::perspective_rh(fov, aspect, 0.1, height * 4.0);
    let view_projection = (projection * view).to_cols_array();

    let gpu = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(gpu.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .expect("a Vulkan adapter");
    let info = adapter.get_info();
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    let mut r = Resources::new(&device, &queue, COLOR, 1);
    r.enable_hdr(&device, 1);
    let (key, inputs) = group.material_inputs();
    r.materials
        .prepare(&device, &queue, [(key, inputs)].into_iter());
    assert!(prepare_mesh(&device, &mut r.meshes, "terrain", mesh).is_some());
    let mut camera = [0f32; 24];
    camera[..16].copy_from_slice(&view_projection);
    camera[16..20].copy_from_slice(&[eye.x, eye.y, eye.z, 1.0]);
    queue.write_buffer(&r.primary().camera, 0, bytemuck::cast_slice(&camera));
    queue.write_buffer(&r.primary().instances, 0, bytemuck::bytes_of(&instance));
    let target = |format, usage| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("terrain bench target"),
                size: wgpu::Extent3d {
                    width: SIZE[0],
                    height: SIZE[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&Default::default())
    };
    let color = target(HDR_COLOR, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let depth = target(DEPTH, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let gpu_mesh = &r.meshes["terrain"];
    let pipeline = r.hdr_pipelines[&1].for_mesh(gpu_mesh, false, rot_scene::AlphaMode::Opaque);
    let submit = |passes: usize| {
        let mut encoder = device.create_command_encoder(&Default::default());
        for _ in 0..passes {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terrain bench pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &r.primary().camera_bind, &[]);
            pass.set_bind_group(1, r.materials.bind(key), &[]);
            pass.set_bind_group(2, &r.primary().lighting.bind, &[]);
            pass.set_bind_group(3, r.primary().shadows.bind(), &[]);
            pass.set_vertex_buffer(0, gpu_mesh.vertices.slice(..));
            pass.set_vertex_buffer(1, gpu_mesh.uvs.as_ref().unwrap_or(&r.zero_uv).slice(..));
            pass.set_vertex_buffer(
                2,
                gpu_mesh
                    .tangents
                    .as_ref()
                    .unwrap_or(&r.default_tangent)
                    .slice(..),
            );
            pass.set_vertex_buffer(
                3,
                gpu_mesh.skin.as_ref().unwrap_or(&r.default_skin).slice(..),
            );
            pass.set_index_buffer(gpu_mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..gpu_mesh.count, 0, 0..1);
        }
        queue.submit([encoder.finish()]);
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    };
    submit(PASSES);
    let mut per_pass = Vec::new();
    for _ in 0..ROUNDS {
        let start = std::time::Instant::now();
        submit(PASSES);
        per_pass.push(start.elapsed().as_secs_f64() * 1000.0 / PASSES as f64);
    }
    per_pass.sort_by(f64::total_cmp);
    println!(
        "terrain bench on {} ({:?}): {}x{}, layer normals {}, ms per full-screen terrain pass min {:.3} median {:.3} max {:.3}",
        info.name,
        info.backend,
        SIZE[0],
        SIZE[1],
        key.parameters[material_gpu::LAYER_TILING_WORD + 3] != 0,
        per_pass[0],
        per_pass[ROUNDS / 2],
        per_pass[ROUNDS - 1],
    );
}
