//! Capture the native root frames the editor already draws.
//!
//! The frame ring and its chart are `rot_render::profiler::Recorder`. The
//! editor keeps its Lua callback detail beside it, one entry per frame.

mod scripts;
pub(super) use scripts::Action as ScriptAction;

use crate::behavior_worker::{Frame as PlayFrame, PlayProfile};
use crate::strings::Text;
use eframe::egui;
#[cfg(test)]
use rot_render::profiler::{asset_breakdown, AssetBytes, Frame, Gpu, Sample, CAPACITY};
use rot_render::profiler::{Pending, Receipt, Recorder, EDITOR_TRACKS};
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};
use std::collections::VecDeque;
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

#[derive(Default)]
pub(super) struct Profiler {
    recorder: Recorder,
    script_epoch: u64,
    scripts_open: bool,
    scripts: scripts::View,
    script_bytes: usize,
    /// Lua detail for each recorded frame, in the same order as the recorder's.
    script_frames: VecDeque<ScriptFrame>,
    script_pending: Option<ScriptPending>,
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
    pub(super) fn inspect_frame(&self) -> Value {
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
            json!({
                "id":frame.id.to_string(), "selection":selection, "tracks":tracks,
                "gpu_scene_state":recorder.gpu_state_label(frame),
                "resident_sample_age_ms":frame.resident.map(|(_, age)| age.as_millis())
            })
        });
        json!({"recording":recorder.recording(), "frame_count":recorder.frames.len(), "frame":frame})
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
        pending.play = Some(scripts::Displayed::new(frame, capture));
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
        let frame_label = ui
            .horizontal(|ui| {
                let recording = self.recorder.recording();
                let (button, tip) = if recording {
                    ("Pause", "Freeze the capture")
                } else {
                    ("Record", "Record new editor frames")
                };
                if ui.button(button).on_hover_text(tip).clicked() {
                    self.set_recording(!recording);
                }
                ui.selectable_value(&mut self.scripts_open, false, Text::ProfileOverview.plain());
                ui.selectable_value(&mut self.scripts_open, true, Text::ProfileScripts.plain());
                let frames = &self.recorder.frames;
                if self.scripts_open && !frames.is_empty() {
                    let mut index = self.recorder.selection();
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
                        self.recorder.selected = Some(frames[index].id);
                    }
                    if ui.button(Text::ProfileFollowLatest.plain()).clicked() {
                        self.recorder.selected = None;
                    }
                }
                ui.allocate_space(egui::vec2(
                    134.0,
                    ui.text_style_height(&egui::TextStyle::Body),
                ))
                .1
            })
            .inner;
        if self.recorder.frames.is_empty() {
            ui.label(if self.recorder.recording() {
                "Waiting for frames"
            } else {
                "No Frames Recorded"
            });
            return None;
        }
        let action = if self.scripts_open {
            let index = self.recorder.selection();
            let frame = &self.script_frames[index];
            debug_assert_eq!(frame.id, self.recorder.frames[index].id);
            self.scripts.show(ui, frame, scene)
        } else {
            egui::ScrollArea::vertical().show(ui, |ui| self.recorder.chart(ui, &EDITOR_TRACKS));
            None
        };
        self.scripts.source_window(ui.ctx());
        ui.put(
            frame_label,
            egui::Label::new(format!(
                "Frame {}",
                self.recorder.frames[self.recorder.selection()].id
            )),
        );
        action
    }
}

#[cfg(target_os = "linux")]
fn resident_bytes() -> Option<u64> {
    rot_render::profiler::resident_bytes()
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
