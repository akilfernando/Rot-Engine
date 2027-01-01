//! Capture the native root frames the editor already draws.
//!
//! The frame ring and its chart are `rot_render::profiler::Recorder`. The
//! editor keeps its Lua callback detail beside it, one entry per frame. A
//! capture a Development Build saved opens read-only in place of the ring,
//! and so do the frames of a running one the pane is attached to.

pub(super) mod attach;
pub(super) mod memory;
mod scripts;
pub(super) use scripts::Action as ScriptAction;

use crate::behavior_worker::{Frame as PlayFrame, PlayProfile};
use crate::strings::Text;
use eframe::egui;
#[cfg(test)]
use rot_render::profiler::{asset_breakdown, AssetBytes, Frame, Gpu, Sample, CAPACITY};
use rot_render::profiler::{
    gpu_passes_ui, systems_ui, CpuFrame, Pending, Receipt, Recorder, BUILD_TRACKS, EDITOR_TRACKS,
};
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;
use wgpu_hal::vulkan::rot_present;

const SCRIPT_HISTORY_BYTES: usize = 16 * 1024 * 1024;
static SCRIPT_EPOCH: AtomicU64 = AtomicU64::new(1);

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    #[default]
    Overview,
    GpuPasses,
    Systems,
    Scripts,
    Memory,
}

/// A saved capture, or a running game's frames, shown read-only.
struct Opened {
    /// The file, game and adapter it came from.
    title: String,
    recorder: Recorder,
    /// The running game the frames come from, when attached.
    live: Option<attach::Live>,
}

#[derive(Default)]
pub(super) struct Profiler {
    recorder: Recorder,
    script_epoch: u64,
    tab: Tab,
    opened: Option<Opened>,
    /// Why the last capture did not open.
    open_error: Option<String>,
    /// The last Play profile's systems, reused while that tick is shown.
    last_cpu: Option<(Arc<PlayProfile>, Arc<CpuFrame>)>,
    scripts: scripts::View,
    script_bytes: usize,
    /// Lua detail for each recorded frame, in the same order as the recorder's.
    script_frames: VecDeque<ScriptFrame>,
    script_pending: Option<ScriptPending>,
    pub(super) memory: memory::View,
    /// Attach to Running Game.
    attach: attach::Menu,
    /// Tests: the next `ui_for_scene` returns this, as if its button were clicked.
    #[cfg(test)]
    pub(super) click: Option<ScriptAction>,
}

/// Tests read the recorder's ring through the editor's profiler.
#[cfg(test)]
impl std::ops::Deref for Profiler {
    type Target = Recorder;
    fn deref(&self) -> &Recorder {
        &self.recorder
    }
}

#[cfg(test)]
impl std::ops::DerefMut for Profiler {
    fn deref_mut(&mut self) -> &mut Recorder {
        &mut self.recorder
    }
}

struct ScriptPending {
    id: u64,
    play: Option<scripts::Displayed>,
    extra: Option<Arc<scripts::Capture>>,
}

struct ScriptFrame {
    id: u64,
    play: Option<scripts::Displayed>,
    extra: Option<Arc<scripts::Capture>>,
    reused_play: bool,
    skipped_ticks: u64,
    script_bytes: usize,
    script_evicted: bool,
}

impl Profiler {
    #[cfg(test)]
    pub(super) fn inspect_frame(&self) -> Value {
        self.inspect(0)
    }

    /// The selected frame, and the latest memory snapshot's totals by kind
    /// with its `memory_rows` largest rows.
    pub(super) fn inspect(&self, memory_rows: usize) -> Value {
        let recorder = &self.recorder;
        let frame = recorder.frames.get(recorder.selection()).map(|frame| {
            let tracks = EDITOR_TRACKS.map(
                |(label, unit, read)| json!({"label":label, "unit":unit, "value":read(frame)}),
            );
            let selection = if recorder.selected == Some(frame.id) {
                "pinned"
            } else {
                "latest"
            };
            let mut value = json!({
                "id":frame.id.to_string(), "selection":selection, "tracks":tracks,
                "gpu_scene_state":recorder.gpu_state_label(frame),
                "resident_sample_age_ms":frame.resident.map(|(_, age)| age.as_millis())
            });
            // GPU passes, and the Play tick's systems and Lua callbacks.
            value
                .as_object_mut()
                .expect("frame object")
                .extend(rot_app::profile_capture::inspect_detail(frame));
            value
        });
        let mut value = json!({"recording":recorder.recording(), "frame_count":recorder.frames.len(), "frame":frame});
        if let Some(opened) = &self.opened {
            value["open_capture"] = json!({"title":opened.title, "frame_count":opened.recorder.frames.len(),
                "live":opened.live.as_ref().map(attach::Live::state_key)});
        }
        if let Some(taken) = self.memory.latest() {
            let snapshot = &taken.snapshot;
            let row = |row: &rot_render::profiler::memory::MemoryRow| json!({"kind":row.kind.key(), "name":row.name, "asset_id":row.asset, "bytes":row.bytes});
            value["memory"] = json!({
                "label":taken.label, "source":snapshot.source,
                "taken_ms":snapshot.taken_ms.to_string(),
                "resident_bytes":snapshot.resident,
                "tracked_asset_bytes":snapshot.tracked_assets,
                "row_count":snapshot.rows.len(),
                "totals":snapshot.totals().into_iter()
                    .map(|(kind, bytes)| json!({"kind":kind.key(), "bytes":bytes}))
                    .collect::<Vec<_>>(),
                "rows":snapshot.rows.iter().take(memory_rows).map(row).collect::<Vec<_>>(),
                "note":taken.note,
            });
        }
        value
    }

    /// Add a memory snapshot a Development Build saved to the Memory tab.
    pub(super) fn open_snapshot(&mut self, path: &Path) {
        match rot_app::memory_snapshot::open(path) {
            Ok(snapshot) => {
                let label = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.memory.push(memory::Taken {
                    label,
                    snapshot,
                    note: None,
                });
                self.memory.error = None;
                self.tab = Tab::Memory;
            }
            Err(error) => {
                self.memory.error = Some(format!("Couldn't open the snapshot. {error}."));
            }
        }
    }

    /// Show a capture a Development Build saved, read-only, in place of the
    /// editor's frames.
    pub(super) fn open_capture(&mut self, path: &Path) {
        let capture = rot_app::profile_capture::open(path).and_then(|capture| {
            if capture.frames.is_empty() {
                Err("It has no frames".into())
            } else {
                Ok(capture)
            }
        });
        let capture = match capture {
            Ok(capture) => capture,
            Err(error) => {
                self.open_error = Some(format!("Couldn't open the capture. {error}."));
                return;
            }
        };
        let mut title = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        for part in [
            Some(&capture.game).filter(|game| !game.is_empty()),
            capture.adapter.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            title.push_str(" · ");
            title.push_str(part);
        }
        let mut recorder = Recorder::default();
        let skip = capture
            .frames
            .len()
            .saturating_sub(rot_render::profiler::CAPACITY);
        recorder.frames = capture.frames.into_iter().skip(skip).collect();
        self.opened = Some(Opened {
            title,
            recorder,
            live: None,
        });
        self.open_error = None;
        if self.tab == Tab::Scripts {
            self.tab = Tab::Overview;
        }
    }

    /// Attach to a running Development Build: its frames fill a live,
    /// read-only recorder drawn with the built-game tracks.
    fn attach(&mut self, running: &rot_app::profile_link::Running) {
        match attach::Live::attach(running) {
            Ok(live) => {
                let mut recorder = Recorder::default();
                // Shows "Waiting for frames" until the first arrive.
                recorder.set_recording(true);
                self.opened = Some(Opened {
                    title: live.title(),
                    recorder,
                    live: Some(live),
                });
                self.open_error = None;
                if self.tab == Tab::Scripts {
                    self.tab = Tab::Overview;
                }
            }
            Err(error) => {
                self.open_error = Some(format!("Couldn't attach to the game. {error}."));
            }
        }
    }

    /// The Play tick's systems and callbacks go with the frame being drawn.
    /// Give the frame its Play tick's systems. `labels` names each report
    /// row's script as the Scripts tab does.
    fn note_play_profile(&mut self, profile: &Arc<PlayProfile>, labels: &[String]) {
        let cpu = match &self.last_cpu {
            Some((seen, cpu)) if Arc::ptr_eq(seen, profile) => Some(cpu.clone()),
            _ => rot_app::profile_capture::cpu_frame_labelled([(
                Some(profile.tick),
                &profile.report,
                labels,
            )])
            .map(Arc::new),
        };
        if let Some(cpu) = cpu {
            self.last_cpu = Some((profile.clone(), cpu.clone()));
            self.recorder.set_cpu(cpu);
        }
    }

    fn set_recording(&mut self, recording: bool) {
        self.script_epoch = if recording {
            SCRIPT_EPOCH.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        if let Some(pending) = self.recorder.set_recording(recording) {
            if self
                .script_pending
                .as_ref()
                .is_some_and(|script| script.id == pending.id && script.extra.is_some())
            {
                // Preserve an exception observed on the Pause frame itself.
                self.finish_frame(pending, None, None);
            }
        }
        self.script_pending = None;
        self.recorder.forget_in_flight();
        rot_present::clear();
    }

    pub(super) fn begin_frame(&mut self, id: u64, previous_cpu: Option<f32>) -> Option<Receipt> {
        if !self.recorder.recording() {
            return None;
        }
        if let Some(pending) = &self.recorder.pending {
            if pending.id == id {
                if let Some(script) = &mut self.script_pending {
                    script.play = None;
                }
                return Some(pending.render.clone());
            }
        }
        self.recorder.collect_gpu();
        if let Some(pending) = self.recorder.pending.take() {
            let present = rot_present::take();
            self.finish_frame(pending, previous_cpu, present);
        }
        self.script_pending = Some(ScriptPending {
            id,
            play: None,
            extra: None,
        });
        Some(self.recorder.start_frame(id))
    }

    /// Called after the document's UI work, before eframe paints and presents.
    pub(super) fn arm_present(&mut self, id: u64) {
        if self.recorder.arm(id, resident_bytes) {
            rot_present::arm(id);
        }
    }

    fn finish_frame(
        &mut self,
        pending: Pending,
        cpu: Option<f32>,
        present: Option<(u64, Instant)>,
    ) {
        let id = pending.id;
        let script = self.script_pending.take().filter(|script| script.id == id);
        self.recorder.finish_frame(pending, cpu, present);
        // Keep one detail entry per recorded frame.
        while self.script_frames.len() >= self.recorder.frames.len() {
            let evicted = self.script_frames.pop_front().expect("detail per frame");
            self.script_bytes -= evicted.script_bytes;
        }
        let (play, extra) = script.map_or((None, None), |script| (script.play, script.extra));
        let previous = self
            .script_frames
            .back()
            .and_then(|frame| frame.play.as_ref());
        let reused_play = play
            .as_ref()
            .zip(previous)
            .is_some_and(|(play, previous)| play.same(previous));
        let skipped_ticks = play
            .as_ref()
            .zip(previous)
            .map_or(0, |(play, previous)| play.gap_after(previous));
        if self.recorder.selected.is_none()
            && extra.as_ref().is_some_and(|sample| sample.profile.aborted)
        {
            self.recorder.selected = Some(id);
        }
        let script_bytes = play.as_ref().map_or(0, scripts::Displayed::capture_bytes)
            + extra.as_ref().map_or(0, |sample| sample.bytes);
        self.script_bytes += script_bytes;
        self.script_frames.push_back(ScriptFrame {
            id,
            play,
            extra,
            reused_play,
            skipped_ticks,
            script_bytes,
            script_evicted: false,
        });
        if self.script_bytes > SCRIPT_HISTORY_BYTES {
            for frame in self
                .script_frames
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
    }

    pub(super) fn script_epoch(&self) -> u64 {
        self.script_epoch
    }

    pub(super) fn capture_play(
        &mut self,
        frame: &PlayFrame,
        find: impl Fn(&str) -> Option<super::script_assets::ProjectSource>,
    ) {
        let Some(pending) = self.script_pending.as_mut() else {
            return;
        };
        let captured = frame
            .script_profile
            .as_ref()
            .filter(|profile| profile.epoch == self.script_epoch);
        let capture = captured.map(|profile| {
            self.script_frames
                .back()
                .and_then(|frame| frame.play.as_ref())
                .and_then(|play| play.capture_for(profile))
                .unwrap_or_else(|| Arc::new(scripts::Capture::new(profile.clone(), find)))
        });
        let labels: Vec<String> = capture.as_ref().map_or_else(Vec::new, |capture| {
            capture
                .sources
                .iter()
                .map(|source| source.label.clone())
                .collect()
        });
        pending.play = Some(scripts::Displayed::new(frame, capture));
        if let Some(profile) = captured {
            self.note_play_profile(profile, &labels);
        }
    }

    pub(super) fn capture_script_exception(
        &mut self,
        profile: Arc<PlayProfile>,
        find: impl Fn(&str) -> Option<super::script_assets::ProjectSource>,
    ) {
        if profile.epoch == self.script_epoch {
            if let Some(pending) = self.script_pending.as_mut() {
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
        if let Some(Opened {
            live: Some(live),
            recorder,
            ..
        }) = &mut self.opened
        {
            live.drain(recorder);
            if live.attached() {
                ui.ctx().request_repaint_after(attach::REDRAW);
            }
        }
        let (mut open, mut close) = (false, false);
        let mut attach_to = None;
        let frame_label = ui
            .horizontal(|ui| {
                if self.opened.is_some() {
                    close = ui
                        .button(Text::ProfileCloseCapture.plain())
                        .on_hover_text("Return to the editor's frames")
                        .clicked();
                    if let Some(Opened {
                        live: Some(live),
                        recorder,
                        ..
                    }) = &mut self.opened
                    {
                        live.buttons(ui, &recorder.frames);
                    }
                } else {
                    let recording = self.recorder.recording();
                    let (button, tip) = if recording {
                        ("Pause", "Freeze the capture")
                    } else {
                        ("Record", "Record new editor frames")
                    };
                    if ui.button(button).on_hover_text(tip).clicked() {
                        self.set_recording(!recording);
                    }
                    open = ui
                        .button(Text::ProfileOpenCapture.plain())
                        .on_hover_text("Open a capture a Development Build saved")
                        .clicked();
                    attach_to = self.attach.ui(ui, &attach::PROFILER_TIPS);
                }
                ui.selectable_value(&mut self.tab, Tab::Overview, Text::ProfileOverview.plain());
                ui.selectable_value(
                    &mut self.tab,
                    Tab::GpuPasses,
                    Text::ProfileGpuPasses.plain(),
                );
                ui.selectable_value(&mut self.tab, Tab::Systems, Text::ProfileSystems.plain());
                if self.opened.is_none() {
                    ui.selectable_value(&mut self.tab, Tab::Scripts, Text::ProfileScripts.plain());
                }
                ui.selectable_value(&mut self.tab, Tab::Memory, Text::ProfileMemory.plain());
                let recorder = match &mut self.opened {
                    Some(opened) => &mut opened.recorder,
                    None => &mut self.recorder,
                };
                let mut index = recorder.selection();
                let frames = &recorder.frames;
                if !matches!(self.tab, Tab::Overview | Tab::Memory) && !frames.is_empty() {
                    let slider = egui::Slider::new(&mut index, 0..=frames.len().saturating_sub(1))
                        .show_value(false);
                    let response = ui
                        .add(slider)
                        .on_hover_text(Text::ProfileTimelineTip.plain());
                    response.widget_info(|| {
                        egui::WidgetInfo::slider(
                            response.enabled(),
                            frames[index].id as f64,
                            Text::ProfileTimeline.plain(),
                        )
                    });
                    if response.changed() {
                        recorder.selected = Some(frames[index].id);
                    }
                    if ui.button(Text::ProfileFollowLatest.plain()).clicked() {
                        recorder.selected = None;
                    }
                }
                ui.allocate_space(egui::vec2(
                    134.0,
                    ui.text_style_height(&egui::TextStyle::Body),
                ))
                .1
            })
            .inner;
        if open {
            let picked = crate::platform::dialogs::pick_file(
                Text::ProfileOpenCapture.plain(),
                "Profiler Capture",
                &["json"],
            );
            if let Some(path) = picked {
                self.open_capture(&path);
            }
        }
        if close {
            self.opened = None;
        }
        if let Some(running) = attach_to {
            self.attach(&running);
        }
        if let Some(error) = &self.open_error {
            ui.label(error.as_str());
        }
        if let Some(opened) = &mut self.opened {
            let tip = match &opened.live {
                Some(_) => Text::ProfileRunningTip.plain(),
                None => "A saved capture; read-only",
            };
            ui.weak(opened.title.as_str()).on_hover_text(tip);
            if let Some(live) = &mut opened.live {
                live.status_ui(ui);
            }
        }
        if self.tab == Tab::Memory {
            // Snapshots are their own record; they need no recorded frames.
            self.memory.ui(ui);
            return None;
        }
        let (recorder, tracks): (_, &[_]) = match &mut self.opened {
            Some(opened) => (&mut opened.recorder, &BUILD_TRACKS),
            None => (&mut self.recorder, &EDITOR_TRACKS),
        };
        if recorder.frames.is_empty() {
            ui.label(if recorder.recording() {
                "Waiting for frames"
            } else {
                "No Frames Recorded"
            });
            return None;
        }
        // A built game's tick runs inside its CPU Work; the editor's runs on
        // the Play worker.
        let built = self.opened.is_some();
        let recorder = match &mut self.opened {
            Some(opened) => &mut opened.recorder,
            None => &mut self.recorder,
        };
        let action = match self.tab {
            Tab::Scripts => {
                let index = recorder.selection();
                let frame = &self.script_frames[index];
                debug_assert_eq!(frame.id, recorder.frames[index].id);
                self.scripts.show(ui, frame, scene)
            }
            Tab::Overview => {
                egui::ScrollArea::vertical().show(ui, |ui| recorder.chart(ui, tracks));
                None
            }
            Tab::GpuPasses => {
                let frame = &recorder.frames[recorder.selection()];
                let state = recorder.gpu_state_label(frame);
                egui::ScrollArea::vertical().show(ui, |ui| gpu_passes_ui(ui, frame, state));
                None
            }
            Tab::Systems => {
                let frame = &recorder.frames[recorder.selection()];
                egui::ScrollArea::vertical().show(ui, |ui| systems_ui(ui, frame, built));
                None
            }
            // Drawn above, before the frames are needed.
            Tab::Memory => None,
        };
        self.scripts.source_window(ui.ctx());
        let recorder = match &self.opened {
            Some(opened) => &opened.recorder,
            None => &self.recorder,
        };
        ui.put(
            frame_label,
            egui::Label::new(format!(
                "Frame {}",
                recorder.frames[recorder.selection()].id
            )),
        );
        action
    }
}

/// Process Resident, read the same way as in a Development Build.
pub(super) use rot_app::resident_bytes;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_reads_the_same_completed_frame_as_the_chart() {
        let mut profiler = Profiler::default();
        assert_eq!(
            profiler.inspect_frame(),
            json!({"recording":false,"frame_count":0,"frame":null})
        );
        profiler.set_recording(true);
        assert_eq!(
            profiler.inspect_frame(),
            json!({"recording":true,"frame_count":0,"frame":null})
        );
        profiler.recorder.frames.extend([
            Frame {
                id: 20,
                cpu_ms: None,
                present_ms: Some(9.5),
                lua_ms: None,
                render: Sample {
                    asset_bytes: Some(1024 * 1024),
                    gpu: Gpu::Pending,
                    ..Default::default()
                },
                resident: Some((8 * 1024 * 1024, Duration::from_millis(32))),
                cpu: None,
            },
            Frame {
                id: 21,
                cpu_ms: Some(4.0),
                present_ms: None,
                lua_ms: None,
                render: Sample {
                    prepare_us: Some(250.0),
                    gpu: Gpu::MeasuredUs(1_500.0),
                    ..Default::default()
                },
                resident: None,
                cpu: None,
            },
        ]);
        profiler
            .recorder
            .gpu_pending
            .push_back((20, Receipt::default()));
        let latest = profiler.inspect_frame();
        assert_eq!(latest["frame_count"], 2);
        assert_eq!(latest["frame"]["id"], "21");
        assert_eq!(latest["frame"]["selection"], "latest");
        assert_eq!(latest["frame"]["gpu_scene_state"], "Measured");
        assert_eq!(
            latest["frame"]["tracks"],
            json!([
                {"label":"CPU Work","unit":"ms","value":4.0},
                {"label":"Renderer Prepare","unit":"ms","value":0.25},
                {"label":"Present Interval","unit":"ms","value":null},
                {"label":"GPU Scene","unit":"ms","value":1.5},
                {"label":"Process Resident","unit":"MiB","value":null},
                {"label":"Tracked Assets","unit":"MiB","value":null}
            ])
        );

        profiler.recorder.selected = Some(20);
        let selected = profiler.inspect_frame();
        assert_eq!(selected["frame"]["id"], "20");
        assert_eq!(selected["frame"]["selection"], "pinned");
        assert_eq!(selected["frame"]["gpu_scene_state"], "Pending");
        assert_eq!(selected["frame"]["tracks"][3]["value"], Value::Null);
        assert_eq!(selected["frame"]["resident_sample_age_ms"], 32);
        assert_eq!(selected["frame"]["gpu_passes"], json!([]));
        assert!(selected["frame"].get("ticks").is_none());
        assert_eq!(profiler.inspect_frame(), selected);
        assert_eq!(profiler.recorder.selected, Some(20));
        assert!(profiler.recorder.recording());
        assert_eq!(profiler.recorder.gpu_pending[0].0, 20);
        profiler.set_recording(false);
        let paused = profiler.inspect_frame();
        assert_eq!(paused["recording"], false);
        assert_eq!(paused["frame"]["id"], "20");
        assert_eq!(paused["frame"]["gpu_scene_state"], "Unresolved at Pause");
    }

    /// A Play profile of tick 8 with an Input and a Physics span and one
    /// script's on_update.
    fn play_profile(epoch: u64) -> Arc<PlayProfile> {
        use rot_behavior::{script_profile, system_profile};
        let span = |system, start, duration| system_profile::Span {
            system,
            start: Duration::from_micros(start),
            duration: Duration::from_micros(duration),
        };
        Arc::new(PlayProfile {
            epoch,
            key: Default::default(),
            visit: None,
            scene_id: Some("scene".into()),
            tick: 8,
            previous_tick: 7,
            revision: 8,
            operation: crate::behavior_worker::ProfileOperation::Step,
            aborted: false,
            report: script_profile::Report {
                totals: script_profile::Totals {
                    time: Duration::from_micros(300),
                    calls: 1,
                    failed: 0,
                },
                rows: vec![script_profile::Row {
                    source_id: "Assets/door.lua".into(),
                    origin: None,
                    source_hash: None,
                    line: None,
                    callback: script_profile::Callback::Update,
                    event: None,
                    totals: script_profile::Totals {
                        time: Duration::from_micros(300),
                        calls: 1,
                        failed: 0,
                    },
                    owners: Vec::new(),
                    other_owners: Default::default(),
                }],
                ticks: vec![system_profile::Tick {
                    total: Duration::from_micros(1500),
                    spans: vec![
                        span(system_profile::System::Input, 0, 50),
                        span(system_profile::System::Scripts, 100, 400),
                        span(system_profile::System::Physics, 600, 700),
                    ],
                }],
                ..Default::default()
            },
        })
    }

    /// The drawn text of one pass of the Profiler pane, 900 by 360.
    fn pane_texts(ctx: &egui::Context, profiler: &mut Profiler) -> Vec<String> {
        let mut texts = Vec::new();
        for _ in 0..3 {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 360.0),
                    )),
                    ..Default::default()
                },
                |ui| profiler.ui(ui),
            );
            output.textures_delta.clear();
            texts = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
        }
        texts
    }

    #[test]
    fn systems_tab_shows_the_play_ticks_systems_and_callbacks() {
        let mut profiler = Profiler::default();
        profiler.set_recording(true);
        profiler.begin_frame(5, Some(0.004));
        let profile = play_profile(profiler.script_epoch());
        // The Scripts tab's name for the row's source, a project path.
        let labels = ["Scripts/Door.lua".to_owned()];
        profiler.note_play_profile(&profile, &labels);
        profiler.begin_frame(6, Some(0.004));
        // The next frame shows the same tick and shares its detail.
        profiler.note_play_profile(&profile, &labels);
        profiler.begin_frame(7, Some(0.004));
        profiler.set_recording(false);
        let [first, second] = [&profiler.frames[0], &profiler.frames[1]];
        let cpu = first.cpu.as_ref().expect("the tick's systems");
        assert!(Arc::ptr_eq(cpu, second.cpu.as_ref().unwrap()));
        assert_eq!(cpu.ticks[0].number, Some(8));
        assert_eq!(cpu.scripts[0].script, "Scripts/Door.lua");

        profiler.selected = Some(5);
        let inspected = profiler.inspect_frame();
        let ticks = &inspected["frame"]["ticks"];
        assert_eq!(ticks[0]["tick"], "8");
        assert_eq!(ticks[0]["systems"][2]["system"], "Physics");
        assert_eq!(ticks[0]["systems"][2]["us"], 700.0);
        assert_eq!(inspected["frame"]["scripts"][0]["callback"], "on_update");

        profiler.tab = Tab::Systems;
        let ctx = egui::Context::default();
        let texts = pane_texts(&ctx, &mut profiler);
        for text in [
            "Systems",
            "Tick 8  1.500 ms",
            "Input",
            "Scripts  0.400 ms",
            "Physics",
            "Other Tick Work",
            "Render Prepare",
            "Other CPU Work",
        ] {
            assert!(texts.iter().any(|t| t == text), "{text}: {texts:?}");
        }
        // The bar names the wide spans.
        assert_eq!(texts.iter().filter(|t| *t == "Physics").count(), 2);
    }

    /// One pass of the pane with `events`, returning each drawn text and
    /// where it is.
    fn memory_pass(
        ctx: &egui::Context,
        profiler: &mut Profiler,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Pos2)> {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 360.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                profiler.ui(ui);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    text.visual_bounding_rect().center(),
                )),
                _ => None,
            })
            .collect()
    }

    /// Click the first drawn text equal to `label`.
    fn click_text(ctx: &egui::Context, profiler: &mut Profiler, label: &str) {
        let texts = memory_pass(ctx, profiler, vec![]);
        let texts = memory_pass(ctx, profiler, vec![]).into_iter().chain(texts);
        let pos = texts
            .into_iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("no {label}"))
            .1;
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        memory_pass(
            ctx,
            profiler,
            vec![egui::Event::PointerMoved(pos), button(true)],
        );
        memory_pass(ctx, profiler, vec![button(false)]);
    }

    /// What the workspace does for Take Snapshot: the renderer's rows and
    /// sounds at once, then Play's Lua heap.
    fn take_memory(profiler: &mut Profiler, textures: &[(&str, u64)], lua: u64) {
        use rot_render::profiler::memory::{MemoryKind, MemoryRow, RendererMemory};
        assert!(std::mem::take(&mut profiler.memory.take_requested));
        let rows: Vec<_> = textures
            .iter()
            .map(|(id, bytes)| MemoryRow::asset(MemoryKind::Texture, id, *bytes))
            .collect();
        profiler.memory.pending = Some(memory::Pending {
            request: Some(1),
            started: Instant::now(),
            resident: Some(512 << 20),
            renderer: Some(RendererMemory {
                tracked_assets: rows.iter().map(|row| row.bytes).sum(),
                rows,
            }),
            rows: vec![MemoryRow::asset(MemoryKind::Sound, "beep", 1 << 20)],
        });
        profiler.memory.finish(
            Some(vec![MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", lua)]),
            |id| (id == "wood").then(|| "Assets/wood.png".to_owned()),
        );
    }

    #[test]
    fn memory_tab_takes_filters_selects_and_compares() {
        let mut profiler = Profiler::default();
        let ctx = egui::Context::default();
        let has = |texts: &[(String, egui::Pos2)], text: &str| texts.iter().any(|t| t.0 == text);
        // The tab works with no recorded frames.
        click_text(&ctx, &mut profiler, "Memory");
        assert_eq!(profiler.tab, Tab::Memory);
        let texts = memory_pass(&ctx, &mut profiler, vec![]);
        assert!(has(&texts, "No Snapshot Taken"), "{texts:?}");

        // Take.
        click_text(&ctx, &mut profiler, "Take Snapshot");
        take_memory(
            &mut profiler,
            &[("wood", 4 << 20), ("brick", 1 << 20)],
            3 << 20,
        );
        let texts = memory_pass(&ctx, &mut profiler, vec![]);
        for text in [
            "Assets/wood.png",
            "brick",
            "Lua heap",
            "Other process memory",
            "4.00 MiB",
            "Texture 5.00 MiB",
            "Tracked Assets 5.00 MiB",
            "Sound 1.00 MiB",
            "Other 508.00 MiB",
        ] {
            assert!(has(&texts, text), "{text}: {texts:?}");
        }
        // Largest first: Other, then the wood texture.
        let order: Vec<_> = texts
            .iter()
            .filter(|(text, _)| {
                ["Other process memory", "Assets/wood.png", "brick"].contains(&text.as_str())
            })
            .map(|(text, pos)| (pos.y, text.clone()))
            .collect();
        assert!(
            order.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "{order:?}"
        );
        assert_eq!(order[0].1, "Other process memory");

        // Filter by typing.
        click_text(&ctx, &mut profiler, "Filter Rows");
        memory_pass(&ctx, &mut profiler, vec![egui::Event::Text("BRI".into())]);
        let texts = memory_pass(&ctx, &mut profiler, vec![]);
        assert_eq!(profiler.memory.filter, "BRI");
        assert!(
            has(&texts, "brick") && !has(&texts, "Assets/wood.png"),
            "{texts:?}"
        );
        profiler.memory.filter.clear();

        // Select an asset row: Assets is asked to show it by its ID.
        click_text(&ctx, &mut profiler, "Assets/wood.png");
        assert_eq!(profiler.memory.reveal.as_deref(), Some("wood"));
        profiler.memory.reveal = None;
        click_text(&ctx, &mut profiler, "Lua heap");
        assert!(profiler.memory.reveal.is_none(), "not an asset");

        // Compare: a texture loaded between two snapshots leads.
        click_text(&ctx, &mut profiler, "Take Snapshot");
        take_memory(
            &mut profiler,
            &[("wood", 4 << 20), ("brick", 1 << 20), ("stone", 2 << 20)],
            5 << 20,
        );
        click_text(&ctx, &mut profiler, "Compare");
        assert!(profiler.memory.comparing());
        let texts = memory_pass(&ctx, &mut profiler, vec![]);
        for text in [
            "Change",
            "Against",
            "Snapshot 1",
            "Snapshot 2",
            "New 2.00 MiB",
            "+2.00 MiB",
            "+0.00 MiB",
        ] {
            assert!(has(&texts, text), "{text}: {texts:?}");
        }
        let y = |name: &str| texts.iter().find(|t| t.0 == name).unwrap().1.y;
        assert!(
            y("stone") < y("Lua heap"),
            "new 2 MiB before grown 2 MiB by kind"
        );
        assert!(
            y("Lua heap") < y("Assets/wood.png"),
            "growth before no change"
        );

        // The latest snapshot for agents: totals by kind, and rows on request.
        let inspected = profiler.inspect(3);
        assert_eq!(inspected["memory"]["label"], "Snapshot 2");
        assert_eq!(inspected["memory"]["tracked_asset_bytes"], 7 << 20);
        assert_eq!(inspected["memory"]["rows"].as_array().unwrap().len(), 3);
        // Other, the 5 MiB Lua heap, then the 4 MiB texture.
        assert_eq!(inspected["memory"]["rows"][2]["asset_id"], "wood");
        assert!(inspected["memory"]["totals"]
            .as_array()
            .unwrap()
            .contains(&json!({"kind":"lua_heap","bytes":5 << 20})));
        assert_eq!(profiler.inspect_frame()["memory"]["rows"], json!([]));
    }

    #[test]
    fn memory_tab_opens_a_snapshot_a_development_build_saved() {
        use rot_app::memory_snapshot::{MemoryKind, MemoryRow, MemorySnapshot};
        let folder = tempfile::tempdir().unwrap();
        let rows = vec![MemoryRow::named(MemoryKind::LuaHeap, "Lua heap", 3 << 20)];
        let saved = MemorySnapshot::new("Yard", Some(64 << 20), None, rows);
        let path = rot_app::memory_snapshot::save(folder.path(), &saved).unwrap();
        let mut profiler = Profiler::default();
        profiler.open_snapshot(&folder.path().join("missing.json"));
        assert!(profiler
            .memory
            .error
            .as_deref()
            .unwrap()
            .starts_with("Couldn't open"));
        profiler.open_snapshot(&path);
        assert_eq!(profiler.tab, Tab::Memory);
        assert!(profiler.memory.error.is_none());
        let ctx = egui::Context::default();
        let texts = memory_pass(&ctx, &mut profiler, vec![]);
        let shown = |text: &str| texts.iter().any(|t| t.0.contains(text));
        assert!(shown("Yard"), "{texts:?}");
        assert!(shown("Lua heap") && shown("3.00 MiB"), "{texts:?}");
        assert_eq!(profiler.inspect_frame()["memory"]["source"], "Yard");
    }

    #[test]
    fn editor_opens_a_capture_a_development_build_saved_read_only() {
        use rot_render::profiler::{GpuPass, PassTimes};
        let mut passes = PassTimes::default();
        passes.push(GpuPass::Shadows, 300.0);
        passes.push(GpuPass::Scene, 900.0);
        passes.span_us = Some(1250.0);
        let frame = |id: u64| Frame {
            id,
            cpu_ms: Some(3.0),
            present_ms: Some(16.6),
            lua_ms: Some(0.3),
            render: Sample {
                prepare_us: Some(800.0),
                gpu: Gpu::MeasuredUs(1200.0),
                passes,
                ..Default::default()
            },
            resident: None,
            cpu: rot_app::profile_capture::cpu_frame([(Some(id), &play_profile(1).report)])
                .map(Arc::new),
        };
        let folder = tempfile::tempdir().unwrap();
        // The same writer a Development Build's Save Capture uses.
        let path = rot_app::profile_capture::save(
            folder.path(),
            &rot_app::profile_capture::Capture {
                game: "Sample Game".into(),
                adapter: Some("Test Adapter".into()),
                frames: (40..44).map(frame).collect(),
            },
        )
        .unwrap();

        let mut profiler = Profiler::default();
        profiler.set_recording(true);
        profiler.tab = Tab::Scripts;
        profiler.open_capture(&path);
        assert!(profiler.open_error.is_none());
        assert_eq!(profiler.tab, Tab::Overview);
        let ctx = egui::Context::default();
        let texts = pane_texts(&ctx, &mut profiler);
        let has = |texts: &[String], text: &str| texts.iter().any(|t| t == text);
        let title = format!(
            "{} · Sample Game · Test Adapter",
            path.file_name().unwrap().to_string_lossy()
        );
        for text in [
            "Close Capture",
            "Frame 43",
            "Lua (ms)  0.30",
            "GPU Passes",
            title.as_str(),
        ] {
            assert!(has(&texts, text), "{text}: {texts:?}");
        }
        // Read-only: no recording controls and no Scripts tab over it.
        for text in ["Pause", "Record", "Open Capture…", "Scripts"] {
            assert!(!has(&texts, text), "{text}: {texts:?}");
        }
        // The editor keeps recording its own frames beneath.
        assert!(profiler.recorder.recording());
        let inspected = profiler.inspect_frame();
        assert_eq!(inspected["open_capture"]["frame_count"], 4);

        profiler.tab = Tab::Systems;
        let texts = pane_texts(&ctx, &mut profiler);
        for text in ["Tick 43  1.500 ms", "Physics", "Render Prepare"] {
            assert!(has(&texts, text), "{text}: {texts:?}");
        }
        profiler.tab = Tab::GpuPasses;
        let texts = pane_texts(&ctx, &mut profiler);
        for text in [
            "Shadows",
            "0.300 ms",
            "Scene Color",
            "0.900 ms",
            "Composite and UI",
        ] {
            assert!(has(&texts, text), "{text}: {texts:?}");
        }

        profiler.opened = None;
        let texts = pane_texts(&ctx, &mut profiler);
        assert!(
            has(&texts, "Open Capture…") && has(&texts, "Pause"),
            "{texts:?}"
        );

        std::fs::write(folder.path().join("broken.json"), "{}").unwrap();
        profiler.open_capture(&folder.path().join("broken.json"));
        assert!(profiler.opened.is_none());
        assert_eq!(
            profiler.open_error.as_deref(),
            Some("Couldn't open the capture. not a Rot Profiler capture.")
        );
    }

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
        assert!(profiler.gpu_pending.is_empty());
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
                passes: Default::default(),
            },
            lua_ms: None,
            resident: Some((140_000_000 + id % 60 * 100_000, Duration::ZERO)),
            cpu: None,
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
        let script = &profiler.script_frames[profiler.selection()];
        assert_eq!(script.id, 5);
        assert!(Arc::ptr_eq(
            &script.extra.as_ref().unwrap().profile,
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
