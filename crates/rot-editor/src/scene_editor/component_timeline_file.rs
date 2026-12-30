//! Timeline files: Save as Timeline File, a file-backed Timeline's
//! Inspector fields with one row per slot, and the AI tools that list,
//! create and edit files with shared Undo.
use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode, ProjectFileEdit};
use rot_scene::timeline::{Timeline, MAX_TIMELINE_SPEED};
use rot_scene::timeline_sequence::{
    check_binding, resolve_timeline, FileEditError, TimelineSequence, TIMELINE_FILE_EXTENSION,
};
use rot_scene::SceneError;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::component_animation_preview::{PreviewControls, PreviewEdit};
use super::{project_directory, ComponentWorkspace};
use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};

pub(in crate::scene_editor) const INSPECT: &str = "project_timeline_inspect";
pub(in crate::scene_editor) const CREATE: &str = "project_timeline_create";
pub(in crate::scene_editor) const EDIT: &str = "project_timeline_edit";

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, INSPECT | CREATE | EDIT)
}

/// A Timeline file's name: its file name without `.timeline.json`.
pub(in crate::scene_editor) fn file_name(source: &str) -> &str {
    let name = source.rsplit('/').next().unwrap_or(source);
    name.strip_suffix(TIMELINE_FILE_EXTENSION).unwrap_or(name)
}

/// Whether `object` is `owner` or one of its parents.
fn holds(objects: &[ObjectNode], owner: &str, object: &str) -> bool {
    let mut at = Some(owner);
    for _ in 0..=objects.len() {
        let Some(id) = at else { return false };
        if id == object {
            return true;
        }
        at = objects
            .iter()
            .find(|node| node.id == id)
            .and_then(|node| node.parent.as_deref());
    }
    false
}

/// The Inspector fields of a Timeline that plays a Timeline file: its
/// playback settings, the file, a read-only sheet as this scene plays it,
/// and one row per slot with an object picker.
#[allow(clippy::too_many_arguments)]
pub(in crate::scene_editor) fn file_fields(
    ui: &mut egui::Ui,
    component_id: &str,
    owner: &str,
    value: &mut Timeline,
    objects: &[ObjectNode],
    files: &BTreeMap<String, rot_assets::TimelineFile>,
    sequences: &BTreeMap<String, TimelineSequence>,
    preview: (bool, Option<PreviewControls<'_>>),
) -> Option<PreviewEdit> {
    ui_kit::property_row_with_label(ui, Text::TimelineFile.plain(), |ui, label| {
        let salt = format!("timeline_file_{component_id}");
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = files
            .get(&value.sequence)
            .map_or(Text::TimelineFileMissing.plain(), |file| {
                file_name(&file.source)
            });
        let mut sorted: Vec<_> = files.values().collect();
        sorted.sort_by(|a, b| a.source.cmp(&b.source));
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(false, Text::TimelineFileNone.plain())
                    .clicked()
                {
                    value.sequence.clear();
                    value.bindings.clear();
                    selected = true;
                    ui.close();
                }
                for file in sorted {
                    if ui
                        .selectable_label(value.sequence == file.id, file_name(&file.source))
                        .on_hover_text(&file.source)
                        .clicked()
                    {
                        value.sequence.clone_from(&file.id);
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::TimelineFileHint.plain());
        if selected {
            component_field::note(ui, Text::TimelineFile);
        }
    });
    let sequence = sequences.get(&value.sequence);
    if let Some(sequence) = sequence {
        ui_kit::property_row_with_label(ui, Text::TimelineFileDuration.plain(), |ui, label| {
            ui.label(format!("{} s", sequence.duration))
                .labelled_by(label);
        });
    }
    ui_kit::property_row_with_label(ui, Text::NavSpeed.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut value.speed,
            Text::NavSpeed,
            0.01,
            0.0..=MAX_TIMELINE_SPEED,
        )
        .labelled_by(id);
    });
    ui.checkbox(&mut value.play_on_start, Text::TimelinePlayOnStart.plain());
    ui.checkbox(&mut value.looping, Text::TimelineLoop.plain());
    let (enabled, active) = preview;
    let open = ui
        .add_enabled(enabled, egui::Button::new(Text::SequencerOpen.plain()))
        .clicked();
    let mut shown = resolve_timeline(value, sequences, objects, owner).timeline;
    let playable = !shown.tracks.is_empty() || !shown.property_tracks.is_empty();
    let edit = super::component_timeline::file_sheet(
        ui,
        component_id,
        &mut shown,
        objects,
        (enabled && playable, active),
    )
    .or_else(|| open.then(|| PreviewEdit::OpenSequencer(component_id.into())));
    let Some(sequence) = sequence else {
        return edit;
    };
    ui.separator();
    ui.label(Text::TimelineSlots.plain());
    let switched = sequence.activation_slots();
    for slot in sequence.slots() {
        ui_kit::property_row_with_label(ui, slot, |ui, label| {
            let salt = format!("timeline_slot_{component_id}_{slot}");
            let focus = ComboFocus::capture(ui, &salt);
            let mut selected = false;
            let bound = value.bindings.get(slot).and_then(|id| {
                objects
                    .iter()
                    .find(|object| &object.id == id)
                    .map(|object| object.name.as_str())
            });
            let text = match bound {
                Some(name) => egui::RichText::new(name),
                None => egui::RichText::new(Text::TimelineSlotUnbound.plain())
                    .color(ui.visuals().warn_fg_color),
            };
            let response = egui::ComboBox::from_id_salt(&salt)
                .width(ui.available_width())
                .truncate()
                .selected_text(text)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(bound.is_none(), Text::TimelineSlotUnbound.plain())
                        .clicked()
                    {
                        value.bindings.remove(slot);
                        selected = true;
                        ui.close();
                    }
                    for object in objects {
                        // An activation cannot switch the Timeline's own
                        // object or a parent of it.
                        if switched.contains(slot) && holds(objects, owner, &object.id) {
                            continue;
                        }
                        let current = value.bindings.get(slot) == Some(&object.id);
                        if ui.selectable_label(current, &object.name).clicked() {
                            value.bindings.insert(slot.to_owned(), object.id.clone());
                            selected = true;
                            ui.close();
                        }
                    }
                });
            focus.restore(ui, &response.response, selected);
            response
                .response
                .labelled_by(label)
                .on_hover_text(Text::TimelineSlotHint.plain());
            if selected {
                component_field::note(ui, Text::TimelineSlots);
            }
        });
    }
    edit
}

type Failure = (String, String);

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.into(), message.into())
}

fn invalid() -> Failure {
    fail("invalid_arguments", "Check the Timeline file arguments.")
}

/// A Timeline file read from JSON arguments, checked as a file would be.
fn sequence_argument(value: &Value) -> Result<TimelineSequence, Failure> {
    let bytes = serde_json::to_vec(value).map_err(|_| invalid())?;
    TimelineSequence::read_json(&bytes)
        .map_err(|error| fail("invalid_arguments", error.to_string()))
}

/// A refused write's reason as a creator reads it.
fn refusal(error: SceneError) -> FileEditError {
    FileEditError::Refused(match error {
        SceneError::Invalid(reason) => reason,
        other => other.to_string(),
    })
}

fn new_id(source: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let digest = format!("{:x}", Sha256::digest(format!("{stamp}/{source}")));
    format!("timeline-{}", &digest[..32])
}

impl ComponentWorkspace {
    fn timeline_source_taken(&self, source: &str) -> bool {
        let root = project_directory(&self.path);
        root.join(source).exists()
            || root.join(format!("{source}.rotmeta")).exists()
            || self
                .timeline_files
                .values()
                .any(|file| file.source == source)
    }

    /// Show a Timeline file's new bytes at once, or its removal; the next
    /// Assets scan agrees.
    pub(in crate::scene_editor) fn accept_timeline_file_bytes(
        &mut self,
        asset: String,
        source: String,
        bytes: Option<Arc<[u8]>>,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        self.own_files.wrote(&asset);
        match bytes {
            Some(bytes) => {
                if let Ok(sequence) = TimelineSequence::read_json(&bytes) {
                    self.timeline_sequences.insert(asset.clone(), sequence);
                }
                let hash = format!("{:x}", Sha256::digest(&bytes));
                self.timeline_files.insert(
                    asset.clone(),
                    rot_assets::TimelineFile {
                        id: asset,
                        source,
                        hash,
                        bytes,
                    },
                );
            }
            None => {
                self.timeline_files.remove(&asset);
                self.timeline_sequences.remove(&asset);
            }
        }
        self.sequencer.prepared_revision = None;
        #[cfg(any(target_os = "linux", windows))]
        if let Some(Err(error)) = self.asset_watcher.as_ref().map(|worker| worker.refresh()) {
            self.asset_import_error = Some(error);
        }
    }

    /// Save as Timeline File: write the Timeline's lists to a new file in
    /// Assets with a slot per object, named after it, and switch the
    /// Timeline to play the file bound to those objects. The file and the
    /// switch are one Undo step. Returns the file's path.
    pub(in crate::scene_editor) fn save_timeline_as_file(
        &mut self,
        owner: &str,
        component: &str,
    ) -> Result<String, String> {
        if self.runtime.in_play_mode() {
            return Err("Stop Play before saving a Timeline file.".into());
        }
        let scene = self.session.scene();
        let object = scene
            .objects
            .iter()
            .find(|object| object.id == owner)
            .ok_or("Select a Timeline component.")?;
        let index = object
            .components
            .iter()
            .position(|part| part.id == component)
            .ok_or("Select a Timeline component.")?;
        let Component::Timeline(timeline) = &object.components[index].kind else {
            return Err("Select a Timeline component.".into());
        };
        if !timeline.sequence.is_empty() {
            return Err("This Timeline already plays a Timeline file.".into());
        }
        let (sequence, bindings) = TimelineSequence::from_timeline(timeline, &scene.objects);
        sequence.validate().map_err(|error| error.to_string())?;
        let stem: String = object
            .name
            .trim()
            .chars()
            .map(|ch| {
                if ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_') {
                    ch
                } else {
                    '_'
                }
            })
            .take(100)
            .collect();
        let stem = if stem.trim().is_empty() {
            "Timeline".to_owned()
        } else {
            stem.trim().to_owned()
        };
        let source = (1..=1000)
            .map(|attempt| {
                if attempt == 1 {
                    format!("Assets/{stem}{TIMELINE_FILE_EXTENSION}")
                } else {
                    format!("Assets/{stem} {attempt}{TIMELINE_FILE_EXTENSION}")
                }
            })
            .find(|source| !self.timeline_source_taken(source))
            .ok_or("Assets already holds too many Timeline files with that name.")?;
        let id = new_id(&source);
        let mut edited = object.clone();
        edited.components[index].kind = Component::Timeline(Timeline {
            duration: sequence.duration,
            play_on_start: timeline.play_on_start,
            looping: timeline.looping,
            speed: timeline.speed,
            sequence: id.clone(),
            bindings,
            ..Timeline::default()
        });
        let bytes: Arc<[u8]> = sequence.to_json().into_bytes().into();
        let root = project_directory(&self.path).to_path_buf();
        std::fs::create_dir_all(root.join("Assets")).map_err(|error| error.to_string())?;
        let edit = ProjectFileEdit::TimelineFile {
            asset: id.clone(),
            path: source.clone(),
            before: None,
            after: Some(bytes.clone()),
        };
        let label = Text::TimelineSaveAsFile.plain();
        self.session
            .put_object_with_project_file(self.session.revision(), edited, label, edit, || {
                rot_assets::publish_project_timeline_file(&root, &source, &id, None, Some(&bytes))
                    .map_err(|error| SceneError::Invalid(error.to_string()))
            })
            .map_err(|error| error.to_string())?;
        self.accept_timeline_file_bytes(id, source.clone(), Some(bytes));
        self.refresh();
        Ok(source)
    }

    /// Replace a Timeline file's content as one Undo step.
    pub(in crate::scene_editor) fn edit_timeline_file(
        &mut self,
        asset: &str,
        sequence: &TimelineSequence,
    ) -> Result<(), SceneError> {
        sequence.validate()?;
        let file =
            self.timeline_files.get(asset).cloned().ok_or_else(|| {
                SceneError::Invalid(format!("Timeline file {asset} is not loaded."))
            })?;
        let after: Arc<[u8]> = sequence.to_json().into_bytes().into();
        if *after == *file.bytes {
            return Ok(());
        }
        let root = project_directory(&self.path).to_path_buf();
        let edit = ProjectFileEdit::TimelineFile {
            asset: asset.to_owned(),
            path: file.source.clone(),
            before: Some(file.bytes.clone()),
            after: Some(after.clone()),
        };
        let label = format!("{} {}", Text::TimelineFile.plain(), file_name(&file.source));
        self.session
            .edit_project_file(self.session.revision(), &label, edit, || {
                rot_assets::publish_project_timeline_file(
                    &root,
                    &file.source,
                    asset,
                    Some(&file.bytes),
                    Some(&after),
                )
                .map_err(|error| SceneError::Invalid(error.to_string()))
            })?;
        self.accept_timeline_file_bytes(asset.to_owned(), file.source, Some(after));
        Ok(())
    }

    /// Write a change of the Timeline a file plays as in this scene back to
    /// the file, as one Undo step through [`Self::edit_timeline_file`].
    /// `slot` binds a new slot to an object first; the binding and the file
    /// are then one step. Only an added slot changes the scene.
    pub(in crate::scene_editor) fn edit_timeline_file_from_scene(
        &mut self,
        owner: &str,
        component: &str,
        edited: &Timeline,
        slot: Option<(&str, &str)>,
    ) -> Result<(), FileEditError> {
        let refused = |text: &str| FileEditError::Refused(text.to_owned());
        if self.runtime.in_play_mode() {
            return Err(refused("Stop Play before editing a Timeline file."));
        }
        let scene = self.session.scene();
        let object = scene
            .objects
            .iter()
            .find(|object| object.id == owner)
            .ok_or_else(|| refused("Select a Timeline component."))?;
        let index = object
            .components
            .iter()
            .position(|part| part.id == component)
            .ok_or_else(|| refused("Select a Timeline component."))?;
        let Component::Timeline(timeline) = &object.components[index].kind else {
            return Err(refused("Select a Timeline component."));
        };
        let asset = timeline.sequence.clone();
        let sequence = self
            .timeline_sequences
            .get(&asset)
            .ok_or_else(|| refused("The Timeline file is missing."))?;
        let mut bound = timeline.clone();
        if let Some((slot, target)) = slot {
            check_binding(sequence, slot, target, &scene.objects, owner)
                .map_err(FileEditError::Refused)?;
            bound.bindings.insert(slot.to_owned(), target.to_owned());
        }
        let next = sequence.apply_edit(&asset, &bound, &scene.objects, owner, edited)?;
        if slot.is_none() {
            return self.edit_timeline_file(&asset, &next).map_err(refusal);
        }
        let mut changed = object.clone();
        changed.components[index].kind = Component::Timeline(bound);
        let file = self
            .timeline_files
            .get(&asset)
            .cloned()
            .ok_or_else(|| refused("The Timeline file is missing."))?;
        let after: Arc<[u8]> = next.to_json().into_bytes().into();
        let root = project_directory(&self.path).to_path_buf();
        let edit = ProjectFileEdit::TimelineFile {
            asset: asset.clone(),
            path: file.source.clone(),
            before: Some(file.bytes.clone()),
            after: Some(after.clone()),
        };
        let label = format!("{} {}", Text::TimelineFile.plain(), file_name(&file.source));
        self.session
            .put_object_with_project_file(self.session.revision(), changed, &label, edit, || {
                rot_assets::publish_project_timeline_file(
                    &root,
                    &file.source,
                    &asset,
                    Some(&file.bytes),
                    Some(&after),
                )
                .map_err(|error| SceneError::Invalid(error.to_string()))
            })
            .map_err(refusal)?;
        self.accept_timeline_file_bytes(asset, file.source, Some(after));
        self.refresh();
        Ok(())
    }

    pub(in crate::scene_editor) fn timeline_file_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, Failure> {
        let map = args.as_object().ok_or_else(invalid)?;
        if op == INSPECT {
            return self.inspect_timeline_files(token, map.get("timeline_id"));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open document again."));
        }
        if args["expected_revision"].as_str() != Some(&self.session.revision().to_string()) {
            return Err(fail(
                "stale_revision",
                "Inspect the current revision again.",
            ));
        }
        if self.runtime.in_play_mode() {
            return Err(fail(
                "play_active",
                "Stop Play before editing a Timeline file.",
            ));
        }
        if op == CREATE {
            return self.create_timeline_file(args);
        }
        let id = args["timeline_id"].as_str().ok_or_else(invalid)?;
        let file = self.timeline_files.get(id).ok_or_else(|| {
            fail(
                "timeline_not_found",
                "No readable Timeline file has that ID.",
            )
        })?;
        if args["expected_digest"].as_str() != Some(file.hash.as_str()) {
            return Err(fail(
                "stale_timeline",
                "The Timeline file changed. Inspect it again.",
            ));
        }
        let sequence = sequence_argument(&args["timeline"])?;
        self.edit_timeline_file(id, &sequence)
            .map_err(|error| fail("invalid_arguments", error.to_string()))?;
        let file = &self.timeline_files[id];
        Ok(json!({
            "timeline_id": id,
            "path": file.source,
            "digest": file.hash,
            "revision": self.session.revision().to_string(),
        }))
    }

    fn inspect_timeline_files(&self, token: &str, id: Option<&Value>) -> Result<Value, Failure> {
        let guards = json!({
            "session_token": token,
            "revision": self.session.revision().to_string(),
        });
        let slots = |id: &str| -> Vec<String> {
            self.timeline_sequences
                .get(id)
                .map(|sequence| sequence.slots().into_iter().map(str::to_owned).collect())
                .unwrap_or_default()
        };
        let Some(id) = id else {
            let files: Vec<Value> = self
                .timeline_files
                .values()
                .map(|file| {
                    json!({
                        "timeline_id": file.id,
                        "name": file_name(&file.source),
                        "path": file.source,
                        "digest": file.hash,
                        "duration": self.timeline_sequences.get(&file.id).map(|s| s.duration),
                        "slots": slots(&file.id),
                    })
                })
                .collect();
            return Ok(json!({"guards": guards, "timelines": files}));
        };
        let id = id.as_str().ok_or_else(invalid)?;
        let file = self.timeline_files.get(id).ok_or_else(|| {
            fail(
                "timeline_not_found",
                "No readable Timeline file has that ID.",
            )
        })?;
        let content: Value = serde_json::from_slice(&file.bytes).map_err(|_| invalid())?;
        Ok(json!({
            "guards": guards,
            "timeline_id": file.id,
            "path": file.source,
            "digest": file.hash,
            "slots": slots(id),
            "timeline": content,
        }))
    }

    /// Write a new Timeline file and its sidecar ID. Like Create → Animation
    /// Clip, a new file is not an Undo step.
    fn create_timeline_file(&mut self, args: &Value) -> Result<Value, Failure> {
        let name = args["name"].as_str().ok_or_else(invalid)?.trim();
        let name = name.strip_suffix(TIMELINE_FILE_EXTENSION).unwrap_or(name);
        if name.is_empty()
            || name.len() > 120
            || name.starts_with('.')
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
        {
            return Err(fail(
                "invalid_arguments",
                "Use a Timeline file name up to 120 bytes without slashes.",
            ));
        }
        let folder = args["folder"].as_str().unwrap_or("Assets");
        if folder != "Assets" && !folder.starts_with("Assets/")
            || folder
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.'))
        {
            return Err(fail("invalid_arguments", "Choose a folder inside Assets."));
        }
        let sequence = match args.get("timeline") {
            Some(value) => sequence_argument(value)?,
            None => TimelineSequence::default(),
        };
        let source = format!("{folder}/{name}{TIMELINE_FILE_EXTENSION}");
        if self.timeline_source_taken(&source) {
            return Err(fail(
                "invalid_arguments",
                format!("{source} already exists."),
            ));
        }
        let root = project_directory(&self.path).to_path_buf();
        std::fs::create_dir_all(root.join(folder))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        let id = new_id(&source);
        let bytes: Arc<[u8]> = sequence.to_json().into_bytes().into();
        rot_assets::publish_project_timeline_file(&root, &source, &id, None, Some(&bytes))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        self.accept_timeline_file_bytes(id.clone(), source.clone(), Some(bytes));
        Ok(json!({
            "timeline_id": id,
            "path": source,
            "digest": self.timeline_files[&id].hash,
            "slots": sequence.slots().into_iter().collect::<Vec<_>>(),
        }))
    }
}

#[cfg(test)]
#[path = "component_timeline_file_tests.rs"]
mod tests;
