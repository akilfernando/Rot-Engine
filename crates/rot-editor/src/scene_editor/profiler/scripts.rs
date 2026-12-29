use crate::{
    behavior_worker::{Frame as PlayFrame, PlayProfile, ProfileOperation, RunKey},
    scene_editor::script_assets::ProjectSource,
    strings::Text,
};
use eframe::egui;
use rot_behavior::script_profile::{MarkerRow, Owner, Report, Row};
use rot_scene::component_scene::{Component, ComponentScene};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Source {
    pub label: String,
    pub project: Option<ProjectSource>,
    pub id: String,
    pub hash: Option<String>,
    pub line: Option<u32>,
}

pub(super) struct Capture {
    pub profile: Arc<PlayProfile>,
    pub sources: Vec<Source>,
    pub bytes: usize,
}

impl Capture {
    pub fn new(profile: Arc<PlayProfile>, find: impl Fn(&str) -> Option<ProjectSource>) -> Self {
        let sources: Vec<_> = profile
            .report
            .rows
            .iter()
            .map(|row| {
                let path = row
                    .origin
                    .as_deref()
                    .and_then(|origin| origin.strip_prefix('@'));
                let key = path.map_or(row.source_id.as_str(), |path| {
                    path.strip_prefix("rot/").unwrap_or(path)
                });
                let project = find(key).filter(|source| {
                    row.source_hash
                        .as_deref()
                        .is_some_and(|hash| hash == source.accepted_hash)
                });
                let label = project
                    .as_ref()
                    .map_or_else(|| key.to_owned(), |source| source.source.clone());
                Source {
                    label,
                    project,
                    id: row.source_id.clone(),
                    hash: row.source_hash.clone(),
                    line: row.line,
                }
            })
            .collect();
        let bytes = std::mem::size_of::<Self>()
            + std::mem::size_of::<PlayProfile>()
            + profile
                .report
                .rows
                .iter()
                .zip(&sources)
                .map(|(row, source)| {
                    std::mem::size_of::<Row>()
                        + std::mem::size_of::<Source>()
                        + row.source_id.len()
                        + row.origin.as_ref().map_or(0, String::len)
                        + row.source_hash.as_ref().map_or(0, String::len)
                        + row.event.as_ref().map_or(0, String::len)
                        + source.label.len()
                        + source.id.len()
                        + source.hash.as_ref().map_or(0, String::len)
                        + source.project.as_ref().map_or(0, |project| {
                            project.asset_id.len()
                                + project.source.len()
                                + project.accepted_hash.len()
                        })
                        + row
                            .owners
                            .iter()
                            .map(|owner| {
                                std::mem::size_of_val(owner)
                                    + owner.owner.binding_id.len()
                                    + owner.owner.object_id.as_ref().map_or(0, String::len)
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
            + profile
                .report
                .markers
                .iter()
                .map(|marker| {
                    std::mem::size_of::<MarkerRow>()
                        + marker.source_id.len()
                        + marker.origin.as_ref().map_or(0, String::len)
                        + marker.event.as_ref().map_or(0, String::len)
                        + marker.name.len()
                })
                .sum::<usize>();
        Self {
            profile,
            sources,
            bytes,
        }
    }
}

pub(super) struct Displayed {
    key: RunKey,
    visit: Option<u64>,
    tick: u64,
    revision: u64,
    capture: Option<Arc<Capture>>,
}

impl Displayed {
    pub fn new(frame: &PlayFrame, capture: Option<Arc<Capture>>) -> Self {
        Self {
            key: frame.key,
            visit: frame.visit_number(),
            tick: frame.tick,
            revision: frame.commit_revision,
            capture,
        }
    }

    pub fn capture_bytes(&self) -> usize {
        self.capture.as_ref().map_or(0, |capture| capture.bytes)
    }

    pub fn evict_capture(&mut self) {
        self.capture = None;
    }

    pub fn capture_for(&self, profile: &Arc<PlayProfile>) -> Option<Arc<Capture>> {
        self.capture
            .as_ref()
            .filter(|capture| Arc::ptr_eq(&capture.profile, profile))
            .cloned()
    }

    pub fn gap_after(&self, previous: &Self) -> u64 {
        if (self.key, self.visit) == (previous.key, previous.visit) {
            self.tick.saturating_sub(previous.tick).saturating_sub(1)
        } else {
            0
        }
    }

    pub fn same(&self, other: &Self) -> bool {
        (self.key, self.visit, self.tick, self.revision)
            == (other.key, other.visit, other.tick, other.revision)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Script,
    Callback,
    #[default]
    Time,
    Calls,
}

#[derive(Default)]
pub(super) struct View {
    sort: Sort,
    invert: bool,
    selected: usize,
    owner: usize,
    preview: Option<Preview>,
}

struct Preview {
    label: String,
    initial_line: Option<usize>,
    text: Arc<str>,
    offsets: Vec<u32>,
}

pub(in crate::scene_editor) enum Action {
    Source {
        label: String,
        id: String,
        hash: Option<String>,
        project: Option<ProjectSource>,
        line: Option<u32>,
    },
    Owner(String),
}

impl Source {
    fn action(&self) -> Action {
        Action::Source {
            label: self.label.clone(),
            id: self.id.clone(),
            hash: self.hash.clone(),
            project: self.project.clone(),
            line: self.line,
        }
    }
}

fn callback(row: &Row) -> String {
    if let Some(event) = &row.event {
        format!("{} ({event})", row.callback.name())
    } else {
        row.callback.name().to_owned()
    }
}

/// The `host.profile` markers `row`'s callback ran, each under the marker
/// it ran inside: name, longest call, whole time and calls.
fn marker_rows(ui: &mut egui::Ui, report: &Report, row: &Row, widths: &[f32; 4], height: f32) {
    let ours = |marker: &MarkerRow| {
        marker.source_id == row.source_id
            && marker.callback == row.callback
            && marker.event == row.event
    };
    for marker in report.markers.iter().filter(|marker| ours(marker)) {
        let mut depth = 1;
        let mut parent = marker.parent;
        while let Some(index) = parent {
            depth += 1;
            parent = report.markers.get(index).and_then(|m| m.parent);
        }
        let ms = |time: std::time::Duration| format!("{:.3}", time.as_secs_f64() * 1000.0);
        let tip = format!(
            "{} · {}: {} ms · {} ms",
            Text::ProfileMarkerTip.plain(),
            marker.name,
            ms(marker.totals.time),
            ms(marker.worst)
        );
        ui.horizontal(|ui| {
            let indent = 14.0 * depth as f32;
            ui.add_space(indent);
            // Left-aligned, so the indent shows the nesting.
            ui.allocate_ui_with_layout(
                egui::vec2(
                    (widths[0] - indent - ui.spacing().item_spacing.x).max(0.0),
                    height,
                ),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&marker.name).weak()).truncate())
                        .on_hover_text(&tip);
                },
            );
            let tokens = [
                format!(
                    "{} {} ms",
                    Text::ProfileMarkerLongest.plain(),
                    ms(marker.worst)
                ),
                ms(marker.totals.time),
                marker.totals.calls.to_string(),
            ];
            for (width, text) in widths[1..].iter().zip(tokens) {
                ui.add_sized(
                    [*width, height],
                    egui::Label::new(egui::RichText::new(text).weak()).truncate(),
                )
                .on_hover_text(&tip);
            }
        });
    }
}

fn call_label(count: u64) -> &'static str {
    if count == 1 {
        Text::ProfileCall.plain()
    } else {
        Text::ProfileCalls.plain()
    }
}

fn owner_name<'a>(
    scene: &'a ComponentScene,
    profile: &PlayProfile,
    owner: &'a Owner,
) -> (&'a str, bool) {
    let Some(id) = owner.object_id.as_deref() else {
        return (owner.binding_id.as_str(), false);
    };
    if profile.scene_id.as_deref() == Some(scene.id.as_str()) && profile.visit.is_none() {
        if let Some(object) = scene.objects.iter().find(|object| {
            object.id == id
                && object.components.iter().any(|component| {
                    component.id == owner.binding_id
                        && matches!(&component.kind, Component::Script { .. })
                })
        }) {
            return (object.name.as_str(), true);
        }
    }
    (id, false)
}

impl View {
    pub fn preview_source(&mut self, label: String, line: Option<u32>, text: Arc<str>) {
        let mut offsets = vec![0];
        offsets.extend(
            text.match_indices('\n')
                .map(|(index, _)| (index + 1) as u32),
        );
        offsets.push(text.len() as u32);
        self.preview = Some(Preview {
            label,
            initial_line: line.map(|line| line.saturating_sub(1) as usize),
            text,
            offsets,
        });
    }

    pub fn source_window(&mut self, ctx: &egui::Context) {
        let Some(source) = &mut self.preview else {
            return;
        };
        let mut open = true;
        egui::Window::new(&source.label)
            .id(egui::Id::unique("profiler_captured_source"))
            .open(&mut open)
            .default_size([620.0, 420.0])
            .show(ctx, |ui| {
                let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
                let mut scroll = egui::ScrollArea::both();
                if let Some(line) = source.initial_line.take() {
                    let line = line.min(source.offsets.len().saturating_sub(2));
                    let y = line as f32 * (row_height + ui.spacing().item_spacing.y);
                    scroll = scroll.vertical_scroll_offset((y - 100.0).max(0.0));
                }
                scroll.show_rows(ui, row_height, source.offsets.len() - 1, |ui, visible| {
                    for index in visible {
                        let start = source.offsets[index] as usize;
                        let end = source.offsets[index + 1] as usize;
                        let line = source.text[start..end].trim_end_matches(['\n', '\r']);
                        // Keep a generated single-line source cheap to lay out.
                        let display = if line.len() > 4096 {
                            format!("{}…", &line[..line.floor_char_boundary(4096)])
                        } else {
                            line.to_owned()
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("{:4}  {display}", index + 1))
                                    .monospace(),
                            )
                            .extend(),
                        );
                    }
                });
            });
        if !open {
            self.preview = None;
        }
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        frame: &super::ScriptFrame,
        scene: Option<&ComponentScene>,
    ) -> Option<Action> {
        let displayed = frame.play.as_ref();
        let extra = frame.extra.as_ref();
        let mut action = None;
        // A tick that ran no Lua still carries its systems; it has no rows here.
        let sample = extra.or_else(|| {
            displayed
                .and_then(|view| view.capture.as_ref())
                .filter(|capture| capture.profile.report.totals.calls != 0)
        });
        let status = if frame.script_evicted {
            Text::ProfileDetailEvicted.plain().to_owned()
        } else if let Some(sample) = extra {
            if sample.profile.operation == ProfileOperation::Stop && !sample.profile.aborted {
                format!(
                    "{} · {} {}",
                    Text::ProfileStop.plain(),
                    Text::ProfilePlayTick.plain(),
                    sample.profile.tick
                )
            } else if sample.profile.operation == ProfileOperation::Step {
                format!(
                    "{} {} · {} {}",
                    Text::ProfileAbortedTick.plain(),
                    sample.profile.tick,
                    Text::ProfileLastAccepted.plain(),
                    sample.profile.previous_tick
                )
            } else {
                format!(
                    "{} · {} {}",
                    Text::ProfileAbortedOperation.plain(),
                    Text::ProfilePlayTick.plain(),
                    sample.profile.tick
                )
            }
        } else if let Some(view) = displayed {
            let annotation = if frame.reused_play {
                Text::ProfileReusedTick.plain()
            } else if sample.is_none() {
                Text::ProfileNoCallbacks.plain()
            } else {
                match sample.map(|report| report.profile.operation) {
                    Some(ProfileOperation::Startup) => Text::ProfileStartup.plain(),
                    Some(ProfileOperation::Ui) => Text::ProfileUiDispatch.plain(),
                    Some(ProfileOperation::Command) => Text::ProfileCommand.plain(),
                    Some(ProfileOperation::Reload) => Text::ProfileReload.plain(),
                    _ => "",
                }
            };
            let tick = format!("{} {}", Text::ProfilePlayTick.plain(), view.tick);
            if annotation.is_empty() {
                tick
            } else {
                format!("{tick} · {annotation}")
            }
        } else {
            Text::ProfileNoPlayFrame.plain().to_owned()
        };
        ui.horizontal(|ui| {
            ui.weak(status);
            if frame.skipped_ticks > 0 {
                ui.weak(format!(
                    "{} {}",
                    Text::ProfileFrameGap.plain(),
                    frame.skipped_ticks
                ));
            }
        });
        let sample = sample?;
        let profile = &sample.profile;
        let rows = &profile.report.rows;
        let mut sorted: Vec<_> = (0..rows.len()).collect();
        let names: Vec<_> = rows.iter().map(callback).collect();
        ui.columns(2, |columns| {
            let list = &mut columns[0];
            list.spacing_mut().item_spacing.y = 2.0;
            let width = (list.available_width() - 32.0).max(0.0);
            let widths = [width * 0.42, width * 0.28, width * 0.19, width * 0.11];
            const ROW_HEIGHT: f32 = 22.0;
            list.horizontal(|ui| {
                for (width, (key, title, tip)) in widths.into_iter().zip([
                    (Sort::Script, Text::ProfileScript, Text::ProfileSortScript),
                    (
                        Sort::Callback,
                        Text::ProfileCallback,
                        Text::ProfileSortCallback,
                    ),
                    (Sort::Time, Text::ProfileSelfTime, Text::ProfileSortTime),
                    (Sort::Calls, Text::ProfileCalls, Text::ProfileSortCalls),
                ]) {
                    if ui
                        .add_sized(
                            [width, ROW_HEIGHT],
                            egui::Button::selectable(self.sort == key, title.plain()).truncate(),
                        )
                        .on_hover_text(tip.plain())
                        .clicked()
                    {
                        if self.sort == key {
                            self.invert = !self.invert;
                        } else {
                            self.sort = key;
                            self.invert = false;
                        }
                        self.selected = 0;
                        self.owner = 0;
                    }
                }
            });
            sorted.sort_unstable_by(|&a, &b| {
                let left = &rows[a];
                let right = &rows[b];
                let order = match self.sort {
                    Sort::Script => sample.sources[a].label.cmp(&sample.sources[b].label),
                    Sort::Callback => names[a].cmp(&names[b]),
                    Sort::Time => right.totals.time.cmp(&left.totals.time),
                    Sort::Calls => right.totals.calls.cmp(&left.totals.calls),
                };
                (if self.invert { order.reverse() } else { order }).then_with(|| a.cmp(&b))
            });
            egui::ScrollArea::vertical()
                .id_salt("profile-script-list")
                .show(list, |ui| {
                    for (rank, &index) in sorted.iter().enumerate() {
                        let row = &rows[index];
                        let label = &sample.sources[index].label;
                        ui.horizontal(|ui| {
                            if ui
                                .add_sized(
                                    [widths[0], ROW_HEIGHT],
                                    egui::Button::selectable(self.selected == rank, label)
                                        .truncate(),
                                )
                                .on_hover_text(label)
                                .clicked()
                            {
                                self.selected = rank;
                                self.owner = 0;
                            }
                            let tokens = [
                                names[index].clone(),
                                format!("{:.3}", row.totals.time.as_secs_f64() * 1000.0),
                                row.totals.calls.to_string(),
                            ];
                            for (width, text) in widths[1..].iter().zip(tokens) {
                                ui.add_sized(
                                    [*width, ROW_HEIGHT],
                                    egui::Label::new(&text).truncate(),
                                )
                                .on_hover_text(text);
                            }
                        });
                        marker_rows(ui, &profile.report, row, &widths, ROW_HEIGHT);
                    }
                    if profile.report.other.calls != 0 {
                        ui.weak(format!(
                            "{} · {:.3} ms · {} {}",
                            Text::ProfileOther.plain(),
                            profile.report.other.time.as_secs_f64() * 1000.0,
                            profile.report.other.calls,
                            call_label(profile.report.other.calls)
                        ));
                    }
                    if profile.report.detail_limited {
                        ui.weak(Text::ProfileDetailLimited.plain());
                    }
                });

            let detail = &mut columns[1];
            let Some(&index) = sorted.get(self.selected).or_else(|| sorted.first()) else {
                return;
            };
            let row = &rows[index];
            let source = &sample.sources[index];
            let owner = row.owners.get(self.owner).or_else(|| row.owners.first());
            let current_owner =
                owner.and_then(|entry| scene.map(|scene| owner_name(scene, profile, &entry.owner)));
            detail.horizontal(|ui| {
                if ui
                    .add_enabled(
                        source.project.is_some() || source.hash.is_some(),
                        egui::Button::new(Text::ProfileOpenSource.plain()),
                    )
                    .on_hover_text(Text::ProfileOpenSourceTip.plain())
                    .clicked()
                {
                    action = Some(source.action());
                }
                if ui
                    .add_enabled(
                        current_owner.is_some_and(|(_, valid)| valid),
                        egui::Button::new(Text::ProfileSelectOwner.plain()),
                    )
                    .on_hover_text(Text::ProfileSelectOwnerTip.plain())
                    .on_disabled_hover_text(Text::ProfileOwnerUnavailable.plain())
                    .clicked()
                {
                    action = owner
                        .and_then(|row| row.owner.object_id.clone())
                        .map(Action::Owner);
                }
            });
            egui::ScrollArea::vertical()
                .id_salt("profile-script-owners")
                .show(detail, |ui| {
                    for (index, entry) in row.owners.iter().enumerate() {
                        let (name, _) = scene.map_or(
                            (
                                entry
                                    .owner
                                    .object_id
                                    .as_deref()
                                    .unwrap_or(&entry.owner.binding_id),
                                false,
                            ),
                            |scene| owner_name(scene, profile, &entry.owner),
                        );
                        let label = format!(
                            "{name} · {:.3} ms · {} {}",
                            entry.totals.time.as_secs_f64() * 1000.0,
                            entry.totals.calls,
                            call_label(entry.totals.calls)
                        );
                        if ui
                            .selectable_label(index == self.owner, label)
                            .on_hover_text(
                                entry
                                    .owner
                                    .object_id
                                    .as_deref()
                                    .unwrap_or(&entry.owner.binding_id),
                            )
                            .clicked()
                        {
                            self.owner = index;
                        }
                    }
                    if row.other_owners.calls != 0 {
                        ui.weak(format!(
                            "{} · {:.3} ms · {} {}",
                            Text::ProfileOtherOwners.plain(),
                            row.other_owners.time.as_secs_f64() * 1000.0,
                            row.other_owners.calls,
                            call_label(row.other_owners.calls)
                        ));
                    }
                });
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_behavior::script_profile::{Callback, Totals};

    #[test]
    fn script_profile_top_row_fits_the_default_dock() {
        let mut view = View::default();
        let profile = Arc::new(PlayProfile {
            epoch: 1,
            key: Default::default(),
            visit: None,
            scene_id: None,
            tick: 8,
            previous_tick: 7,
            revision: 8,
            operation: ProfileOperation::Step,
            aborted: true,
            report: Report {
                rows: (0..8)
                    .map(|i| Row {
                        source_id: format!("Profile-Script-{i}"),
                        origin: None,
                        source_hash: None,
                        line: None,
                        callback: Callback::Update,
                        event: None,
                        totals: Totals {
                            time: std::time::Duration::from_millis(9 - i),
                            calls: 1,
                            failed: 0,
                        },
                        owners: Vec::new(),
                        other_owners: Totals::default(),
                    })
                    .collect(),
                ..Report::default()
            },
        });
        let frame = super::super::ScriptFrame {
            id: 14,
            play: None,
            extra: Some(Arc::new(Capture::new(profile, |_| None))),
            reused_play: false,
            skipped_ticks: 0,
            script_bytes: 0,
            script_evicted: false,
        };
        let ctx = egui::Context::default();
        let render = || {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1264.0, 102.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    view.show(ui, &frame, None);
                },
            )
        };
        let mut render = render;
        render().textures_delta.clear();
        let mut output = render();
        output.textures_delta.clear();
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text)
                if text.galley.text() == "Profile-Script-0"
                    && shape.clip_rect.contains_rect(text.visual_bounding_rect()))
        }));
    }

    #[test]
    fn marker_rows_show_under_the_callback_that_ran_them() {
        let totals = |ms: u64, calls| Totals {
            time: std::time::Duration::from_millis(ms),
            calls,
            failed: 0,
        };
        let row = |id: &str, ms| Row {
            source_id: id.into(),
            origin: None,
            source_hash: None,
            line: None,
            callback: Callback::Update,
            event: None,
            totals: totals(ms, 1),
            owners: Vec::new(),
            other_owners: Totals::default(),
        };
        let marker = |id: &str, name: &str, parent| MarkerRow {
            source_id: id.into(),
            origin: None,
            callback: Callback::Update,
            event: None,
            name: name.into(),
            parent,
            totals: totals(2, 3),
            worst: std::time::Duration::from_millis(1),
        };
        let profile = Arc::new(PlayProfile {
            epoch: 1,
            key: Default::default(),
            visit: None,
            scene_id: None,
            tick: 3,
            previous_tick: 2,
            revision: 3,
            operation: ProfileOperation::Stop,
            aborted: false,
            report: Report {
                rows: vec![row("Fast.lua", 1), row("Slow.lua", 9)],
                markers: vec![
                    marker("Slow.lua", "Load Chunks", None),
                    marker("Slow.lua", "Decode", Some(0)),
                    marker("Fast.lua", "Aim", None),
                ],
                ..Report::default()
            },
        });
        let frame = super::super::ScriptFrame {
            id: 3,
            play: None,
            extra: Some(Arc::new(Capture::new(profile, |_| None))),
            reused_play: false,
            skipped_ticks: 0,
            script_bytes: 0,
            script_evicted: false,
        };
        let mut view = View::default();
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for _ in 0..2 {
            texts.clear();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1264.0, 400.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    view.show(ui, &frame, None);
                },
            );
            output.textures_delta.clear();
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    texts.push((text.galley.text().to_owned(), text.pos));
                }
            }
        }
        let at = |label: &str| {
            texts
                .iter()
                .find(|(text, _)| text == label)
                .map(|(_, pos)| *pos)
                .unwrap_or_else(|| panic!("{label} is drawn: {texts:?}"))
        };
        let (slow, load, decode) = (at("Slow.lua"), at("Load Chunks"), at("Decode"));
        let (fast, aim) = (at("Fast.lua"), at("Aim"));
        // Each marker sits below its own callback's row, indented under it,
        // and a nested one further in.
        assert!(slow.y < load.y && load.y < decode.y && decode.y < fast.y && fast.y < aim.y);
        // Names start at their indent: nested further in, siblings level.
        assert!(load.x < decode.x && (load.x - aim.x).abs() < 0.5);
        assert!(texts.iter().any(|(text, _)| text == "3"), "calls");
        assert!(texts.iter().any(|(text, _)| text == "Longest 1.000 ms"));
    }
}
