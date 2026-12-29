//! Repeatable v23 scenes and the production viewport on an offscreen target.
use super::{
    component_preview, configure_setup, install, maintain_views, view_metrics, CameraState,
    NavigationOptions, ViewKey,
};
use eframe::{egui, egui_wgpu};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
};
use rot_scene::{Primitive, Scene, Session, Transform};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

pub const OBJECT_COUNTS: [usize; 2] = [5_000, 50_000];
const SCREEN: [u32; 2] = [1920, 1080];
const WARMUP: u64 = 10;

pub fn scene(objects: usize) -> Result<ComponentScene, String> {
    let columns = match objects {
        5_000 => 100,
        50_000 => 250,
        _ => return Err("Benchmark scenes contain 5000 or 50000 objects.".into()),
    };
    let id = format!("benchmark-{objects}");
    let base = Session::new(Scene::empty(&id)).map_err(|error| error.to_string())?;
    let mut scene = ComponentScene::from_legacy(&base).map_err(|error| error.to_string())?;
    scene.objects = (0..objects)
        .map(|index| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: format!("object-{index}"),
            name: format!("Object {index}"),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [
                    (index % columns) as f32 - (columns - 1) as f32 * 0.5,
                    0.0,
                    (index / columns) as f32 - (objects / columns - 1) as f32 * 0.5,
                ],
                scale: [0.8; 3],
                ..Transform::default()
            },
            components: vec![ComponentInstance {
                id: format!("mesh-{index}"),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: if objects == 5_000 && index % 5 == 0 {
                        Geometry::Primitive {
                            shape: Primitive::Sphere,
                        }
                    } else {
                        Geometry::Cube
                    },
                    tint: [0.24, 0.59, 0.85, 1.0],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        })
        .collect();
    Ok(scene)
}

const INDOOR_CAMERA: CameraState = CameraState {
    target: [0.0; 3],
    yaw: 0.0,
    pitch: 0.0,
    distance: 12.0,
    orthographic: false,
};
const INDOOR_MESH: &str = "benchmark-octahedron";
const OCTAHEDRON: &[u8] = b"v 0 .5 0\nv .5 0 0\nv 0 0 .5\nv -.5 0 0\nv 0 0 -.5\nv 0 -.5 0\nf 1 3 2\nf 1 4 3\nf 1 5 4\nf 1 2 5\nf 6 2 3\nf 6 3 4\nf 6 4 5\nf 6 5 2\n";

/// A unit box as an imported wall piece: 12 triangles.
const WALL_MESH: &str = "benchmark-wall-piece";
const WALL_PIECE: &[u8] = b"v -.5 -.5 -.5\nv .5 -.5 -.5\nv -.5 .5 -.5\nv .5 .5 -.5\nv -.5 -.5 .5\nv .5 -.5 .5\nv -.5 .5 .5\nv .5 .5 .5\nf 5 6 8\nf 5 8 7\nf 1 3 4\nf 1 4 2\nf 2 4 8\nf 2 8 6\nf 1 5 7\nf 1 7 3\nf 3 7 8\nf 3 8 4\nf 1 2 6\nf 1 6 5\n";
/// The three dividers built of imported pieces: four by two in the
/// middle and two stacked at each side, as (translation, scale).
const WALL_PIECES: [([f32; 3], [f32; 3]); 12] = {
    let mut pieces = [([0.; 3], [0.; 3]); 12];
    let mut i = 0;
    while i < 8 {
        let (column, row) = ((i % 4) as f32, (i / 4) as f32);
        pieces[i] = (
            [-2.55 + 1.7 * column, -1.2 + 2.4 * row, 2.],
            [1.7, 2.4, 0.4],
        );
        i += 1;
    }
    while i < 12 {
        let side = if i < 10 { -5.1 } else { 5.1 };
        let row = (i % 2) as f32;
        pieces[i] = ([side, -0.8 + 1.6 * row, 1.8], [2., 1.6, 0.4]);
        i += 1;
    }
    pieces
};

/// The divider scene, with the dividers as built-in cubes or, with
/// `pieces`, as twelve imported wall pieces in the place of the three
/// cubes and nine props.
fn indoor_scene(objects: usize, pieces: bool) -> Result<ComponentScene, String> {
    let mut scene = scene(objects)?;
    scene.id = format!("benchmark-indoor-{objects}");
    for (index, node) in scene.objects.iter_mut().enumerate() {
        let Component::MeshRenderer { geometry, tint, .. } = &mut node.components[0].kind else {
            unreachable!("benchmark objects are mesh renderers");
        };
        if pieces && index < WALL_PIECES.len() {
            *geometry = Geometry::Imported {
                asset: WALL_MESH.into(),
            };
            *tint = [0.53, 0.59, 0.65, 1.];
            (node.transform.translation, node.transform.scale) = WALL_PIECES[index];
            continue;
        }
        if index < 3 {
            let (position, size) = match index {
                0 => ([0., 0., 2.], [6.8, 4.8, 0.4]),
                1 => ([-5.1, 0., 1.8], [2., 3.2, 0.4]),
                _ => ([5.1, 0., 1.8], [2., 3.2, 0.4]),
            };
            *geometry = Geometry::Cube;
            *tint = [0.53, 0.59, 0.65, 1.];
            node.transform.translation = position;
            node.transform.scale = size;
            continue;
        }

        let prop = index - 3;
        let x = (prop % 100) as f32 * 0.077 - 3.81;
        let y = (prop / 100 % 50) as f32 * 0.11 - 2.695;
        let z = -4.0 - (prop / 5_000) as f32 * 1.4;
        let in_front = prop % 10 == 0;
        node.transform.translation = if prop == 1 {
            [0., 3.1, 0.]
        } else if in_front {
            [x * 0.77, y * 0.62, 3.0 + (prop / 5_000) as f32 * 0.06]
        } else {
            [x, y, z]
        };
        node.transform.scale = [0.075; 3];
        *geometry = if prop % 17 == 0 {
            Geometry::Primitive {
                shape: Primitive::Sphere,
            }
        } else if prop % 11 == 0 {
            Geometry::Primitive {
                shape: Primitive::Cylinder,
            }
        } else {
            Geometry::Imported {
                asset: INDOOR_MESH.into(),
            }
        };
        *tint = if in_front {
            [0.96, 0.66, 0.25, 1.]
        } else {
            [0.24, 0.59, 0.85, 1.]
        };
    }
    // Fixed content and independent authoring order on every invocation.
    let mut random = 0xba9e_4025_60c2_8ea7_u64;
    for i in (1..scene.objects.len()).rev() {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        let other = ((random >> 32) as usize) % (i + 1);
        scene.objects.swap(i, other);
    }
    Ok(scene)
}

pub fn run(counts: &[usize], frames: u64) -> Result<(), String> {
    run_selected(counts, frames, false, None, None)
}

pub fn run_indoor(counts: &[usize], frames: u64) -> Result<(), String> {
    run_selected(counts, frames, true, None, None)
}

/// Fixed 960×540 panes on the same 1920×1080 composite for every view count.
pub fn run_views(counts: &[usize], frames: u64, views: usize) -> Result<(), String> {
    run_selected(counts, frames, false, Some(views), None)
}

/// A saved scene and its project's meshes and textures, framed whole.
pub fn run_scene_file(path: &std::path::Path, frames: u64) -> Result<(), String> {
    let scene = ComponentScene::open(path).map_err(|error| error.to_string())?;
    let root = path
        .parent()
        .filter(|root| !root.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let (store, issues) =
        rot_assets::AssetStore::open_project(root).map_err(|error| error.to_string())?;
    if !issues.is_empty() {
        return Err(issues.join("; "));
    }
    let workload = Workload {
        label: path.display().to_string(),
        scene,
        meshes: store.mesh_snapshots(),
        textures: store.texture_snapshots(),
        camera: Framing::Whole,
        objects: None,
    };
    with_renderer(frames, None, |render, target| {
        measure_workload(render, target, &workload, frames, None, None)
    })
}

pub fn run_selected(
    counts: &[usize],
    frames: u64,
    indoor: bool,
    panes: Option<usize>,
    screen_color: Option<&str>,
) -> Result<(), String> {
    with_renderer(frames, panes, |render, target| {
        for &objects in counts {
            measure_scene(render, target, objects, frames, indoor, panes, screen_color)?;
        }
        Ok(())
    })
}

fn with_renderer(
    frames: u64,
    panes: Option<usize>,
    measure: impl FnOnce(&egui_wgpu::RenderState, &wgpu::TextureView) -> Result<(), String>,
) -> Result<(), String> {
    if panes.is_some_and(|views| !(1..=3).contains(&views)) {
        return Err("Benchmark view count must be 1, 2 or 3.".into());
    }
    if !(1..=super::MAX_SAMPLES as u64).contains(&frames) {
        return Err(format!(
            "Benchmark --frames must be 1..={}.",
            super::MAX_SAMPLES
        ));
    }
    let render = offscreen_render_state()?;
    let (device, target_format) = (render.device.clone(), render.target_format);
    let info = render.adapter.get_info();
    println!(
        "Offscreen {:?} on {} ({}) · {}×{} · {WARMUP} warmup frames",
        info.backend, info.name, info.driver_info, SCREEN[0], SCREEN[1]
    );
    let target = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("benchmark composite"),
            size: wgpu::Extent3d {
                width: SCREEN[0],
                height: SCREEN[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    measure(&render, &target)
}

/// A Vulkan renderer with no window, drawing Bgra8Unorm, as the benchmark
/// and GPU tests in other crates use it.
pub fn offscreen_render_state() -> Result<egui_wgpu::RenderState, String> {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .map_err(|error| error.to_string())?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
            .map_err(|error| error.to_string())?;
    let target_format = wgpu::TextureFormat::Bgra8Unorm;
    Ok(egui_wgpu::RenderState {
        adapter,
        available_adapters: Vec::new(),
        instance,
        device: device.clone(),
        queue,
        target_format,
        renderer: Arc::new(egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &device,
            target_format,
            Default::default(),
        ))),
    })
}

enum Framing {
    /// The viewport's own starting camera.
    Default,
    Fixed(CameraState),
    /// Every drawn object in view.
    Whole,
}

struct Workload {
    label: String,
    scene: ComponentScene,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: BTreeMap<String, Arc<rot_assets::Texture>>,
    camera: Framing,
    /// The drawn object count the workload must reach, when fixed.
    objects: Option<usize>,
}

fn measure_scene(
    render: &egui_wgpu::RenderState,
    target: &wgpu::TextureView,
    objects: usize,
    frames: u64,
    indoor: bool,
    panes: Option<usize>,
    screen_color: Option<&str>,
) -> Result<(), String> {
    if !indoor {
        let workload = Workload {
            label: "Open fixture".into(),
            scene: scene(objects)?,
            meshes: BTreeMap::new(),
            textures: BTreeMap::new(),
            camera: Framing::Default,
            objects: Some(objects),
        };
        return measure_workload(render, target, &workload, frames, panes, screen_color);
    }
    let parse = |obj| rot_assets::parse_obj(obj).map_err(|error| error.to_string());
    let meshes = BTreeMap::from([
        (INDOOR_MESH.to_owned(), Arc::new(parse(OCTAHEDRON)?)),
        (WALL_MESH.to_owned(), Arc::new(parse(WALL_PIECE)?)),
    ]);
    for pieces in [false, true] {
        let workload = Workload {
            label: if pieces {
                "Indoor wall-piece fixture".into()
            } else {
                "Indoor fixture".into()
            },
            scene: indoor_scene(objects, pieces)?,
            meshes: meshes.clone(),
            textures: BTreeMap::new(),
            camera: Framing::Fixed(INDOOR_CAMERA),
            objects: Some(objects),
        };
        measure_workload(render, target, &workload, frames, panes, screen_color)?;
    }
    Ok(())
}

fn measure_workload(
    render: &egui_wgpu::RenderState,
    target: &wgpu::TextureView,
    workload: &Workload,
    frames: u64,
    panes: Option<usize>,
    screen_color: Option<&str>,
) -> Result<(), String> {
    let Workload {
        scene,
        meshes,
        textures,
        ..
    } = workload;
    let preview = component_preview::project(scene).map_err(|error| error.to_string())?;
    let size = panes.map_or(SCREEN, |_| [960, 540]);
    let camera = match workload.camera {
        Framing::Default => None,
        Framing::Fixed(camera) => Some(camera),
        Framing::Whole => {
            let ids = preview
                .scene()
                .objects
                .iter()
                .map(|object| object.id.as_str())
                .collect();
            Some(
                preview
                    .framed_camera(&ids, meshes, size[0] as f32 / size[1] as f32, None, None)
                    .ok_or("The scene has nothing to frame.")?,
            )
        }
    };
    let objects = workload.objects.unwrap_or(preview.scene().objects.len());
    let triangles: usize = preview
        .scene()
        .objects
        .iter()
        .map(|object| {
            if let Some(mesh) = object.mesh.as_ref().and_then(|id| meshes.get(id)) {
                mesh.indices.len() / 3
            } else if let Some(primitive) = object.primitive {
                super::builtin_mesh(primitive).indices.len() / 3
            } else {
                12
            }
        })
        .sum();
    install(render);
    let effect = if let Some(source) = screen_color {
        let start = Instant::now();
        let effect = crate::prepare_screen_color(render, source)?;
        println!(
            "Screen color preparation {:.3} ms",
            start.elapsed().as_secs_f64() * 1000.0
        );
        Some(effect)
    } else {
        None
    };
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(SCREEN[0] as f32, SCREEN[1] as f32),
    );
    let keys = &ViewKey::ALL[..panes.unwrap_or(1)];
    let mut navigation: Vec<_> = keys
        .iter()
        .map(|&key| NavigationOptions {
            view_key: key,
            show_controls: false,
            camera,
            screen_color: effect.clone(),
            ..Default::default()
        })
        .collect();
    let mut elapsed = Vec::with_capacity(frames as usize);
    let mut cpu_submit = Vec::with_capacity(frames as usize);
    for index in 0..frames + WARMUP {
        let start = Instant::now();
        maintain_views(render, &ctx, keys)?;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| {
                    for (index, navigation) in navigation.iter_mut().enumerate() {
                        let origin = egui::pos2(
                            (index % 2) as f32 * size[0] as f32,
                            (index / 2) as f32 * size[1] as f32,
                        );
                        let bounds = egui::Rect::from_min_size(
                            origin,
                            egui::vec2(size[0] as f32, size[1] as f32),
                        );
                        let mut view = ui.new_child(
                            egui::UiBuilder::new()
                                .id_salt(navigation.view_key.index())
                                .max_rect(bounds),
                        );
                        view.set_clip_rect(bounds);
                        let surface =
                            super::allocate_viewport(&mut view, preview.scene(), &[], navigation);
                        preview.render(&mut view, &[], meshes, textures, navigation, surface);
                    }
                });
            },
        );
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: SCREEN,
            pixels_per_point: output.pixels_per_point,
        };
        let device = &render.device;
        let queue = &render.queue;
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut renderer = render.renderer.write();
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(device, queue, *id, delta);
            }
        }
        let callbacks = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("benchmark egui composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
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
            renderer.render(&mut pass, &jobs, &screen);
        }
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
        output.textures_delta.clear();
        drop(renderer);
        let submit = queue.submit(callbacks.into_iter().chain([encoder.finish()]));
        if index >= WARMUP {
            cpu_submit.push(start.elapsed().as_secs_f64() * 1_000_000.0);
        }
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submit),
                timeout: Some(Duration::from_secs(15)),
            })
            .map_err(|error| error.to_string())?;
        if index >= WARMUP {
            elapsed.push(start.elapsed().as_secs_f64() * 1_000_000.0);
        }
    }
    let view_reports: Vec<_> = keys
        .iter()
        .map(|&key| {
            let handle = view_metrics(render, key).expect("benchmark renderer installed");
            let metrics = handle.lock().expect("metrics lock").clone();
            (key, metrics)
        })
        .collect();
    for (key, metrics) in &view_reports {
        if metrics.objects != objects
            || metrics.frames < frames + WARMUP
            || metrics.target_size != size
        {
            return Err(format!(
                "Incomplete {key:?} workload: expected {objects} objects at {size:?}, drew {} at {:?} over {} frames.",
                metrics.objects, metrics.target_size, metrics.frames
            ));
        }
    }
    let metrics = &view_reports[0].1;
    println!(
        "{objects} objects ({} culled) · {triangles} triangles · {} scene draws · {} shadow draws · {}× MSAA · steady instance upload {} B",
        metrics.culled_objects,
        metrics.draw_calls,
        metrics.shadow_draw_calls,
        metrics.sample_count,
        metrics.last_frame_instance_upload_bytes
    );
    println!(
        "  {} · {} occlusion candidates · {} occluded objects · {} submitted color indices",
        workload.label,
        metrics.occlusion_candidates,
        metrics.occlusion_culled,
        metrics.color_submitted_indices,
    );
    if panes.is_some() {
        println!(
            "  {} views at {}×{} · shared meshes {} B, textures {} B",
            keys.len(),
            size[0],
            size[1],
            metrics.mesh_bytes,
            metrics.texture_bytes,
        );
        for (key, metrics) in &view_reports {
            println!(
                "  {key:?} target {} B, instances {} B, shadows {} B",
                metrics.target_bytes, metrics.instance_capacity_bytes, metrics.shadow_map_bytes
            );
            summarize(&format!("{key:?} CPU prepare"), &metrics.cpu_prepare_us);
            summarize(&format!("{key:?} GPU scene"), &metrics.gpu_scene_us);
        }
        summarize("CPU through queue submit", &cpu_submit);
    } else {
        summarize("CPU prepare", &metrics.cpu_prepare_us);
        summarize("Occlusion stage CPU", &metrics.occlusion_us);
        summarize("GPU scene", &metrics.gpu_scene_us);
    }
    summarize("Offscreen frame through GPU completion", &elapsed);
    Ok(())
}

fn summarize(name: &str, samples: &[f64]) {
    let mut ordered = samples.to_vec();
    ordered.sort_by(f64::total_cmp);
    if ordered.is_empty() {
        println!("  {name:<52} unavailable");
    } else {
        let at = |fraction: f64| {
            ordered[((ordered.len() - 1) as f64 * fraction).round() as usize] / 1_000.0
        };
        println!(
            "  {name:<52} p50 {:7.3} ms   p95 {:7.3} ms   n={}",
            at(0.5_f64),
            at(0.95_f64),
            ordered.len()
        );
    }
}
