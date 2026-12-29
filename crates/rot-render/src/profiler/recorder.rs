//! A ring of the last 300 frames' timings and the chart that draws it.
//! The editor's Profiler pane and a Development Build's Profiler both use it.

use super::{AssetBytes, CpuFrame, Gpu, Receipt, Sample};
use eframe::egui;
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};

pub const CAPACITY: usize = 300;
/// GPU readbacks a recorder waits for; each view keeps a ring of three.
const MAX_GPU_PENDING: usize = 8;
const RSS_INTERVAL: Duration = Duration::from_millis(250);
const MIB: f64 = 1024.0 * 1024.0;

#[derive(Default)]
pub struct Recorder {
    recording: bool,
    pub frames: VecDeque<Frame>,
    /// The frame the chart shows; `None` follows the latest.
    pub selected: Option<u64>,
    pub pending: Option<Pending>,
    /// Frames whose GPU readback is still in flight, oldest first.
    pub gpu_pending: VecDeque<(u64, Receipt)>,
    last_present: Option<Instant>,
    pub resident: Option<Resident>,
}

/// The frame being drawn now. It is finished when the next frame begins.
pub struct Pending {
    pub id: u64,
    pub render: Receipt,
    pub resident: Option<(u64, Duration)>,
    pub armed: bool,
    pub lua_ms: Option<f64>,
    pub cpu: Option<Arc<CpuFrame>>,
}

#[derive(Clone)]
pub struct Frame {
    pub id: u64,
    pub cpu_ms: Option<f64>,
    /// Time since the previous frame was presented (the editor), or since
    /// the previous frame began (a built game, which has no present observer).
    pub present_ms: Option<f64>,
    pub lua_ms: Option<f64>,
    pub render: Sample,
    pub resident: Option<(u64, Duration)>,
    /// The ticks' systems and Lua callbacks, while a tick was profiled.
    pub cpu: Option<Arc<CpuFrame>>,
}

pub struct Resident {
    time: Instant,
    bytes: Option<u64>,
}

/// A chart row: label, unit and how to read a frame's value.
pub type Track = (&'static str, &'static str, fn(&Frame) -> Option<f64>);

const CPU: Track = ("CPU Work", "ms", |frame| frame.cpu_ms);
const PREPARE: Track = ("Renderer Prepare", "ms", |frame| {
    frame.render.prepare_us.map(|us| us / 1000.0)
});
const GPU: Track = ("GPU Scene", "ms", |frame| match frame.render.gpu {
    Gpu::MeasuredUs(us) => Some(us / 1000.0),
    _ => None,
});
const RESIDENT: Track = ("Process Resident", "MiB", |frame| {
    frame.resident.map(|(bytes, _)| bytes as f64 / MIB)
});
const ASSETS: Track = ("Tracked Assets", "MiB", |frame| {
    frame.render.asset_bytes.map(|bytes| bytes as f64 / MIB)
});

/// The editor's tracks. Present Interval needs the editor's present observer.
pub const EDITOR_TRACKS: [Track; 6] = [
    CPU,
    PREPARE,
    ("Present Interval", "ms", |frame| frame.present_ms),
    GPU,
    RESIDENT,
    ASSETS,
];

/// A Development Build's tracks: the interval is measured with the clock,
/// and Lua is the tick's total script time.
pub const BUILD_TRACKS: [Track; 7] = [
    CPU,
    PREPARE,
    ("Frame Interval", "ms", |frame| frame.present_ms),
    GPU,
    ("Lua", "ms", |frame| frame.lua_ms),
    RESIDENT,
    ASSETS,
];

impl Recorder {
    pub fn recording(&self) -> bool {
        self.recording
    }

    /// Start or stop recording. The unfinished frame is returned to the
    /// caller, which may finish it with [`Recorder::finish_frame`] before
    /// calling [`Recorder::forget_in_flight`].
    pub fn set_recording(&mut self, recording: bool) -> Option<Pending> {
        self.recording = recording;
        self.pending.take()
    }

    /// Drop observations that would otherwise land on a later frame.
    pub fn forget_in_flight(&mut self) {
        self.gpu_pending.clear();
        self.last_present = None;
        self.resident = None;
    }

    /// Begin frame `id`, finishing the previous one with its CPU time.
    /// `now` ends the previous frame's interval; the editor, which observes
    /// presents instead, uses the parts below. Returns the receipt the
    /// renderer fills in.
    pub fn begin_frame(
        &mut self,
        id: u64,
        previous_cpu: Option<f32>,
        now: Instant,
    ) -> Option<Receipt> {
        if !self.recording {
            return None;
        }
        if let Some(pending) = &self.pending {
            if pending.id == id {
                return Some(pending.render.clone());
            }
        }
        self.collect_gpu();
        if let Some(pending) = self.pending.take() {
            let ended = Some((pending.id, now));
            self.finish_frame(pending, previous_cpu, ended);
        }
        Some(self.start_frame(id))
    }

    /// Open frame `id` after the previous frame was finished.
    pub fn start_frame(&mut self, id: u64) -> Receipt {
        let render = Receipt::default();
        self.pending = Some(Pending {
            id,
            render: render.clone(),
            resident: None,
            armed: false,
            lua_ms: None,
            cpu: None,
        });
        render
    }

    /// Set the systems and callbacks of the frame being drawn.
    pub fn set_cpu(&mut self, cpu: Arc<CpuFrame>) {
        if let Some(pending) = &mut self.pending {
            pending.cpu = Some(cpu);
        }
    }

    /// Called after the frame's UI work. Samples process memory at most
    /// every 250 ms. Returns whether frame `id` was armed now.
    pub fn arm(&mut self, id: u64, resident_bytes: impl FnOnce() -> Option<u64>) -> bool {
        let Some(pending) = self
            .pending
            .as_mut()
            .filter(|pending| pending.id == id && !pending.armed)
        else {
            return false;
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
        true
    }

    /// Add script time to the frame being drawn.
    pub fn add_lua(&mut self, time: Duration) {
        if let Some(pending) = &mut self.pending {
            let ms = time.as_secs_f64() * 1000.0;
            pending.lua_ms = Some(pending.lua_ms.unwrap_or(0.0) + ms);
        }
    }

    /// Push a finished frame. `present` is the time the frame was presented
    /// (or began), with its id.
    pub fn finish_frame(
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
            // An earlier receipt may have completed during this paint's prepare.
            self.collect_gpu();
            if self.gpu_pending.len() == MAX_GPU_PENDING {
                self.gpu_pending.pop_front();
            }
            self.gpu_pending.push_back((pending.id, pending.render));
        }
        if self.frames.len() == CAPACITY {
            self.frames.pop_front();
        }
        self.frames.push_back(Frame {
            id: pending.id,
            cpu_ms: cpu
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                .map(|seconds| f64::from(seconds) * 1000.0),
            present_ms,
            lua_ms: pending.lua_ms,
            render,
            resident: pending.resident,
            cpu: pending.cpu,
        });
        if let Some(selected) = &mut self.selected {
            *selected = (*selected).max(self.frames[0].id);
        }
    }

    /// Land completed GPU readbacks on the frames that asked for them.
    pub fn collect_gpu(&mut self) {
        let frames = &mut self.frames;
        self.gpu_pending.retain(|(id, receipt)| {
            let sample = receipt.sample();
            if sample.gpu == Gpu::Pending {
                return true;
            }
            if let Some(frame) = frames.iter_mut().rev().find(|frame| frame.id == *id) {
                frame.render.gpu = sample.gpu;
                frame.render.passes = sample.passes;
            }
            false
        });
    }

    /// Index of the frame the chart shows.
    pub fn selection(&self) -> usize {
        self.selected
            .and_then(|selected| self.frames.iter().position(|frame| frame.id == selected))
            .unwrap_or_else(|| self.frames.len().saturating_sub(1))
    }

    /// The GPU status shown beside this frame's track value.
    pub fn gpu_state_label(&self, frame: &Frame) -> &'static str {
        match frame.render.gpu {
            Gpu::NoScene => "No Scene Callback",
            Gpu::Unsupported => "Unavailable",
            Gpu::Busy => "Readback Busy",
            Gpu::Failed => "Readback Failed",
            Gpu::Captured => "Frame Debugger Capture",
            Gpu::Pending if self.gpu_pending.iter().any(|(id, _)| *id == frame.id) => "Pending",
            Gpu::Pending => "Unresolved at Pause",
            Gpu::MeasuredUs(_) => "Measured",
        }
    }

    /// One row per track over the recorded frames. Click or drag to select a
    /// frame; Left and Right step, End follows the latest. Needs a frame.
    pub fn chart(&mut self, ui: &mut egui::Ui, tracks: &[Track]) {
        let row_height = ui.text_style_height(&egui::TextStyle::Body);
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), row_height * tracks.len() as f32),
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
        for (row, (label, unit, read)) in tracks.iter().enumerate() {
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
                None if *label == "GPU Scene" => self.gpu_state_label(frame).to_owned(),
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

/// Tracked Assets counts GPU memory. Mesh source bytes are what the import
/// budget admits; uncoloured vertices take more room on the GPU.
pub fn asset_breakdown(assets: &AssetBytes) -> String {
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

/// The process's resident memory, read from `/proc/self/status`.
#[cfg(target_os = "linux")]
pub fn resident_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    let mut fields = line.split_whitespace();
    let kib: u64 = fields.next()?.parse().ok()?;
    (fields.next()? == "kB").then_some(())?;
    kib.checked_mul(1024)
}

/// Only Linux is read here; the editor reads Windows itself.
#[cfg(not(target_os = "linux"))]
pub fn resident_bytes() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Metrics;

    #[test]
    fn profile_recorder_keeps_300_frames_and_wraps() {
        let mut recorder = Recorder::default();
        assert!(recorder.begin_frame(0, None, Instant::now()).is_none());
        assert!(recorder.set_recording(true).is_none());
        let base = Instant::now();
        for id in 0..=CAPACITY as u64 + 1 {
            let at = base + Duration::from_millis(id * 16);
            recorder.begin_frame(id, Some(0.002), at);
            recorder.add_lua(Duration::from_micros(250));
            recorder.add_lua(Duration::from_micros(250));
        }
        assert_eq!(recorder.frames.len(), CAPACITY);
        assert_eq!(recorder.frames[0].id, 1);
        assert_eq!(recorder.frames.back().unwrap().id, CAPACITY as u64);
        let last = recorder.frames.back().unwrap();
        assert!((last.cpu_ms.unwrap() - 2.0).abs() < 1e-6);
        assert!((last.present_ms.unwrap() - 16.0).abs() < 1e-6);
        assert!((last.lua_ms.unwrap() - 0.5).abs() < 1e-9);
        assert!(recorder.set_recording(false).is_some());
        recorder.forget_in_flight();
        assert!(recorder.begin_frame(999, Some(0.1), base).is_none());
        assert_eq!(recorder.frames.len(), CAPACITY, "paused, nothing recorded");
    }

    #[test]
    fn profile_recorder_lands_a_deferred_gpu_result_on_its_own_frame() {
        let timing = Metrics {
            timestamp_enabled: true,
            ..Default::default()
        };
        let mut recorder = Recorder::default();
        recorder.set_recording(true);
        let first = recorder.begin_frame(1, None, Instant::now()).unwrap();
        first.prepared(100.0, &timing, true, false);
        let second = recorder.begin_frame(2, None, Instant::now()).unwrap();
        assert_eq!(recorder.gpu_pending.front().map(|(id, _)| *id), Some(1));
        // Readbacks overlap: the second frame waits beside the first.
        second.prepared(100.0, &timing, true, false);
        let third = recorder.begin_frame(3, None, Instant::now()).unwrap();
        assert_eq!(recorder.gpu_pending.len(), 2);
        // With every slot in flight a frame reports Busy.
        third.prepared(100.0, &timing, false, false);
        let mut passes = super::super::PassTimes::default();
        passes.push(super::super::GpuPass::Scene, 600.0);
        // They may complete out of order.
        second.complete(Some(650.0), passes);
        recorder.begin_frame(4, None, Instant::now());
        assert_eq!(recorder.frames[1].render.gpu, Gpu::MeasuredUs(650.0));
        assert_eq!(recorder.frames[0].render.gpu, Gpu::Pending);
        assert_eq!(recorder.gpu_state_label(&recorder.frames[0]), "Pending");
        first.complete(Some(725.0), passes);
        recorder.begin_frame(5, None, Instant::now());
        assert_eq!(recorder.frames[0].render.gpu, Gpu::MeasuredUs(725.0));
        assert_eq!(
            recorder.frames[0]
                .render
                .passes
                .get(super::super::GpuPass::Scene),
            Some(600.0)
        );
        assert_eq!(recorder.frames[2].render.gpu, Gpu::Busy);
        assert!(recorder.gpu_pending.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn profile_recorder_reads_resident_bytes() {
        assert!(resident_bytes().is_some_and(|bytes| bytes > 0));
    }
}
