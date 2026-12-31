//! A game drawn into memory at a size of its own, for a run that saves a
//! Timeline as pictures. It is the native host's Game view, its UI and its
//! fades, with no window, no input device and no frame clock: the caller
//! steps the game and says when a picture is wanted.
use super::{initial_navigation, Host, HostOptions};
use crate::{egui, Application, Gamepads, Runtime};
use eframe::{egui_wgpu, wgpu};
use rot_render::{PictureSample, ViewKey};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The widest and tallest picture a run asks a graphics adapter for.
pub const MAX_PICTURE_SIDE: u32 = 8192;
/// Draws that may pass before a changed scene shows: what is new to the
/// adapter is uploaded, and buffers in use are replaced, over a few.
/// Particles that Simulate on GPU keep a little over 4,096 ticks and a draw
/// runs 16 or more, so catching up takes fewer than 300.
const MAX_WAIT: usize = 600;
/// Draws after the history is dropped, so TAA has settled on the first
/// picture before it is kept.
const SETTLE: usize = 16;

/// One draw of the running scene.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drawing {
    /// Seconds since the run began, for what egui animates.
    pub seconds: f64,
    /// Which of the picture's samples this is; none for a picture of one.
    pub sample: Option<PictureSample>,
    /// Bring the picture back. The draws before a picture's last sample
    /// are not needed.
    pub keep: bool,
}

/// A running game and the adapter that draws it into memory.
pub struct OffscreenGame<A: Application> {
    host: Host<A>,
    render: egui_wgpu::RenderState,
    ctx: egui::Context,
    size: [u32; 2],
    target: wgpu::Texture,
    readback: wgpu::Buffer,
    adapter: String,
}

/// Bytes in a row of the readback buffer.
fn row_bytes(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

/// Whether a draw shows what was asked for. One that is painted may still
/// have particles on the adapter that are some ticks behind.
fn complete(painted: bool, metrics: &rot_render::Metrics) -> bool {
    painted && !metrics.particles_pending
}

/// Why a picture was given up after [`MAX_WAIT`] draws.
fn not_drawn([width, height]: [u32; 2], metrics: &rot_render::Metrics) -> String {
    let reason = metrics.display_status.warning();
    let reason = match reason {
        Some(reason) => reason.to_owned(),
        None if metrics.particles_pending => format!(
            "Particles that Simulate on GPU had not caught up after {MAX_WAIT} draws. Try fewer."
        ),
        None => "Try a smaller size.".to_owned(),
    };
    format!("The adapter could not draw a {width} x {height} picture. {reason}")
}

impl<A: Application> OffscreenGame<A> {
    /// Ready the adapter and the game. The game starts stopped, before its
    /// first tick, as [`Runtime::new`] leaves it.
    pub fn new(app: A, options: HostOptions, size: [u32; 2]) -> Result<Self, String> {
        if log::set_logger(&super::DIAGNOSTICS).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }
        let render = rot_render::benchmark::offscreen_render_state()
            .map_err(|error| format!("No Vulkan adapter can draw the pictures: {error}"))?;
        let most = render.device.limits().max_texture_dimension_2d;
        let most = most.min(MAX_PICTURE_SIDE);
        if size.iter().any(|&side| side == 0 || side > most) {
            return Err(format!(
                "A picture is 1 to {most} pixels wide and high on this graphics adapter."
            ));
        }
        let info = render.adapter.get_info();
        let adapter = format!(
            "{} ({:?}, {} {})",
            info.name, info.backend, info.driver, info.driver_info
        );
        let runtime = Runtime::new(app, options.tick_duration)?;
        let quality =
            (runtime.app().quality()).unwrap_or_else(|| options.player_window.resolved_quality());
        let metrics = rot_render::install_with_sample_limit(&render, quality.anti_aliasing);
        let (width, height) = (size[0], size[1]);
        let target = render.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: render.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let readback = render.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture readback"),
            size: u64::from(row_bytes(width)) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let host = Host {
            navigation: initial_navigation(options.initial_camera, false, false),
            runtime,
            development: false,
            window_mode: None,
            window: Default::default(),
            last_frame: Instant::now(),
            metrics: Some(metrics),
            defer_scene_renderer: false,
            screen_color: Default::default(),
            render: Some(render.clone()),
            error: None,
            ui_frames: 0,
            receipt: None,
            exit_error: Arc::new(Mutex::new(None)),
            profiler: None,
            link: None,
            profiler_note: None,
            adapter: Some(adapter.clone()),
            game_ui_needs_focus: false,
            action_surface: None,
            action_surface_rect: None,
            action_content_rect: None,
            native_action_input: Default::default(),
            gamepads: Gamepads::default(),
            gamepad_frame: None,
            last_gamepad_frame: None,
            action_control_owned: false,
            action_claim_frame: None,
            last_control_frame: None,
            last_action_frame: None,
            last_buffered_frame: None,
            last_buffered_input_frame: None,
            options,
        };
        Ok(Self {
            host,
            render,
            ctx: egui::Context::default(),
            size,
            target,
            readback,
            adapter,
        })
    }

    /// The graphics adapter, as "name (backend, driver)".
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    pub fn runtime(&self) -> &Runtime<A> {
        &self.host.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut Runtime<A> {
        &mut self.host.runtime
    }

    /// Draw the app's content. With [`Drawing::keep`], returns the picture
    /// as rows of RGB bytes from the top. A draw waits for the adapter, and
    /// repeats until the scene it asked for is what was painted, with every
    /// tick of its particles run.
    pub fn draw(&mut self, drawing: Drawing) -> Result<Option<Vec<u8>>, String> {
        for _ in 0..MAX_WAIT {
            let painted = self.pass(drawing)?;
            if complete(painted, &self.metrics()) {
                return drawing.keep.then(|| self.read()).transpose();
            }
        }
        Err(self.not_drawn())
    }

    /// Draw until everything in view is on the adapter, then start every
    /// history again and let it settle, so the first picture is the same in
    /// every run and shows nothing arriving.
    pub fn warm_up(&mut self, seconds: f64) -> Result<(), String> {
        let drawing = Drawing {
            seconds,
            ..Default::default()
        };
        let mut calm = 0;
        let mut bakes = 0;
        for _ in 0..MAX_WAIT {
            let painted = self.pass(drawing)?;
            let (settled, baked) = {
                let metrics = self.metrics();
                let calm = complete(painted, &metrics) && !metrics.shadow_pending;
                (
                    calm && metrics.reflection_bakes == bakes,
                    metrics.reflection_bakes,
                )
            };
            calm = if settled { calm + 1 } else { 0 };
            bakes = baked;
            // A reflection capture is baked a face or a level per draw.
            if calm == 8 {
                rot_render::maintain_views(&self.render, &self.ctx, &[ViewKey::CameraPreview])?;
                for _ in 0..SETTLE {
                    self.draw(drawing)?;
                }
                return Ok(());
            }
        }
        Err(self.not_drawn())
    }

    fn metrics(&self) -> std::sync::MutexGuard<'_, rot_render::Metrics> {
        let metrics = self.host.metrics.as_ref().expect("installed renderer");
        metrics.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn not_drawn(&self) -> String {
        not_drawn(self.size, &self.metrics())
    }

    /// One pass of the host's view, and whether its scene was painted.
    fn pass(&mut self, drawing: Drawing) -> Result<bool, String> {
        rot_render::maintain_assets(&self.render, &self.ctx)?;
        let sampled = drawing.sample.is_some();
        self.host.navigation.picture = drawing.sample;
        // Samples in time and place do the work of both.
        self.host.navigation.temporal_aa = !sampled;
        let [width, height] = self.size;
        let mut input = egui::RawInput {
            time: Some(drawing.seconds),
            focused: false,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width as f32, height as f32),
            )),
            max_texture_side: Some(self.render.device.limits().max_texture_dimension_2d as usize),
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(1.0);
        self.host.receipt = None;
        let host = &mut self.host;
        let mut output = self
            .ctx
            .run_ui(input, |ui| host.scene_ui_with_input_time(ui, None));
        if let Some(error) = self.host.error.take() {
            output.textures_delta.clear();
            return Err(error);
        }
        let jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: self.size,
            pixels_per_point: output.pixels_per_point,
        };
        let (device, queue) = (&self.render.device, &self.render.queue);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut renderer = self.render.renderer.write();
            for (id, deltas) in &output.textures_delta.set {
                for delta in deltas {
                    renderer.update_texture(device, queue, *id, delta);
                }
            }
            let commands = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
            let view = self.target.create_view(&Default::default());
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("picture"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
            drop(pass);
            for id in &output.textures_delta.free {
                renderer.free_texture(id);
            }
            output.textures_delta.clear();
            if drawing.keep {
                encoder.copy_texture_to_buffer(
                    self.target.as_image_copy(),
                    wgpu::TexelCopyBufferInfo {
                        buffer: &self.readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(row_bytes(width)),
                            rows_per_image: None,
                        },
                    },
                    self.target.size(),
                );
            }
            queue.submit(commands.into_iter().chain([encoder.finish()]));
        }
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| format!("The graphics adapter stopped: {error}"))?;
        Ok(self
            .host
            .receipt
            .as_ref()
            .is_some_and(rot_render::FrameReceipt::is_fresh_painted))
    }

    /// The last kept draw, without its alpha.
    fn read(&self) -> Result<Vec<u8>, String> {
        let slice = self.readback.slice(..);
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        self.render
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| format!("The graphics adapter stopped: {error}"))?;
        receive
            .recv()
            .map_err(|error| error.to_string())?
            .map_err(|error| format!("The picture could not be read back: {error}"))?;
        let [width, height] = self.size.map(|side| side as usize);
        let mut picture = Vec::with_capacity(width * height * 3);
        let blue_first = self.render.target_format == wgpu::TextureFormat::Bgra8Unorm;
        {
            let bytes = slice
                .get_mapped_range()
                .map_err(|error| error.to_string())?;
            for row in bytes.chunks_exact(row_bytes(width as u32) as usize) {
                for pixel in row[..width * 4].as_chunks::<4>().0.iter() {
                    let [a, green, c] = [pixel[0], pixel[1], pixel[2]];
                    picture.extend(if blue_first {
                        [c, green, a]
                    } else {
                        [a, green, c]
                    });
                }
            }
        }
        self.readback.unmap();
        Ok(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A painted picture is not finished while its particles catch up, and
    /// giving up says that is why.
    #[test]
    fn a_picture_waits_for_particles_that_catch_up() {
        let mut metrics = rot_render::Metrics {
            particles_pending: true,
            ..Default::default()
        };
        assert!(!complete(true, &metrics));
        let said = not_drawn([1920, 1080], &metrics);
        assert!(said.contains("Simulate on GPU had not caught up"), "{said}");
        metrics.particles_pending = false;
        assert!(complete(true, &metrics) && !complete(false, &metrics));
        assert!(not_drawn([1920, 1080], &metrics).ends_with("Try a smaller size."));
    }
}
