//! Standalone scene demonstration: shared renderer, no editor or MCP dependency.
use eframe::{
    egui,
    egui_wgpu::{WgpuSetup, WgpuSetupCreateNew},
};
use rot_render::component_preview::LoadedPreview;
use rot_render::{
    component_preview, configure_setup, install, prepare_screen_color, refresh_shader,
    viewport_with_assets, MetricsHandle, PreparedScreenColor, MAX_SCREEN_COLOR_BYTES,
    MAX_SHADER_BYTES,
};
use rot_scene::Scene;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc},
    thread,
};

// Preserve driver/validation diagnostics even without an external logger.
struct Diagnostics;
impl log::Log for Diagnostics {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }
    fn flush(&self) {}
}
static DIAGNOSTICS: Diagnostics = Diagnostics;

struct Options {
    path: Option<String>,
    shader: Option<PathBuf>,
    screen_color: Option<PathBuf>,
    frames: Option<u64>,
    ticks: u64,
    objects: Option<usize>,
    benchmark: bool,
    benchmark_indoor: bool,
    benchmark_views: Option<usize>,
    write_scene: Option<PathBuf>,
}
fn arguments() -> Result<Option<Options>, String> {
    let mut options = Options {
        path: None,
        shader: None,
        screen_color: None,
        frames: None,
        ticks: 0,
        objects: None,
        benchmark: false,
        benchmark_indoor: false,
        benchmark_views: None,
        write_scene: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--help" {
            println!(
                "Rot Engine shared 3D runtime\nUsage: rot-render [--scene PATH | --objects 3|256|5000|50000] [--shader PATH] [--screen-color PATH] [--frames N] [--ticks N]\n       rot-render --benchmark|--benchmark-indoor|--benchmark-views N [--objects 5000|50000] [--frames N] [--screen-color PATH]\n       rot-render --benchmark --scene PATH [--frames N]\n       rot-render --write-scene PATH --objects 5000|50000\nRight-drag to orbit, wheel to zoom, and left click to select."
            );
            return Ok(None);
        }
        if matches!(arg.as_str(), "--benchmark" | "--benchmark-indoor") {
            options.benchmark = true;
            options.benchmark_indoor = arg == "--benchmark-indoor";
            continue;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("{arg} requires a value"))?;
        match arg.as_str() {
            "--benchmark-views" => {
                options.benchmark = true;
                options.benchmark_views = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| (1..=3).contains(n))
                        .ok_or("--benchmark-views must be 1, 2 or 3")?,
                );
            }
            "--scene" => options.path = Some(value),
            "--shader" => options.shader = Some(value.into()),
            "--screen-color" => options.screen_color = Some(value.into()),
            "--write-scene" => options.write_scene = Some(value.into()),
            "--frames" => {
                options.frames = Some(
                    value
                        .parse::<u64>()
                        .ok()
                        .filter(|n| *n > 0 && *n <= 10000)
                        .ok_or("--frames must be 1..=10000")?,
                )
            }
            "--ticks" => {
                options.ticks = value
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n <= 10000)
                    .ok_or("--ticks must be 0..=10000")?
            }
            "--objects" => {
                options.objects = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| matches!(n, 3 | 256 | 5000 | 50000))
                        .ok_or("--objects must be 3, 256, 5000 or 50000")?,
                )
            }
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    if options.path.is_some() && options.objects.is_some() {
        return Err("--scene and --objects are mutually exclusive".into());
    }
    let scene_benchmark = options.benchmark
        && !options.benchmark_indoor
        && options.benchmark_views.is_none()
        && options.path.is_some();
    if scene_benchmark
        && (options.shader.is_some() || options.ticks != 0 || options.screen_color.is_some())
    {
        return Err("A saved-scene benchmark takes only --scene PATH and --frames N.".into());
    }
    if (options.benchmark || options.write_scene.is_some()) && !scene_benchmark {
        if options.path.is_some() || options.shader.is_some() || options.ticks != 0 {
            return Err("Benchmark scenes use the built-in mesh shader and scene.".into());
        }
        if options
            .objects
            .is_some_and(|count| !rot_render::benchmark::OBJECT_COUNTS.contains(&count))
        {
            return Err("Choose 5000 or 50000 objects for the benchmark.".into());
        }
        if options.write_scene.is_some()
            && (options.benchmark
                || options.frames.is_some()
                || options.objects.is_none()
                || options.screen_color.is_some())
        {
            return Err("Use --write-scene PATH with --objects 5000 or 50000.".into());
        }
    }
    Ok(Some(options))
}
struct Runtime {
    preview: LoadedPreview,
    tick: u64,
    navigation: rot_render::NavigationOptions,
    selected: Option<String>,
    frames: Option<u64>,
    metrics: MetricsHandle,
    meshes: BTreeMap<String, Arc<rot_assets::Mesh>>,
    assets: Option<rot_assets::AssetStore>,
    asset_status: String,
    render: eframe::egui_wgpu::RenderState,
    shader_path: Option<PathBuf>,
    shader_status: String,
    screen_color: Option<ScreenColorPreview>,
}

type ScreenColorCandidate = Result<PreparedScreenColor, String>;

struct ScreenColorPreview {
    workers: rot_render::GpuWorkers,
    path: PathBuf,
    status: String,
    pending: Option<mpsc::Receiver<ScreenColorCandidate>>,
}

impl ScreenColorPreview {
    fn new(
        render: &eframe::egui_wgpu::RenderState,
        path: PathBuf,
        active: &mut Option<PreparedScreenColor>,
    ) -> Self {
        let result = screen_color_candidate(render, &path);
        let mut preview = Self {
            workers: Default::default(),
            path,
            status: String::new(),
            pending: None,
        };
        preview.publish(active, result);
        preview
    }

    fn publish(&mut self, active: &mut Option<PreparedScreenColor>, result: ScreenColorCandidate) {
        self.status = match result {
            Ok(candidate) => {
                *active = Some(candidate);
                format!("Screen color loaded: {}", self.path.display())
            }
            Err(error) if active.is_some() => format!("Previous screen color retained. {error}"),
            Err(error) => format!("Using identity screen color. {error}"),
        };
        eprintln!(
            "Rot Engine screen color ({}): {}",
            self.path.display(),
            self.status
        );
    }

    fn poll(&mut self, active: &mut Option<PreparedScreenColor>) {
        let Some(pending) = &self.pending else {
            return;
        };
        let result = match pending.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Screen color refresh stopped unexpectedly".into())
            }
        };
        self.pending = None;
        self.publish(active, result);
    }

    fn show(
        &mut self,
        ui: &mut egui::Ui,
        render: &eframe::egui_wgpu::RenderState,
        active: &mut Option<PreparedScreenColor>,
    ) {
        if ui
            .add_enabled(
                self.pending.is_none(),
                egui::Button::new("Refresh Screen Color"),
            )
            .clicked()
        {
            let (send, receive) = mpsc::channel();
            let path = self.path.clone();
            let render = render.clone();
            let context = ui.ctx().clone();
            match thread::Builder::new().spawn(move || {
                let _ = send.send(screen_color_candidate(&render, &path));
                context.request_repaint();
            }) {
                Ok(worker) => {
                    self.workers.track(worker);
                    self.pending = Some(receive);
                    self.status = "Refreshing screen color…".into();
                }
                Err(error) => self.publish(
                    active,
                    Err(format!("Could not start screen color refresh: {error}")),
                ),
            }
        }
        ui.add(egui::Label::new(self.status.lines().next().unwrap_or_default()).truncate())
            .on_hover_text(&self.status);
    }
}
impl eframe::App for Runtime {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(screen_color) = &mut self.screen_color {
            screen_color.poll(&mut self.navigation.screen_color);
        }
        if let Err(error) = rot_render::maintain_assets(&self.render, ctx) {
            self.asset_status = format!("GPU asset maintenance failed: {error}");
        }
    }
    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root.ctx().clone();
        egui::Panel::top("runtime-status").show(root, |ui| {
            if let Some(path) = self.shader_path.as_ref() {
                if ui.button("Refresh scene shader").clicked() {
                    self.shader_status = match read_shader(path)
                        .and_then(|source| refresh_shader(&self.render, &source))
                    {
                        Ok(()) => format!("Shader refreshed: {}", path.display()),
                        Err(error) => error,
                    };
                    eprintln!("Rot Engine shader: {}", self.shader_status);
                }
            }
            if !self.shader_status.is_empty() {
                ui.label(&self.shader_status);
            }
            if let Some(screen_color) = &mut self.screen_color {
                screen_color.show(ui, &self.render, &mut self.navigation.screen_color);
            }
            if ui.button("Refresh assets").clicked() {
                if let Some(store) = self.assets.as_mut() {
                    let mut messages = Vec::new();
                    for info in store.inspect() {
                        if let Err(error) = store.refresh(&info.id) {
                            messages.push(error.to_string());
                        }
                    }
                    self.meshes = store
                        .meshes()
                        .into_iter()
                        .map(|(id, mesh)| (id, Arc::new(mesh)))
                        .collect();
                    self.tick = 0;
                    self.asset_status = if messages.is_empty() {
                        "Assets refreshed".into()
                    } else {
                        messages.join("; ")
                    };
                    eprintln!("Rot Engine assets: {}", self.asset_status);
                }
            }
            if !self.asset_status.is_empty() {
                ui.label(&self.asset_status);
            }
            ui.label(format!(
                "Rot Engine standalone · Scene {} · revision {} · {} objects · tick {}",
                self.preview.scene().id,
                self.preview.scene().revision,
                self.preview.scene().objects.len(),
                self.tick
            ));
        });
        egui::CentralPanel::default().show(root, |ui| {
            let picked = match &self.preview {
                LoadedPreview::Legacy(scene) => {
                    viewport_with_assets(ui, scene, self.selected.as_deref(), &self.meshes)
                }
                LoadedPreview::Components(preview) => {
                    let selection = self.selected.as_deref();
                    let surface = rot_render::allocate_viewport(
                        ui,
                        preview.scene(),
                        selection.as_slice(),
                        &mut self.navigation,
                    );
                    preview
                        .render(
                            ui,
                            selection.as_slice(),
                            &self.meshes,
                            &BTreeMap::new(),
                            &mut self.navigation,
                            surface,
                        )
                        .picked
                }
            };
            if let Some(id) = picked {
                self.selected = Some(id);
            }
        });
        if let Some(limit) = self.frames {
            if self.metrics.lock().expect("metrics lock").frames >= limit {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint();
            }
        }
    }
}
fn percentile(samples: &[f64], fraction: f64) -> Option<f64> {
    if samples.is_empty() {
        return None;
    }
    let mut ordered = samples.to_vec();
    ordered.sort_by(f64::total_cmp);
    Some(ordered[((ordered.len() - 1) as f64 * fraction).round() as usize])
}
impl Drop for Runtime {
    fn drop(&mut self) {
        let metrics = self.metrics.lock().expect("metrics lock");
        eprintln!(
            "Rot Engine shared 3D summary: scene={} fingerprint={} revision={} tick={} frames={} objects={} warmup=10 samples_cpu={} cpu_prepare_us_p50={:?} cpu_prepare_us_p95={:?} samples_gpu={} gpu_scene_us_p50={:?} gpu_scene_us_p95={:?} timestamps_enabled={} mesh_bytes={} asset_source_mesh_bytes={} asset_live_mesh_bytes={} asset_retired_mesh_bytes={} mesh_uploads={} mesh_upload_bytes={} scene_draw_calls={} instance_capacity_bytes={} color_depth_bytes={} target_width={} target_height={} msaa_effective={}",
            self.preview.scene().id,
            self.preview.scene().fingerprint(),
            self.preview.scene().revision,
            self.tick,
            metrics.frames,
            metrics.objects,
            metrics.cpu_prepare_us.len(),
            percentile(&metrics.cpu_prepare_us, 0.5),
            percentile(&metrics.cpu_prepare_us, 0.95),
            metrics.gpu_scene_us.len(),
            percentile(&metrics.gpu_scene_us, 0.5),
            percentile(&metrics.gpu_scene_us, 0.95),
            metrics.timestamp_enabled,
            metrics.mesh_bytes,
            metrics.asset_source_mesh_bytes,
            metrics.asset_live_mesh_bytes,
            metrics.asset_retired_mesh_bytes,
            metrics.mesh_uploads,
            metrics.mesh_upload_bytes,
            metrics.draw_calls,
            metrics.instance_capacity_bytes,
            metrics.target_bytes,
            metrics.target_size[0],
            metrics.target_size[1],
            metrics.sample_count
        );
    }
}
fn read_shader(path: &std::path::Path) -> Result<String, String> {
    let bytes = rot_assets::read_regular_file(path, MAX_SHADER_BYTES)
        .map_err(|error| format!("{}: {error}; previous pipeline retained", path.display()))?;
    String::from_utf8(bytes).map_err(|error| format!("scene shader must be UTF-8: {error}"))
}

fn read_screen_color(path: &Path) -> Result<String, String> {
    let bytes = rot_assets::read_regular_file(path, MAX_SCREEN_COLOR_BYTES)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    String::from_utf8(bytes).map_err(|error| format!("screen color shader must be UTF-8: {error}"))
}

fn screen_color_candidate(
    render: &eframe::egui_wgpu::RenderState,
    path: &Path,
) -> ScreenColorCandidate {
    read_screen_color(path).and_then(|source| prepare_screen_color(render, &source))
}

fn run() -> Result<(), String> {
    let Some(options) = arguments()? else {
        return Ok(());
    };
    if let Some(path) = &options.write_scene {
        let scene = rot_render::benchmark::scene(options.objects.expect("checked workload size"))?;
        return scene.save_new(path).map_err(|error| error.to_string());
    }
    if options.benchmark {
        if let Some(path) = &options.path {
            return rot_render::benchmark::run_scene_file(
                Path::new(path),
                options.frames.unwrap_or(120),
            );
        }
        let counts = options.objects.as_slice();
        let counts = if counts.is_empty() {
            &rot_render::benchmark::OBJECT_COUNTS
        } else {
            counts
        };
        let frames = options.frames.unwrap_or(120);
        let screen_color = options
            .screen_color
            .as_deref()
            .map(read_screen_color)
            .transpose()?;
        return rot_render::benchmark::run_selected(
            counts,
            frames,
            options.benchmark_indoor,
            options.benchmark_views,
            screen_color.as_deref(),
        );
    }
    let shader_path = options.shader.clone().or_else(|| {
        options.path.as_ref().map(|path| {
            std::path::Path::new(path)
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .join("scene.wgsl")
        })
    });
    let mut assets = options.path.as_ref().and_then(|path| {
        let root = std::path::Path::new(path)
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        match rot_assets::AssetStore::open(root) {
            Ok(store) => Some(store),
            Err(error) => {
                eprintln!("Rot Engine assets: {error}; unresolved meshes use cubes");
                None
            }
        }
    });
    let meshes: BTreeMap<String, Arc<rot_assets::Mesh>> = assets
        .as_ref()
        .map(|store| {
            store
                .meshes()
                .into_iter()
                .map(|(id, mesh)| (id, Arc::new(mesh)))
                .collect()
        })
        .unwrap_or_default();
    let mut asset_status = assets
        .as_ref()
        .map(|store| {
            store
                .inspect()
                .into_iter()
                .filter_map(|info| {
                    info.diagnostic
                        .map(|message| format!("{}: {message}", info.id))
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default();
    let mut preview = match options.path {
        Some(path) => component_preview::open(std::path::Path::new(&path))
            .map_err(|error| error.to_string())?,
        None if options
            .objects
            .is_some_and(|count| rot_render::benchmark::OBJECT_COUNTS.contains(&count)) =>
        {
            let scene =
                rot_render::benchmark::scene(options.objects.expect("checked workload size"))?;
            LoadedPreview::Components(Box::new(
                component_preview::project(&scene).map_err(|error| error.to_string())?,
            ))
        }
        None => LoadedPreview::Legacy(Box::new(Scene::demo())),
    };
    if options.objects == Some(256) {
        let LoadedPreview::Legacy(scene) = &mut preview else {
            unreachable!("--objects and --scene are mutually exclusive");
        };
        let template = scene
            .objects
            .first()
            .ok_or("demo scene has no object")?
            .clone();
        scene.objects = (0..256)
            .map(|index| {
                let mut object = template.clone();
                object.id = format!("workload-{index}");
                object.transform.translation = [
                    (index % 16) as f32 * 1.4 - 10.5,
                    0.0,
                    (index / 16) as f32 * 1.4 - 10.5,
                ];
                object.transform.scale = [0.8; 3];
                object
            })
            .collect();
        scene.validate().map_err(|error| error.to_string())?;
    }
    for object in &preview.scene().objects {
        if let Some(id) = &object.mesh {
            if !meshes.contains_key(id) {
                if !asset_status.is_empty() {
                    asset_status.push_str("; ");
                }
                asset_status.push_str(&format!(
                    "object {}: missing mesh {id}; cube fallback",
                    object.id
                ));
            }
        }
    }
    if !asset_status.is_empty() {
        eprintln!("Rot Engine assets: {asset_status}");
    }
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::VULKAN;
    configure_setup(&mut setup);
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_app_id("org.rot.scene-runtime")
            .with_icon(rot_render::window_icon()),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            wgpu_setup: WgpuSetup::CreateNew(setup),
            ..Default::default()
        },
        ..Default::default()
    };
    eframe::run_native(
        "Rot Engine | Shared 3D",
        native,
        Box::new(move |cc| {
            let render = cc
                .wgpu_render_state
                .as_ref()
                .ok_or("Vulkan renderer unavailable")?;
            let metrics = install(render);
            let shader_status = if options.shader.is_some() {
                match read_shader(shader_path.as_ref().expect("explicit shader path"))
                    .and_then(|source| refresh_shader(render, &source))
                {
                    Ok(()) => "Explicit scene shader loaded".into(),
                    Err(error) => error,
                }
            } else {
                String::new()
            };
            if !shader_status.is_empty() {
                eprintln!("Rot Engine shader: {shader_status}");
            }
            let mut navigation = rot_render::NavigationOptions::default();
            let screen_color = options
                .screen_color
                .map(|path| ScreenColorPreview::new(render, path, &mut navigation.screen_color));
            Ok(Box::new(Runtime {
                preview,
                tick: options.ticks,
                navigation,
                selected: None,
                frames: options.frames,
                metrics,
                meshes,
                assets: assets.take(),
                asset_status,
                render: render.clone(),
                shader_path,
                shader_status,
                screen_color,
            }))
        }),
    )
    .map_err(|error| format!("Vulkan/desktop initialization failed: {error}"))
}
fn main() {
    log::set_logger(&DIAGNOSTICS).expect("binary installs one logger");
    log::set_max_level(log::LevelFilter::Warn);
    if let Err(error) = run() {
        eprintln!("rot-render: {error}");
        std::process::exit(1);
    }
}
