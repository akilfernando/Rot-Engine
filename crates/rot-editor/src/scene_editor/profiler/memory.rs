//! The Profiler's Memory tab: snapshots taken on request, a table sorted by
//! size with a filter, totals by kind, and a comparison of two snapshots.
//!
//! The workspace gathers a snapshot: the renderer's rows and the editor's
//! sounds at once, then the Play worker's Lua heap and clips when it answers.

use crate::strings::Text;
use eframe::egui;
use rot_render::profiler::memory::{
    compare, format_bytes, format_change, MemoryChange, MemoryKind, MemoryRow, MemorySnapshot,
    RendererMemory,
};
use std::time::{Duration, Instant, SystemTime};

/// Snapshots kept; the oldest goes first.
const KEEP: usize = 8;
/// How long a snapshot waits for Play before it is shown without it.
pub(in crate::scene_editor) const PLAY_WAIT: Duration = Duration::from_secs(2);

pub(in crate::scene_editor) struct Taken {
    pub label: String,
    pub snapshot: MemorySnapshot,
    pub note: Option<&'static str>,
}

/// A snapshot waiting for the Play worker.
pub(in crate::scene_editor) struct Pending {
    pub request: Option<u64>,
    pub started: Instant,
    pub resident: Option<u64>,
    pub renderer: Option<RendererMemory>,
    pub rows: Vec<MemoryRow>,
}

#[derive(Default)]
pub(in crate::scene_editor) struct View {
    pub snapshots: Vec<Taken>,
    shown: usize,
    /// The earlier snapshot while comparing.
    against: Option<usize>,
    changes: Option<((usize, usize), Vec<MemoryChange>)>,
    pub filter: String,
    taken: u64,
    selected: Option<String>,
    pub pending: Option<Pending>,
    /// Set by the tab's buttons; the workspace acts on them.
    pub take_requested: bool,
    pub open_requested: bool,
    pub reveal: Option<String>,
    pub error: Option<String>,
}

fn row_key(kind: MemoryKind, name: &str, asset: Option<&str>) -> String {
    format!("{}:{}", kind.key(), asset.unwrap_or(name))
}

impl View {
    pub fn latest(&self) -> Option<&Taken> {
        self.snapshots.last()
    }

    /// Put the Play worker's rows in and show the snapshot. `name` gives an
    /// asset's name in Assets.
    pub fn finish(&mut self, play: Option<Vec<MemoryRow>>, name: impl Fn(&str) -> Option<String>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let note = (pending.request.is_some() && play.is_none())
            .then_some(Text::ProfileMemoryNoPlay.plain());
        let mut rows = pending.rows;
        rows.extend(play.unwrap_or_default());
        let mut snapshot = MemorySnapshot::new("Editor", pending.resident, pending.renderer, rows);
        for row in &mut snapshot.rows {
            if let Some(label) = row.asset.as_deref().and_then(&name) {
                row.name = label;
            }
        }
        snapshot.sort();
        self.taken += 1;
        let label = format!("{} {}", Text::ProfileSnapshot.plain(), self.taken);
        self.push(Taken {
            label,
            snapshot,
            note,
        });
    }

    pub fn push(&mut self, taken: Taken) {
        if self.snapshots.len() == KEEP {
            self.snapshots.remove(0);
            self.against = self.against.and_then(|index| index.checked_sub(1));
        }
        self.snapshots.push(taken);
        self.shown = self.snapshots.len() - 1;
        if self.against.is_some_and(|against| against >= self.shown) {
            self.against = self.shown.checked_sub(1);
        }
        self.changes = None;
    }

    pub fn set_compare(&mut self, on: bool) {
        self.against = if on { self.shown.checked_sub(1) } else { None }
            .or_else(|| (on && self.snapshots.len() > 1).then_some(0));
        if self.against == Some(self.shown) {
            self.against = None;
        }
        self.changes = None;
    }

    pub fn comparing(&self) -> bool {
        self.against.is_some()
    }

    fn changes(&mut self) -> Option<&[MemoryChange]> {
        let against = self.against?;
        let pair = (against, self.shown);
        if self.changes.as_ref().is_none_or(|(seen, _)| *seen != pair) {
            let changes = compare(
                &self.snapshots[against].snapshot,
                &self.snapshots[self.shown].snapshot,
            );
            self.changes = Some((pair, changes));
        }
        self.changes.as_ref().map(|(_, changes)| changes.as_slice())
    }

    fn matches(&self, kind: MemoryKind, name: &str, asset: Option<&str>) -> bool {
        let filter = self.filter.trim().to_lowercase();
        filter.is_empty()
            || name.to_lowercase().contains(&filter)
            || asset.is_some_and(|asset| asset.to_lowercase().contains(&filter))
            || kind.label().to_lowercase().contains(&filter)
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let taking = self.pending.is_some();
            let take = if taking {
                Text::ProfileTakingSnapshot
            } else {
                Text::ProfileTakeSnapshot
            };
            if ui
                .add_enabled(!taking, egui::Button::new(take.plain()))
                .on_hover_text(Text::ProfileTakeSnapshotTip.plain())
                .clicked()
            {
                self.take_requested = true;
            }
            if ui
                .button(Text::ProfileOpenSnapshot.plain())
                .on_hover_text(Text::ProfileOpenSnapshotTip.plain())
                .clicked()
            {
                self.open_requested = true;
            }
            if self.snapshots.is_empty() {
                return;
            }
            let mut shown = self.shown;
            snapshot_combo(
                ui,
                "profiler-memory-shown",
                Text::ProfileSnapshot,
                Text::ProfileSnapshotTip,
                &self.snapshots,
                &mut shown,
            );
            if shown != self.shown {
                self.shown = shown;
                if self.against == Some(shown) {
                    self.against = None;
                }
                self.changes = None;
            }
            let mut comparing = self.comparing();
            if ui
                .add_enabled(
                    self.snapshots.len() > 1,
                    egui::Button::selectable(comparing, Text::ProfileCompare.plain()),
                )
                .on_hover_text(Text::ProfileCompareTip.plain())
                .clicked()
            {
                comparing = !comparing;
                self.set_compare(comparing);
            }
            if let Some(mut against) = self.against {
                snapshot_combo(
                    ui,
                    "profiler-memory-against",
                    Text::ProfileCompareAgainst,
                    Text::ProfileCompareAgainstTip,
                    &self.snapshots,
                    &mut against,
                );
                if Some(against) != self.against && against != self.shown {
                    self.against = Some(against);
                    self.changes = None;
                }
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(Text::ProfileMemoryFilter.plain())
                    .desired_width(160.0),
            )
            .on_hover_text(Text::ProfileMemoryFilterTip.plain());
        });
        if let Some(error) = &self.error {
            ui.label(error.as_str());
        }
        let Some(taken) = self.snapshots.get(self.shown) else {
            ui.label(Text::ProfileNoSnapshot.plain());
            return;
        };
        let snapshot = &taken.snapshot;
        let then = SystemTime::UNIX_EPOCH + Duration::from_millis(snapshot.taken_ms);
        let resident = snapshot.resident.map_or_else(
            || "Process Resident Unavailable".to_owned(),
            |bytes| format!("Process Resident {}", format_bytes(bytes)),
        );
        ui.label(format!(
            "{} · {} · {} · {resident}",
            taken.label,
            snapshot.source,
            super::super::project_picker::time_ago(SystemTime::now(), then),
        ));
        if let Some(note) = taken.note {
            ui.label(note);
        }
        ui.horizontal_wrapped(|ui| {
            for (kind, total) in snapshot.totals() {
                let response = ui.label(format!("{} {}", kind.label(), format_bytes(total)));
                match kind {
                    MemoryKind::Other => {
                        response.on_hover_text(Text::ProfileMemoryOtherTip.plain());
                    }
                    MemoryKind::BuiltIn => {
                        response.on_hover_text(Text::ProfileMemoryBuiltInTip.plain());
                    }
                    MemoryKind::ByAddress => {
                        response.on_hover_text(Text::ProfileMemoryAddressTip.plain());
                    }
                    MemoryKind::Texture | MemoryKind::Mesh => {
                        response.on_hover_text(Text::ProfileMemoryTrackedTip.plain());
                    }
                    _ => {}
                }
            }
            if let Some(tracked) = snapshot.tracked_assets {
                ui.label(format!("Tracked Assets {}", format_bytes(tracked)))
                    .on_hover_text(Text::ProfileMemoryTrackedTip.plain());
            }
        });
        ui.separator();
        // Rows to draw: (kind, name, asset, size or change text, is_change).
        let rows: Vec<(MemoryKind, String, Option<String>, String)> = if self.comparing() {
            let changes = self.changes().unwrap_or_default().to_vec();
            changes
                .into_iter()
                .filter(|change| self.matches(change.kind, &change.name, change.asset.as_deref()))
                .map(|change| {
                    let text = match (change.before, change.after) {
                        (None, Some(after)) => {
                            format!("{} {}", Text::ProfileMemoryNew.plain(), format_bytes(after))
                        }
                        (Some(before), None) => format!(
                            "{} {}",
                            Text::ProfileMemoryGone.plain(),
                            format_change(-i128::from(before))
                        ),
                        _ => format_change(change.change()),
                    };
                    (change.kind, change.name, change.asset, text)
                })
                .collect()
        } else {
            self.snapshots[self.shown]
                .snapshot
                .rows
                .iter()
                .filter(|row| self.matches(row.kind, &row.name, row.asset.as_deref()))
                .map(|row| {
                    (
                        row.kind,
                        row.name.clone(),
                        row.asset.clone(),
                        format_bytes(row.bytes),
                    )
                })
                .collect()
        };
        let width = ui.available_width();
        let kind_width = 110.0_f32.min(width * 0.25);
        let size_width = 120.0_f32.min(width * 0.25);
        let name_width = (width - kind_width - size_width - 16.0).max(40.0);
        let row_height = ui.spacing().interact_size.y;
        let heading = |text: Text| egui::Label::new(egui::RichText::new(text.plain()).strong());
        ui.horizontal(|ui| {
            cell(ui, name_width, row_height, heading(Text::ProfileMemoryName));
            cell(ui, kind_width, row_height, heading(Text::ProfileMemoryKind));
            let size = if self.comparing() {
                Text::ProfileMemoryChange
            } else {
                Text::ProfileMemorySize
            };
            ui.add(heading(size));
        });
        if rows.is_empty() {
            ui.label(Text::ProfileMemoryNoRows.plain());
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("profiler-memory-rows")
            .auto_shrink([false, true])
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for (kind, name, asset, size) in &rows[range] {
                    ui.horizontal(|ui| {
                        let key = row_key(*kind, name, asset.as_deref());
                        let selected = self.selected.as_deref() == Some(key.as_str());
                        let label = egui::Button::selectable(selected, name.as_str()).truncate();
                        let response = cell(ui, name_width, row_height, label);
                        let response = match (asset, kind) {
                            (Some(id), _) => response.on_hover_text(format!(
                                "{id}\n{}",
                                Text::ProfileMemoryRevealTip.plain()
                            )),
                            (None, MemoryKind::Other) => {
                                response.on_hover_text(Text::ProfileMemoryOtherTip.plain())
                            }
                            (None, MemoryKind::BuiltIn) => {
                                response.on_hover_text(Text::ProfileMemoryBuiltInTip.plain())
                            }
                            (None, MemoryKind::ByAddress) => {
                                response.on_hover_text(Text::ProfileMemoryAddressTip.plain())
                            }
                            (None, _) => response.on_hover_text(name.as_str()),
                        };
                        if response.clicked() {
                            self.selected = Some(key);
                            if let Some(id) = asset {
                                self.reveal = Some(id.clone());
                            }
                        }
                        cell(ui, kind_width, row_height, egui::Label::new(kind.label()));
                        ui.label(size.as_str());
                    });
                }
            });
    }
}

/// One left-aligned table cell of a fixed width.
fn cell(ui: &mut egui::Ui, width: f32, height: f32, widget: impl egui::Widget) -> egui::Response {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(egui::vec2(width, height), layout, |ui| {
        ui.set_width(width);
        ui.add(widget)
    })
    .inner
}

fn snapshot_combo(
    ui: &mut egui::Ui,
    id: &str,
    label: Text,
    tip: Text,
    snapshots: &[Taken],
    index: &mut usize,
) {
    ui.label(label.plain());
    egui::ComboBox::from_id_salt(id)
        .selected_text(snapshots[*index].label.as_str())
        .show_ui(ui, |ui| {
            for (position, taken) in snapshots.iter().enumerate() {
                ui.selectable_value(index, position, taken.label.as_str());
            }
        })
        .response
        .on_hover_text(tip.plain());
}
