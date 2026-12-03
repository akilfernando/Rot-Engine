//! Capture the native root frames the editor already draws.

mod scripts;
pub(super) use scripts::Action as ScriptAction;

use crate::behavior_worker::{Frame as PlayFrame, PlayProfile};
use crate::strings::Text;
use eframe::egui;
use rot_render::profiler::{AssetBytes, Gpu, Receipt, Sample};
use rot_scene::component_scene::ComponentScene;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use wgpu_hal::vulkan::rot_present;

const CAPACITY: usize = 300;
const SCRIPT_HISTORY_BYTES: usize = 16 * 1024 * 1024;
const RSS_INTERVAL: Duration = Duration::from_millis(250);
const MIB: f64 = 1024.0 * 1024.0;
static SCRIPT_EPOCH: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub(super) struct Profiler {
    recording: bool,
    script_epoch: u64,
    scripts_open: bool,
    scripts: scripts::View,
    script_bytes: usize,
    frames: VecDeque<Frame>,
    selected: Option<u64>,
    pending: Option<Pending>,
    gpu_pending: Option<(u64, Receipt)>,
    last_present: Option<Instant>,
    resident: Option<Resident>,
    /// Tests: the next `ui_for_scene` returns this, as if its button were clicked.
    #[cfg(test)]
    pub(super) click: Option<ScriptAction>,
}

struct Pending {
    id: u64,
    render: Receipt,
    resident: Option<(u64, Duration)>,
    armed: bool,
    play: Option<scripts::Displayed>,
    extra: Option<Arc<scripts::Capture>>,
}

struct Frame {
    id: u64,
    cpu_ms: Option<f64>,
    present_ms: Option<f64>,
    render: Sample,
    play: Option<scripts::Displayed>,
    extra: Option<Arc<scripts::Capture>>,
    reused_play: bool,
    skipped_ticks: u64,
    script_bytes: usize,
    script_evicted: bool,
    resident: Option<(u64, Duration)>,
}

struct Resident {
    time: Instant,
    bytes: Option<u64>,
}

impl Profiler {
    fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
        self.script_epoch = if recording {
            SCRIPT_EPOCH.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        if let Some(pending) = self.pending.take() {
            if pending.extra.is_some() {
                // Preserve an exception observed on the Pause frame itself.
                self.finish_frame(pending, None, None);
            }
        }
        self.gpu_pending = None;
        self.last_present = None;
        self.resident = None;
        rot_present::clear();
    }

    pub(super) fn begin_frame(&mut self, id: u64, previous_cpu: Option<f32>) -> Option<Receipt> {
        if !self.recording {
            return None;
        }
        if let Some(pending) = &mut self.pending {
            if pending.id == id {
                pending.play = None;
                return Some(pending.render.clone());
            }
        }
        self.collect_gpu();
        if let Some(pending) = self.pending.take() {
            let present = rot_present::take();
            self.finish_frame(pending, previous_cpu, present);
        }
        let render = Receipt::default();
        self.pending = Some(Pending {
            id,
            render: render.clone(),
            resident: None,
            armed: false,
            play: None,
            extra: None,
        });
        Some(render)
    }

    /// Called after the document's UI work, before eframe paints and presents.
    pub(super) fn arm_present(&mut self, id: u64) {
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.id == id && !pending.armed)
        else {
            return;
        };
        let now = Instant::now();
        if self
            .resident
            .as_ref()
            .is_none_or(|rss| now.duration_since(rss.time) >= RSS_INTERVAL)
        {
            self.resident = Some(Resident {
                time: now,
                bytes: resident_bytes(),
            });
        }
        pending.resident = self
            .resident
            .as_ref()
            .and_then(|rss| Some((rss.bytes?, now.duration_since(rss.time))));
        pending.armed = true;
        rot_present::arm(id);
    }

    fn finish_frame(
        &mut self,
        pending: Pending,
        cpu: Option<f32>,
        present: Option<(u64, Instant)>,
    ) {
        let present_ms = present
            .filter(|(id, _)| *id == pending.id)
            .and_then(|(_, time)| {
                self.last_present
                    .replace(time)
                    .map(|previous| time.duration_since(previous).as_secs_f64() * 1000.0)
            });
        let render = pending.render.sample();
        if render.gpu == Gpu::Pending {
            // The renderer permits only one GPU readback in flight. The
            // preceding receipt may have completed during this paint's prepare.
            self.collect_gpu();
            self.gpu_pending = Some((pending.id, pending.render));
        }
        if self.frames.len() == CAPACITY {
            self.script_bytes -= self.frames.pop_front().expect("full history").script_bytes;
        }
        let reused_play = pending.play.as_ref().is_some_and(|play| {
            self.frames
                .back()
                .and_then(|frame| frame.play.as_ref())
                .is_some_and(|previous| play.same(previous))
        });
        let skipped_ticks = pending
            .play
            .as_ref()
            .zip(self.frames.back().and_then(|frame| frame.play.as_ref()))
            .map_or(0, |(play, previous)| play.gap_after(previous));
        if self.selected.is_none()
            && pending
                .extra
                .as_ref()
                .is_some_and(|sample| sample.profile.aborted)
        {
            self.selected = Some(pending.id);
        }
        let script_bytes = pending
            .play
            .as_ref()
            .map_or(0, scripts::Displayed::capture_bytes)
            + pending.extra.as_ref().map_or(0, |sample| sample.bytes);
        self.script_bytes += script_bytes;
        self.frames.push_back(Frame {
            id: pending.id,
            cpu_ms: cpu
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                .map(|seconds| f64::from(seconds) * 1000.0),
            present_ms,
            render,
            resident: pending.resident,
            play: pending.play,
            extra: pending.extra,
            reused_play,
            skipped_ticks,
            script_bytes,
            script_evicted: false,
        });
        if self.script_bytes > SCRIPT_HISTORY_BYTES {
            for frame in self
                .frames
                .iter_mut()
                .filter(|frame| frame.script_bytes != 0)
            {
                let bytes = std::mem::take(&mut frame.script_bytes);
                self.script_bytes -= bytes;
                frame.script_evicted = true;
                frame.extra = None;
                if let Some(play) = &mut frame.play {
                    play.evict_capture();
                }
                if self.script_bytes <= SCRIPT_HISTORY_BYTES {
                    break;
                }
            }
        }
        if let Some(selected) = &mut self.selected {
            *selected = (*selected).max(self.frames[0].id);
        }
    }

    fn collect_gpu(&mut self) {
        let Some((id, receipt)) = &self.gpu_pending else {
            return;
        };
        let gpu = receipt.sample().gpu;
        if gpu != Gpu::Pending {
            if let Some(frame) = self.frames.iter_mut().rev().find(|frame| frame.id == *id) {
                frame.render.gpu = gpu;
            }
            self.gpu_pending = None;
        }
    }

    fn selection(&self) -> usize {
        self.selected
            .and_then(|selected| self.frames.iter().position(|frame| frame.id == selected))
            .unwrap_or_else(|| self.frames.len().saturating_sub(1))
    }

    pub(super) fn script_epoch(&self) -> u64 {
        self.script_epoch
    }

    pub(super) fn capture_play(
        &mut self,
        frame: &PlayFrame,
        find: impl Fn(&str) -> Option<super::script_assets::ProjectSource>,
    ) {
        let Some(pending) = self.pending.as_mut() else {
            return;
        };
        let captured = frame
            .script_profile
            .as_ref()
            .filter(|profile| profile.epoch == self.script_epoch);
        let capture = captured.map(|profile| {
            self.frames
                .back()
                .and_then(|frame| frame.play.as_ref())
                .and_then(|play| play.capture_for(profile))
                .unwrap_or_else(|| Arc::new(scripts::Capture::new(profile.clone(), find)))
        });
        pending.play = Some(scripts::Displayed::new(frame, capture));
    }

    pub(super) fn capture_script_exception(
        &mut self,
        profile: Arc<PlayProfile>,
        find: impl Fn(&str) -> Option<super::script_assets::ProjectSource>,
    ) {
        if profile.epoch == self.script_epoch {
            if let Some(pending) = self.pending.as_mut() {
                pending.extra = Some(Arc::new(scripts::Capture::new(profile, find)));
            }
        }
    }

    pub(super) fn preview_script(&mut self, label: String, line: Option<u32>, text: Arc<str>) {
        self.scripts.preview_source(label, line, text);
    }

    #[cfg(test)]
    fn ui(&mut self, ui: &mut egui::Ui) {
        self.ui_for_scene(ui, None);
    }

    pub(super) fn ui_for_scene(
        &mut self,
        ui: &mut egui::Ui,
        scene: Option<&ComponentScene>,
    ) -> Option<ScriptAction> {
        #[cfg(test)]
        if let Some(action) = self.click.take() {
            return Some(action);
        }
        let frame_label = ui
            .horizontal(|ui| {
                let (button, tip) = if self.recording {
                    ("Pause", "Freeze the capture")
                } else {
                    ("Record", "Record new editor frames")
                };
                if ui.button(button).on_hover_text(tip).clicked() {
                    self.set_recording(!self.recording);
                }
                ui.selectable_value(&mut self.scripts_open, false, Text::ProfileOverview.plain());
                ui.selectable_value(&mut self.scripts_open, true, Text::ProfileScripts.plain());
                if self.scripts_open && !self.frames.is_empty() {
                    let mut index = self.selection();
                    let slider =
                        egui::Slider::new(&mut index, 0..=self.frames.len().saturating_sub(1))
                            .show_value(false);
                    let response = ui
                        .add(slider)
                        .on_hover_text(Text::ProfileTimelineTip.plain());
                    response.widget_info(|| {
                        egui::WidgetInfo::slider(
                            response.enabled(),
                            self.frames[index].id as f64,
                            Text::ProfileTimeline.plain(),
                        )
                    });
                    if response.changed() {
                        self.selected = Some(self.frames[index].id);
                    }
                    if ui.button(Text::ProfileFollowLatest.plain()).clicked() {
                        self.selected = None;
                    }
                }
                ui.allocate_space(egui::vec2(
                    134.0,
                    ui.text_style_height(&egui::TextStyle::Body),
                ))
                .1
            })
            .inner;
        if self.frames.is_empty() {
            ui.label(if self.recording {
                "Waiting for frames"
            } else {
                "No Frames Recorded"
            });
            return None;
        }
        let action = if self.scripts_open {
            let frame = &self.frames[self.selection()];
            self.scripts.show(ui, frame, scene)
        } else {
            egui::ScrollArea::vertical().show(ui, |ui| self.chart(ui));
            None
        };
        self.scripts.source_window(ui.ctx());
        ui.put(
            frame_label,
            egui::Label::new(format!("Frame {}", self.frames[self.selection()].id)),
        );
        action
    }

    fn chart(&mut self, ui: &mut egui::Ui) {
        let row_height = ui.text_style_height(&egui::TextStyle::Body);
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), row_height * TRACKS.len() as f32),
            egui::Sense::hover(),
        );
        let label_width = 245.0_f32.min(rect.width() * 0.65);
        let chart = egui::Rect::from_min_max(rect.min + egui::vec2(label_width, 0.0), rect.max);
        let mut response = ui.interact(
            chart,
            ui.make_persistent_id("profiled_frame"),
            egui::Sense::click_and_drag(),
        );
        let mut index = self.selection();
        let last = self.frames.len() - 1;
        if let Some(pointer) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked() || response.dragged())
        {
            response.request_focus();
            let ratio = (pointer.x - chart.left()) / chart.width().max(1.0);
            index = (ratio.clamp(0.0, 1.0) * self.frames.len() as f32) as usize;
            index = index.min(last);
            self.selected = Some(self.frames[index].id);
        }
        if response.enabled() && response.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                );
            });
            let previous = ui
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft));
            let next = ui
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight));
            let follow =
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::End));
            if previous || next || follow {
                index = if follow {
                    last
                } else if previous {
                    index.saturating_sub(1)
                } else {
                    (index + 1).min(last)
                };
                ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                self.selected = (!follow).then_some(self.frames[index].id);
                response.mark_changed();
            }
        }
        let frame = &self.frames[index];
        response.widget_info(|| {
            egui::WidgetInfo::slider(response.enabled(), frame.id as f64, "Profiled Frame")
        });
        let painter = ui.painter_at(chart);
        let visuals = ui.visuals();
        let focus_stroke = visuals.selection.stroke;
        let color = focus_stroke.color;
        let track_fill = visuals.faint_bg_color;
        let cursor_stroke = visuals.widgets.noninteractive.fg_stroke;
        let step = chart.width() / self.frames.len() as f32;
        let cursor = chart.left() + (index as f32 + 0.5) * step;
        for (row, (label, unit, read)) in TRACKS.iter().enumerate() {
            let top = chart.top() + row as f32 * row_height;
            let track = egui::Rect::from_min_size(
                egui::pos2(chart.left(), top),
                egui::vec2(chart.width(), row_height - 3.0),
            );
            painter.rect_filled(track, 0, track_fill);
            let peak = self
                .frames
                .iter()
                .filter_map(read)
                .fold(f64::EPSILON, f64::max);
            let mut line = Vec::new();
            for (position, frame) in self.frames.iter().enumerate() {
                if let Some(value) = read(frame) {
                    let x = track.left() + (position as f32 + 0.5) * step;
                    let y = track.bottom() - ((value / peak) as f32) * (track.height() - 2.0);
                    line.push(egui::pos2(x, y));
                } else {
                    draw_line(&painter, &mut line, color);
                }
            }
            draw_line(&painter, &mut line, color);
            painter.vline(cursor, track.y_range(), cursor_stroke);
            let value = match read(frame) {
                Some(value) => format!("{value:.2}"),
                None if *label == "GPU Scene" => gpu_label(
                    frame.render.gpu,
                    self.gpu_pending
                        .as_ref()
                        .is_some_and(|(id, _)| *id == frame.id),
                )
                .to_owned(),
                None => "Unavailable".to_owned(),
            };
            let response = ui.put(
                egui::Rect::from_min_size(
                    egui::pos2(rect.left(), top),
                    egui::vec2((label_width - 4.0).max(0.0), row_height),
                ),
                egui::Label::new(format!("{label} ({unit})  {value}"))
                    .halign(egui::Align::Min)
                    .truncate(),
            );
            if *label == "Process Resident" {
                if let Some((_, age)) = frame.resident {
                    response.on_hover_text(format!("Sample age {} ms", age.as_millis()));
                }
            } else if *label == "Tracked Assets" {
                if let Some(assets) = &frame.render.assets {
                    response.on_hover_text(asset_breakdown(assets));
                }
            }
        }
        if response.has_focus() {
            painter.rect_stroke(chart, 0, focus_stroke, egui::StrokeKind::Inside);
        }
        response.on_hover_text("Select a Frame · Left/Right to Step · End to Follow Latest");
    }
}

type Track = (&'static str, &'static str, fn(&Frame) -> Option<f64>);
const TRACKS: [Track; 6] = [
    ("CPU Work", "ms", |frame| frame.cpu_ms),
    ("Renderer Prepare", "ms", |frame| {
        frame.render.prepare_us.map(|us| us / 1000.0)
    }),
    ("Present Interval", "ms", |frame| frame.present_ms),
    ("GPU Scene", "ms", |frame| match frame.render.gpu {
        Gpu::MeasuredUs(us) => Some(us / 1000.0),
        _ => None,
    }),
    ("Process Resident", "MiB", |frame| {
        frame.resident.map(|(bytes, _)| bytes as f64 / MIB)
    }),
    ("Tracked Assets", "MiB", |frame| {
        frame.render.asset_bytes.map(|bytes| bytes as f64 / MIB)
    }),
];

/// Tracked Assets counts GPU memory. Mesh source bytes are what the import
/// budget admits; uncoloured vertices take more room on the GPU.
fn asset_breakdown(assets: &AssetBytes) -> String {
    let mib = |bytes: u64| bytes as f64 / MIB;
    format!(
        "Meshes on GPU {:.2} MiB, retiring {:.2} MiB (source {:.2} MiB)\nTextures on GPU {:.2} MiB, retiring {:.2} MiB",
        mib(assets.mesh_live),
        mib(assets.mesh_retired),
        mib(assets.mesh_source),
        mib(assets.texture_live),
        mib(assets.texture_retired),
    )
}

fn draw_line(painter: &egui::Painter, line: &mut Vec<egui::Pos2>, color: egui::Color32) {
    match line.len() {
        0 => {}
        1 => {
            painter.circle_filled(line.pop().unwrap(), 1.5, color);
        }
        _ => {
            painter.add(egui::Shape::line(
                std::mem::take(line),
                egui::Stroke::new(1.5, color),
            ));
        }
    }
}

fn gpu_label(gpu: Gpu, waiting: bool) -> &'static str {
    match gpu {
        Gpu::NoScene => "No Scene Callback",
        Gpu::Unsupported => "Unavailable",
        Gpu::Busy => "Readback Busy",
        Gpu::Failed => "Readback Failed",
        Gpu::Pending if waiting => "Pending",
        Gpu::Pending => "Unresolved at Pause",
        Gpu::MeasuredUs(_) => unreachable!("measured GPU durations have a track value"),
    }
}

#[cfg(target_os = "linux")]
fn resident_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let mut fields = line.split_whitespace();
    let kib: u64 = fields.next()?.parse().ok()?;
    (fields.next()? == "kB").then_some(())?;
    kib.checked_mul(1024)
}

#[cfg(windows)]
fn resident_bytes() -> Option<u64> {
    Some(
        winsafe::HPROCESS::GetCurrentProcess()
            .GetProcessMemoryInfo()
            .ok()?
            .WorkingSetSize as u64,
    )
}

#[cfg(not(any(target_os = "linux", windows)))]
fn resident_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_attributes_previous_cpu_and_present_to_unique_frames() {
        let mut profiler = Profiler::default();
        assert!(profiler.begin_frame(8, None).is_none());
        profiler.set_recording(true);
        let base = Instant::now();
        profiler.begin_frame(9, Some(0.001));
        profiler.begin_frame(9, Some(0.050));
        assert!(
            profiler.frames.is_empty(),
            "an extra UI pass has no earlier report"
        );
        let pending = profiler.pending.take().unwrap();
        profiler.finish_frame(pending, Some(0.002), Some((9, base)));

        profiler.begin_frame(10, Some(0.002));
        let pending = profiler.pending.take().unwrap();
        profiler.finish_frame(
            pending,
            Some(0.063),
            Some((10, base + Duration::from_millis(80))),
        );
        profiler.begin_frame(11, Some(0.063));
        let pending = profiler.pending.take().unwrap();
        profiler.finish_frame(
            pending,
            Some(0.005),
            Some((99, base + Duration::from_millis(95))),
        );

        assert_eq!(
            profiler
                .frames
                .iter()
                .map(|frame| frame.id)
                .collect::<Vec<_>>(),
            [9, 10, 11]
        );
        assert!((profiler.frames[1].cpu_ms.unwrap() - 63.0).abs() < 0.01);
        assert_eq!(profiler.frames[1].present_ms, Some(80.0));
        assert_eq!(profiler.frames[0].present_ms, None);
        assert_eq!(profiler.frames[2].present_ms, None);
    }

    #[test]
    fn profile_wraps_clamps_selection_and_freezes_on_pause() {
        let mut profiler = Profiler::default();
        profiler.set_recording(true);
        for id in 0..=CAPACITY as u64 {
            profiler.begin_frame(id, Some(0.001));
        }
        profiler.selected = Some(0);
        profiler.begin_frame(CAPACITY as u64 + 1, Some(0.001));
        assert_eq!(profiler.frames.len(), CAPACITY);
        assert_eq!(profiler.frames[0].id, 1);
        assert_eq!(profiler.selected, Some(1));
        assert_eq!(profiler.selection(), 0);
        profiler.set_recording(false);
        for id in (CAPACITY as u64 + 2)..(CAPACITY as u64 + 10) {
            assert!(profiler.begin_frame(id, Some(0.250)).is_none());
            profiler.arm_present(id);
        }
        assert_eq!(profiler.frames.len(), CAPACITY);
        assert_eq!(profiler.frames.back().unwrap().id, CAPACITY as u64);
        assert!(profiler.resident.is_none());
        assert!(profiler.gpu_pending.is_none());
    }

    #[test]
    fn profile_chart_scrubs_and_requests_no_idle_repaint() {
        use egui::{Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
        let mut profiler = Profiler::default();
        profiler.set_recording(true);
        for id in 20..=23 {
            profiler.begin_frame(id, Some(0.002));
        }
        profiler.set_recording(false);
        let ctx = egui::Context::default();
        let pass = |profiler: &mut Profiler, events| {
            let mut output = ctx.run_ui(
                RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 128.0))),
                    events,
                    ..Default::default()
                },
                |ui| profiler.ui(ui),
            );
            let asset_label_is_visible = output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text)
                    if text.galley.text().starts_with("Tracked Assets")
                        && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
            });
            assert!(
                asset_label_is_visible,
                "all tracks fit in the default-height dock"
            );
            output.textures_delta.clear();
            output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        for _ in 0..5 {
            pass(&mut profiler, vec![]);
        }
        assert_eq!(pass(&mut profiler, vec![]), Duration::MAX);
        profiler.set_recording(true);
        for _ in 0..5 {
            assert_eq!(pass(&mut profiler, vec![]), Duration::MAX);
        }
        profiler.set_recording(false);

        // Click the first sample, then step right on the focused plot.
        let pos = Pos2::new(280.0, 55.0);
        let pointer = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        pass(&mut profiler, vec![Event::PointerMoved(pos), pointer(true)]);
        pass(&mut profiler, vec![pointer(false)]);
        assert_eq!(profiler.selected, Some(20));
        pass(
            &mut profiler,
            vec![Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert_eq!(profiler.selected, Some(21));
    }

    #[test]
    fn tracked_assets_breakdown_keeps_source_apart_from_gpu() {
        let text = asset_breakdown(&AssetBytes {
            mesh_source: 3 * 1024 * 1024,
            mesh_live: 4 * 1024 * 1024,
            mesh_retired: 1024 * 1024,
            texture_live: 2 * 1024 * 1024,
            texture_retired: 0,
        });
        assert_eq!(
            text,
            "Meshes on GPU 4.00 MiB, retiring 1.00 MiB (source 3.00 MiB)\nTextures on GPU 2.00 MiB, retiring 0.00 MiB"
        );
    }

    #[test]
    #[ignore = "explicit release benchmark of a populated chart and editor recorder"]
    fn benchmark_profiler_recording() {
        let fixture = |id: u64| Frame {
            id,
            cpu_ms: Some(2.0 + (id % 15) as f64 * 0.08),
            present_ms: Some(16.6 + (id % 12) as f64 * 0.03),
            render: Sample {
                prepare_us: Some(1100.0 + (id % 19) as f64 * 10.0),
                asset_bytes: Some(35_600_000 + id % 25 * 18_000),
                assets: None,
                gpu: Gpu::MeasuredUs(960.0 + (id % 15) as f64 * 14.0),
            },
            resident: Some((140_000_000 + id % 60 * 100_000, Duration::ZERO)),
            play: None,
            extra: None,
            reused_play: false,
            skipped_ticks: 0,
            script_bytes: 0,
            script_evicted: false,
        };
        for recording in [false, true] {
            let ctx = egui::Context::default();
            let mut profiler = Profiler::default();
            profiler.set_recording(recording);
            profiler.frames = (0..CAPACITY as u64).map(fixture).collect();
            let mut samples = Vec::with_capacity(120);
            let mut resident_samples = 0;
            for frame in 0..135 {
                // Age the process sample as if this frame arrived at 60 Hz.
                // Preserve the actual read and caching cost inside the timer.
                if frame % 15 == 0 {
                    profiler.resident = None;
                }
                let start = Instant::now();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(900.0, 200.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let id = ui.ctx().cumulative_frame_nr() + CAPACITY as u64;
                        std::hint::black_box(profiler.begin_frame(id, Some(0.002)));
                        if recording && profiler.frames.back().is_some_and(|row| row.id == id - 1) {
                            // This headless pass has no Vulkan callbacks. Keep
                            // all six tracks populated in both benchmark modes.
                            *profiler.frames.back_mut().unwrap() = fixture(id - 1);
                        }
                        profiler.ui(ui);
                        profiler.arm_present(id);
                    },
                );
                std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
                output.textures_delta.clear();
                if frame >= 15 {
                    samples.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                resident_samples += usize::from(frame % 15 == 0 && profiler.resident.is_some());
            }
            assert_eq!(profiler.frames.len(), CAPACITY);
            assert_eq!(resident_samples, if recording { 9 } else { 0 });
            let last_id = profiler.frames.back().unwrap().id;
            assert_eq!(
                last_id,
                if recording {
                    CAPACITY as u64 + 133
                } else {
                    CAPACITY as u64 - 1
                }
            );
            samples.sort_unstable_by(f64::total_cmp);
            println!(
                "Profiler recording={recording} · 300 frames through tessellation · p50 {:.3} ms · p95 {:.3} ms · n={}",
                samples[60], samples[113], samples.len()
            );
            profiler.set_recording(false);
        }
    }

    #[test]
    fn script_profile_preserves_an_aborted_attempt_on_the_pause_frame() {
        let mut profiler = Profiler::default();
        profiler.set_recording(true);
        profiler.begin_frame(5, Some(0.001));
        let receipt = Arc::new(PlayProfile {
            epoch: profiler.script_epoch(),
            key: Default::default(),
            visit: None,
            scene_id: Some("scene".into()),
            tick: 8,
            previous_tick: 7,
            revision: 7,
            operation: crate::behavior_worker::ProfileOperation::Step,
            aborted: true,
            report: Default::default(),
        });
        profiler.capture_script_exception(receipt.clone(), |_| None);
        // Egui can discard the first layout pass. A presented failure still
        // belongs to this root frame, even if the Pause click is in the next pass.
        profiler.begin_frame(5, Some(0.001));
        profiler.set_recording(false);
        let frame = &profiler.frames[profiler.selection()];
        assert_eq!(frame.id, 5);
        assert!(Arc::ptr_eq(
            &frame.extra.as_ref().unwrap().profile,
            &receipt
        ));
        assert!(frame.cpu_ms.is_none());
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn profile_reads_current_process_resident_bytes() {
        assert!(resident_bytes().is_some_and(|bytes| bytes > 0));
    }
}
