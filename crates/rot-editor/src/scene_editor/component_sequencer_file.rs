//! The Timeline pane on a Timeline that plays a Timeline file: the header
//! naming the file and the scenes that play it, the offer to add a slot,
//! and writing the pane's edits and Record's keys back to the file.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::timeline::Timeline;
use rot_scene::timeline_sequence::{FileEditError, TimelineSequence};

use super::super::component_timeline_file::file_name;
use super::ComponentWorkspace;
use crate::strings::Text;

/// An edit refused because it names an object without a slot.
pub(in crate::scene_editor) struct PendingSlot {
    pub owner: String,
    pub part: String,
    pub edited: Timeline,
    /// The object to bind, its name, and the slot it would take.
    pub object: String,
    pub name: String,
    pub slot: String,
}

/// A Timeline file as Record keyed it, to be written with the scene edit
/// committed after `revision`.
pub(in crate::scene_editor) struct RecordedFile {
    pub revision: u64,
    pub asset: String,
    pub sequence: TimelineSequence,
}

/// The count of saved scenes that play a Timeline file, found off the UI
/// thread. `None` while it runs; an error when the project could not be read.
pub(in crate::scene_editor) struct SceneUses {
    asset: String,
    result: Arc<Mutex<Option<Result<usize, String>>>>,
}

impl SceneUses {
    fn start(ctx: &egui::Context, root: &Path, open_scene: Option<String>, asset: &str) -> Self {
        let result = Arc::new(Mutex::new(None));
        let (root, sink, ctx, id): (PathBuf, _, _, String) = (
            root.to_owned(),
            Arc::clone(&result),
            ctx.clone(),
            asset.to_owned(),
        );
        let spawned = std::thread::Builder::new()
            .name("rot-timeline-file-uses".into())
            .spawn(move || {
                let ids = BTreeSet::from([id]);
                let found = super::super::project_uses_scan::placements(&root, &ids, &|| false)
                    .map(|files| {
                        let mut scenes: BTreeSet<String> = files
                            .into_iter()
                            .filter(|file| file.ends_with(".scene.json"))
                            .collect();
                        // The open scene plays it, saved or not.
                        scenes.extend(open_scene);
                        scenes.len()
                    });
                if let Ok(mut slot) = sink.lock() {
                    *slot = Some(found);
                }
                ctx.request_repaint();
            });
        if spawned.is_err() {
            if let Ok(mut slot) = result.lock() {
                *slot = Some(Err("the count could not start".into()));
            }
        }
        Self {
            asset: asset.to_owned(),
            result,
        }
    }

    fn count(&self) -> Option<Result<usize, String>> {
        self.result.lock().ok()?.clone()
    }
}

/// Whether the pane changed what the file holds: its lists or its length.
pub(in crate::scene_editor) fn lists_differ(edited: &Timeline, shown: &Timeline) -> bool {
    let settings = |timeline: &Timeline| Timeline {
        play_on_start: false,
        looping: false,
        speed: 1.0,
        ..timeline.clone()
    };
    settings(edited) != settings(shown)
}

/// The file's name and how many scenes play it, then its Duration.
pub(in crate::scene_editor) fn header(
    ui: &mut egui::Ui,
    uses: &mut Option<SceneUses>,
    (asset, source): (&str, Option<&str>),
    (root, open_scene): (&Path, Option<String>),
    duration: &mut f32,
    can_edit: bool,
) {
    if uses.as_ref().is_none_or(|uses| uses.asset != asset) {
        *uses = Some(SceneUses::start(ui.ctx(), root, open_scene, asset));
    }
    let name = source.map_or(asset, file_name);
    let count = match uses.as_ref().and_then(SceneUses::count) {
        Some(Ok(1)) => Text::SequencerFileUsesOne.plain().to_owned(),
        Some(Ok(count)) => Text::SequencerFileUses
            .plain()
            .replace("{count}", &count.to_string()),
        Some(Err(_)) => Text::SequencerFileUsesUnknown.plain().to_owned(),
        None => Text::SequencerFileUsesCounting.plain().to_owned(),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(
            Text::SequencerFileHeader
                .plain()
                .replace("{name}", name)
                .replace("{uses}", &count),
        )
        .on_hover_text(Text::SequencerFileHint.plain());
        ui.label(Text::TimelineDuration.plain());
        ui.add_enabled(
            can_edit,
            egui::DragValue::new(duration)
                .speed(0.05)
                .suffix(" s")
                .range(0.01..=rot_scene::timeline::MAX_TIMELINE_DURATION),
        )
        .on_hover_text(Text::SequencerFileDurationHint.plain())
        .on_disabled_hover_text(Text::SequencerFileDurationHint.plain());
    });
}

/// The offer to add a slot: `Some(true)` adds it, `Some(false)` cancels.
pub(in crate::scene_editor) fn slot_prompt(
    ui: &mut egui::Ui,
    pending: &PendingSlot,
) -> Option<bool> {
    let mut answer = None;
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            Text::SequencerNoSlot
                .plain()
                .replace("{name}", &pending.name),
        );
        if ui
            .button(
                Text::SequencerAddSlot
                    .plain()
                    .replace("{slot}", &pending.slot),
            )
            .on_hover_text(Text::SequencerAddSlotHint.plain())
            .clicked()
        {
            answer = Some(true);
        }
        if ui
            .button(Text::ComponentCancel.plain())
            .on_hover_text(Text::SequencerAddSlotCancel.plain())
            .clicked()
        {
            answer = Some(false);
        }
    });
    answer
}

impl ComponentWorkspace {
    /// Write the pane's change of a Timeline file, or hold it to offer a
    /// slot, or show why it was refused. The pane shows the file again.
    pub(in crate::scene_editor) fn write_pane_file_edit(
        &mut self,
        owner: &str,
        part: &str,
        edited: Timeline,
        slot: Option<(String, String)>,
    ) {
        let slot_ref = slot
            .as_ref()
            .map(|(slot, object)| (slot.as_str(), object.as_str()));
        let result = self.edit_timeline_file_from_scene(owner, part, &edited, slot_ref);
        self.sequencer.prepared_revision = None;
        self.sequencer.notice = None;
        match result {
            Ok(()) => {}
            Err(FileEditError::NoSlot { object, name, slot }) => {
                self.sequencer.pending_slot = Some(PendingSlot {
                    owner: owner.to_owned(),
                    part: part.to_owned(),
                    edited,
                    object,
                    name,
                    slot,
                });
            }
            Err(FileEditError::Refused(reason)) => {
                self.sequencer.notice = Some(
                    Text::SequencerFileRefused
                        .plain()
                        .replace("{reason}", &reason),
                );
            }
        }
    }

    /// Record on a Timeline that plays a file: key the moves and field
    /// changes in `edits` into the file as this scene binds it. The file is
    /// written by [`Self::finish_record`] with the scene edit, as one step.
    pub(in crate::scene_editor) fn record_file_keys(
        &mut self,
        owner: &ObjectNode,
        part: &str,
        edits: &[ObjectNode],
    ) {
        use rot_scene::timeline_record::RecordedKey;
        let Some(Component::Timeline(component)) = owner
            .components
            .iter()
            .find(|candidate| candidate.id == part)
            .map(|candidate| &candidate.kind)
        else {
            return;
        };
        let Some(sequence) = self.timeline_sequences.get(&component.sequence) else {
            return;
        };
        let scene = self.session.scene();
        let shown = sequence
            .resolve(&component.sequence, component, &scene.objects, &owner.id)
            .timeline;
        let mut keyed = shown.clone();
        let time = self.sequencer.seconds as f32;
        let mut changed = false;
        let mut full = Vec::new();
        for edit in edits {
            let Some(before) = scene.objects.iter().find(|object| object.id == edit.id) else {
                continue;
            };
            let fields = keyed.record_fields(time, before, edit);
            let pose = keyed.record_pose(&edit.id, time, &before.transform, &edit.transform);
            for recorded in fields.into_iter().chain([pose]) {
                match recorded {
                    RecordedKey::Added | RecordedKey::Updated => changed = true,
                    RecordedKey::Full => full.push(edit.name.clone()),
                    RecordedKey::NoTrack | RecordedKey::Unchanged => {}
                }
            }
        }
        full.dedup();
        if !full.is_empty() {
            self.console.push(
                crate::console::Level::Warning,
                "Timeline",
                Text::SequencerRecordFull
                    .plain()
                    .replace("{name}", &full.join(", ")),
            );
        }
        if !changed {
            return;
        }
        match sequence.apply_edit(
            &component.sequence,
            component,
            &scene.objects,
            &owner.id,
            &keyed,
        ) {
            Ok(sequence) => {
                self.sequencer.recorded = Some(RecordedFile {
                    revision: self.session.revision(),
                    asset: component.sequence.clone(),
                    sequence,
                });
            }
            Err(error) => self.console.push(
                crate::console::Level::Warning,
                "Timeline",
                Text::SequencerRecordFileRefused
                    .plain()
                    .replace("{reason}", &error.to_string()),
            ),
        }
    }

    /// Write the keys Record made in a Timeline file into the scene edit
    /// just committed after `previous`, so one Undo reverses both. A file
    /// changed on disk meanwhile is refused; the scene edit stays.
    pub(in crate::scene_editor) fn finish_record(&mut self, previous: u64) {
        let Some(recorded) = self.sequencer.recorded.take() else {
            return;
        };
        if recorded.revision != previous {
            return;
        }
        let Some(file) = self.timeline_files.get(&recorded.asset).cloned() else {
            return;
        };
        let after: Arc<[u8]> = recorded.sequence.to_json().into_bytes().into();
        if *after == *file.bytes {
            return;
        }
        let root = super::project_directory(&self.path).to_path_buf();
        let edit = rot_scene::component_scene::ProjectFileEdit::TimelineFile {
            asset: recorded.asset.clone(),
            path: file.source.clone(),
            before: Some(file.bytes.clone()),
            after: Some(after.clone()),
        };
        let result = self.session.attach_project_file(previous, edit, || {
            rot_assets::publish_project_timeline_file(
                &root,
                &file.source,
                &recorded.asset,
                Some(&file.bytes),
                Some(&after),
            )
            .map_err(|error| rot_scene::SceneError::Invalid(error.to_string()))
        });
        match result {
            Ok(()) => self.accept_timeline_file_bytes(recorded.asset, file.source, Some(after)),
            Err(error) => {
                let reason = match error {
                    rot_scene::SceneError::Invalid(reason) => reason,
                    other => other.to_string(),
                };
                self.console.push(
                    crate::console::Level::Warning,
                    "Timeline",
                    Text::SequencerRecordFileRefused
                        .plain()
                        .replace("{reason}", &reason),
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "component_sequencer_file_tests.rs"]
pub(in crate::scene_editor) mod tests;
