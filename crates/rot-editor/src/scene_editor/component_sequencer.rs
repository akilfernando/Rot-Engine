//! Edit-time Timeline transport and the shot shown in Game.
use super::{
    component_animation_preview::{PreviewEdit, PreviewKey},
    component_dock::Pane,
    component_timeline::{
        adjacent_timeline_time, curves_view, docked_timeline_has_focus, docked_timeline_sheet,
        TimelineSheetAccess, TimelineSheetViewport,
    },
    project_directory, ComponentWorkspace,
};
use crate::strings::Text;
use eframe::egui;
use rot_scene::{
    component_scene::{Component, ComponentScene},
    timeline::Timeline,
    timeline_preview::{TimelinePreview, TimelinePreviewSample},
    timeline_sequence::{resolve_timeline, TimelineSequence},
    SceneDrawFrame,
};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Sequencer {
    target: Option<Target>,
    pending_pane: Option<Pane>,
    viewport: TimelineSheetViewport,
    pub(super) seconds: f64,
    last_advance: Option<Instant>,
    /// The scene revision prepared from; cleared when Timeline files change.
    pub(super) prepared_revision: Option<u64>,
    /// For a Timeline with clips, the asset revision its clips were read
    /// at, or `Some(None)` while assets load.
    prepared_assets: Option<Option<u64>>,
    prepared: Option<Prepared>,
    error: Option<String>,
    /// Record: transform commits key tracked objects at the playhead.
    /// Editor state, cleared with everything else by [`Self::close`].
    pub(super) recording: bool,
    /// The Curves view is shown in place of the dope sheet.
    pub(super) curves: bool,
    /// A Timeline file edit naming an object with no slot, held until the
    /// creator adds the slot or cancels.
    pub(super) pending_slot: Option<file::PendingSlot>,
    /// Why the last edit of a Timeline file was refused.
    pub(super) notice: Option<String>,
    /// Keys Record made in a Timeline file, written with the scene edit
    /// committed after their revision.
    pub(super) recorded: Option<file::RecordedFile>,
    /// How many scenes play the pinned Timeline file.
    uses: Option<file::SceneUses>,
}

struct Target {
    epoch: u64,
    owner: String,
    component: String,
}

struct Prepared {
    owner_index: usize,
    component_index: usize,
    /// The Timeline as played: a Timeline file's resolved for this scene.
    /// The pane's edits change it until they are written.
    timeline: Timeline,
    /// The asset ID of the Timeline file it plays, if any.
    file: Option<String>,
    /// For a Timeline file: the Timeline as resolved, before any edit.
    shown: Timeline,
    evaluator: TimelinePreview,
    sample: TimelinePreviewSample,
}

impl Sequencer {
    pub(super) fn frame(&self) -> Option<&SceneDrawFrame> {
        Some(&self.prepared.as_ref()?.sample.frame)
    }

    /// Give the shown frame the project's Shader Values.
    pub(super) fn show_shader_values(
        &mut self,
        values: &super::component_shader_values::ShaderValuesPage,
    ) {
        if let Some(prepared) = &mut self.prepared {
            prepared.sample.frame.set_shader_values(values.shown());
        }
    }

    #[cfg(any(unix, windows))]
    pub(super) fn capture_sample(&self) -> Option<(&str, u64)> {
        self.prepared.as_ref()?;
        let target = self.target.as_ref()?;
        Some((&target.component, self.seconds.to_bits()))
    }

    pub(super) fn sheet_has_focus(&self, ctx: &egui::Context) -> bool {
        self.target
            .as_ref()
            .is_some_and(|target| docked_timeline_has_focus(ctx, &target.component))
    }

    pub(super) fn close(&mut self) {
        *self = Self::default();
    }

    fn pin(&mut self, epoch: u64, owner: &str, component: &str) {
        if self.target.as_ref().is_some_and(|t| {
            (t.epoch, t.owner.as_str(), t.component.as_str()) == (epoch, owner, component)
        }) {
            return;
        }
        self.close();
        self.target = Some(Target {
            epoch,
            owner: owner.into(),
            component: component.into(),
        });
    }

    fn prepare(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
        sequences: &BTreeMap<String, TimelineSequence>,
        assets: Option<&rot_assets::AssetStore>,
    ) {
        let assets_revision = assets.map(rot_assets::AssetStore::revision);
        if self.prepared_revision == Some(revision)
            && self
                .prepared_assets
                .is_none_or(|prepared| prepared == assets_revision)
        {
            return;
        }
        self.prepared_revision = Some(revision);
        self.prepared_assets = None;
        self.prepared = None;
        self.error = None;
        let Some(target) = &self.target else { return };
        let Some((owner_index, owner)) = scene
            .objects
            .iter()
            .enumerate()
            .find(|(_, o)| o.id == target.owner)
        else {
            self.close();
            return;
        };
        let Some((component_index, part)) = owner
            .components
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == target.component)
        else {
            self.close();
            return;
        };
        let Component::Timeline(timeline) = &part.kind else {
            self.close();
            return;
        };
        let file = (!timeline.sequence.is_empty()).then(|| timeline.sequence.clone());
        let timeline = resolve_timeline(timeline, sequences, &scene.objects, &owner.id).timeline;
        let shown = timeline.clone();
        self.seconds = self.seconds.clamp(0., f64::from(timeline.duration));
        let tick = rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64();
        let grounded = scene.objects.iter().any(|object| {
            rot_scene::path_mesh::of(&object.components).is_some_and(|(_, mesh)| mesh.follow_ground)
        });
        if grounded || !timeline.clips.is_empty() {
            self.prepared_assets = Some(assets_revision);
        }
        // A model's clips are project assets: each is decoded once here.
        let load = |id: &str| {
            let bytes = assets?.clip(id)?;
            rot_scene::Clip::decode(bytes).ok().map(std::sync::Arc::new)
        };
        match TimelinePreview::new(scene, &timeline, tick).and_then(|mut evaluator| {
            evaluator.load_clips(&load);
            if let Some(assets) = assets.filter(|_| grounded) {
                evaluator.set_meshes(std::sync::Arc::new(assets.mesh_snapshots()));
            }
            let sample = evaluator.sample(self.seconds)?;
            Ok(Prepared {
                owner_index,
                component_index,
                timeline,
                file,
                shown,
                evaluator,
                sample,
            })
        }) {
            Ok(prepared) => self.prepared = Some(prepared),
            Err(error) => {
                self.last_advance = None;
                self.error = Some(error.to_string());
            }
        }
    }

    pub(super) fn seek(&mut self, seconds: f64) {
        let Some(prepared) = self.prepared.as_mut() else {
            return;
        };
        let seconds = seconds.clamp(0., f64::from(prepared.timeline.duration));
        if self.seconds == seconds {
            return;
        }
        match prepared.evaluator.sample(seconds) {
            Ok(sample) => {
                self.seconds = seconds;
                prepared.sample = sample;
                self.error = None;
            }
            Err(error) => {
                self.last_advance = None;
                self.error = Some(error.to_string());
            }
        }
    }

    fn toggle_playback(&mut self, now: Instant) {
        if self.last_advance.take().is_some() {
            return;
        }
        let Some(prepared) = &self.prepared else {
            return;
        };
        if prepared.timeline.speed <= 0. {
            return;
        }
        if self.seconds >= f64::from(prepared.timeline.duration) {
            self.seek(0.);
        }
        self.last_advance = Some(now);
    }

    fn advance(&mut self, now: Instant) {
        let (Some(last), Some(prepared)) = (self.last_advance, &self.prepared) else {
            return;
        };
        let duration = f64::from(prepared.timeline.duration);
        let next = self.seconds
            + now.saturating_duration_since(last).as_secs_f64()
                * f64::from(prepared.timeline.speed);
        let looping = prepared.timeline.looping;
        self.last_advance =
            (prepared.timeline.speed > 0. && (looping || next < duration)).then_some(now);
        self.seek(if looping {
            next.rem_euclid(duration)
        } else {
            next.min(duration)
        });
    }
}

impl ComponentWorkspace {
    pub(super) fn open_sequencer(&mut self, owner: &str, component: &str) {
        self.clear_animation_preview();
        self.sequencer.pin(self.document_epoch, owner, component);
        self.sequencer.pending_pane = Some(Pane::Timeline);
    }

    pub(super) fn update_sequencer(&mut self, ctx: &egui::Context) {
        if let Some(pane) = self.sequencer.pending_pane.take() {
            self.show_pane(pane, true);
        }
        let Some(target) = &self.sequencer.target else {
            return;
        };
        if target.epoch != self.document_epoch
            || self.prefab_stage.is_some()
            || self.runtime.in_play_mode()
            || !self.pane_visible(Pane::Timeline)
        {
            self.sequencer.close();
            return;
        }
        self.sequencer.prepare(
            self.session.scene(),
            self.session.revision(),
            &self.timeline_sequences,
            self.assets.as_ref(),
        );
        if self.sequencer.last_advance.is_some() {
            self.sequencer.advance(Instant::now());
            if self.sequencer.last_advance.is_some() {
                ctx.request_repaint_after(Duration::from_secs_f64(1. / 60.));
            }
        }
    }

    pub(super) fn sequencer_pane(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let enabled = !blocked
            && !self.runtime.in_play_mode()
            && self.prefab_stage.is_none()
            && !self.authored_edit_pending()
            && !self.ai_transition_pending();
        let scene = self.session.scene();
        let mut choice = None;
        let selected = self
            .sequencer
            .prepared
            .as_ref()
            .filter(|_| self.sequencer.prepared_revision == Some(self.session.revision()))
            .and_then(|prepared| scene.objects.get(prepared.owner_index));
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("sequencer-source")
                .selected_text(selected.map_or(Text::SequencerChoose.plain(), |o| o.name.as_str()))
                .show_ui(ui, |ui| {
                    for owner in &scene.objects {
                        for part in &owner.components {
                            if matches!(part.kind, Component::Timeline(_)) {
                                let active = self
                                    .sequencer
                                    .target
                                    .as_ref()
                                    .is_some_and(|t| t.component == part.id);
                                if ui
                                    .selectable_label(
                                        active,
                                        format!("{} · {}", owner.name, part.id),
                                    )
                                    .clicked()
                                {
                                    choice = Some((owner.id.clone(), part.id.clone()));
                                }
                            }
                        }
                    }
                });
            if ui.button(Text::SequencerShowGame.plain()).clicked() {
                self.sequencer.pending_pane = Some(Pane::Game);
            }
        });
        if let Some((owner, part)) = choice {
            self.sequencer.pin(self.document_epoch, &owner, &part);
        }
        if !enabled {
            self.sequencer.last_advance = None;
        }
        if self.sequencer.target.is_none() {
            let selected_target = self
                .selection_anchor
                .as_ref()
                .and_then(|id| scene.objects.iter().find(|o| o.id == *id))
                .and_then(|o| {
                    o.components
                        .iter()
                        .find(|p| matches!(p.kind, Component::Timeline(_)))
                        .map(|p| (&o.id, &p.id))
                });
            if let Some((owner, part)) = selected_target {
                self.sequencer.pin(self.document_epoch, owner, part);
            } else {
                ui.weak(
                    if scene.objects.iter().any(|o| {
                        o.components
                            .iter()
                            .any(|p| matches!(p.kind, Component::Timeline(_)))
                    }) {
                        Text::SequencerNoTarget.plain()
                    } else {
                        Text::SequencerEmpty.plain()
                    },
                );
                return;
            }
        }
        if self.runtime.in_play_mode() || self.prefab_stage.is_some() {
            return;
        }
        self.sequencer.prepare(
            scene,
            self.session.revision(),
            &self.timeline_sequences,
            self.assets.as_ref(),
        );
        if let Some(error) = &self.sequencer.error {
            ui.weak(error);
        }
        let Some(prepared) = self.sequencer.prepared.as_mut() else {
            return;
        };
        let owner = &scene.objects[prepared.owner_index];
        let part = &owner.components[prepared.component_index];
        let unlocked = self
            .view_flags
            .get(prepared.owner_index)
            .is_none_or(|flags| !flags.locked);
        let can_edit = enabled && unlocked && self.sequencer.pending_slot.is_none();
        let playhead = self.sequencer.seconds;
        let mut seek = None;
        let mut toggle = false;
        let mut record = None;
        let mut new_track = None;
        if !unlocked {
            self.sequencer.recording = false;
        }
        let recording = self.sequencer.recording;
        let mut slot_answer = None;
        if let Some(asset) = &prepared.file {
            let source = self
                .timeline_files
                .get(asset)
                .map(|file| file.source.as_str());
            let open_scene = self
                .session
                .path()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned());
            file::header(
                ui,
                &mut self.sequencer.uses,
                (asset, source),
                (project_directory(&self.path), open_scene),
                &mut prepared.timeline.duration,
                can_edit,
            );
            if let Some(pending) = &self.sequencer.pending_slot {
                slot_answer = file::slot_prompt(ui, pending);
            }
            if let Some(notice) = &self.sequencer.notice {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
        }
        ui.horizontal_wrapped(|ui| {
            toggle = ui
                .add_enabled(
                    enabled && prepared.timeline.speed > 0.,
                    egui::Button::new(if self.sequencer.last_advance.is_some() {
                        Text::SequencerPause.plain()
                    } else {
                        Text::SequencerPlay.plain()
                    }),
                )
                .clicked();
            if record_button(ui, recording, can_edit).clicked() {
                record = Some(!recording);
            }
            for (forward, label) in [
                (false, Text::SequencerPrevious),
                (true, Text::SequencerNext),
            ] {
                let next = adjacent_timeline_time(&prepared.timeline, playhead as f32, forward);
                if ui
                    .add_enabled(enabled && next.is_some(), egui::Button::new(label.plain()))
                    .clicked()
                {
                    seek = next.map(f64::from);
                }
            }
            ui.label(Text::SequencerElapsed.plain());
            let mut time = playhead;
            if ui
                .add_enabled(
                    enabled,
                    egui::DragValue::new(&mut time)
                        .speed(1. / 60.)
                        .suffix(" s")
                        .range(0.0..=f64::from(prepared.timeline.duration)),
                )
                .changed()
            {
                seek = Some(time);
            }
            if ui.button(Text::SequencerFit.plain()).clicked() {
                self.sequencer.viewport.fit();
            }
            if ui
                .selectable_label(self.sequencer.curves, Text::TimelineCurves.plain())
                .on_hover_text(Text::TimelineCurvesShow.plain())
                .clicked()
            {
                self.sequencer.curves = !self.sequencer.curves;
            }
            new_track = new_track_menu(
                ui,
                &prepared.timeline,
                &scene.objects,
                playhead as f32,
                can_edit,
            );
        });
        if let Some(track) = new_track {
            prepared.timeline.property_tracks.push(track);
        }
        let access = TimelineSheetAccess {
            seek: enabled,
            edit: can_edit,
        };
        let (edit, sheet_focus) = if self.sequencer.curves {
            let edit = curves_view(
                ui,
                &part.id,
                &mut prepared.timeline,
                &scene.objects,
                Some(playhead as f32),
                access,
            );
            (edit, false)
        } else {
            let (edit, _, focus) = docked_timeline_sheet(
                ui,
                &part.id,
                &mut prepared.timeline,
                &scene.objects,
                Some(playhead as f32),
                access,
                &mut self.sequencer.viewport,
            );
            (edit, focus)
        };
        toggle |= sheet_focus
            && enabled
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        match edit {
            Some(PreviewEdit::Seek(_, seconds)) => seek = Some(seconds),
            Some(PreviewEdit::Step(_, key)) => {
                seek = adjacent_timeline_time(
                    &prepared.timeline,
                    playhead as f32,
                    matches!(key, PreviewKey::Next),
                )
                .map(f64::from)
            }
            _ => {}
        }
        // A Timeline file's edit is held while the pointer is down, as a
        // drag of Duration, and written once when it is released.
        let held = ui.input(|input| input.pointer.any_down())
            || super::component_timeline::sheet_drag_active(ui.ctx());
        let file_edit = prepared
            .file
            .as_ref()
            .filter(|_| !held && file::lists_differ(&prepared.timeline, &prepared.shown))
            .map(|_| (owner.id.clone(), part.id.clone(), prepared.timeline.clone()));
        let replacement = if prepared.file.is_none()
            && matches!(&part.kind,Component::Timeline(t) if t!=&prepared.timeline)
        {
            let mut edited = owner.clone();
            edited.components[prepared.component_index].kind =
                Component::Timeline(prepared.timeline.clone());
            Some(edited)
        } else {
            None
        };
        if let Some(edited) = replacement {
            let result = self.session.put_object(self.session.revision(), edited);
            self.sequencer.prepared_revision = None;
            match result {
                Ok(_) => self.refresh(),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if let Some((owner, part, edited)) = file_edit {
            self.write_pane_file_edit(&owner, &part, edited, None);
        }
        match slot_answer {
            Some(true) => {
                if let Some(pending) = self.sequencer.pending_slot.take() {
                    let slot = (pending.slot.clone(), pending.object.clone());
                    self.write_pane_file_edit(
                        &pending.owner,
                        &pending.part,
                        pending.edited,
                        Some(slot),
                    );
                }
            }
            Some(false) => self.sequencer.pending_slot = None,
            None => {}
        }
        if let Some(seconds) = seek {
            self.sequencer.last_advance = None;
            self.sequencer.seek(seconds);
        }
        if let Some(on) = record {
            self.sequencer.recording = on;
            if on {
                self.sequencer.last_advance = None;
            }
            ui.ctx().request_repaint();
        }
        if toggle {
            self.sequencer.toggle_playback(Instant::now());
        }
        if toggle || seek.is_some() {
            ui.ctx().request_repaint();
        }
    }
}

/// The New Track menu: each field a Timeline can key, under its object and
/// component, with a search box. A field that has a track, that its
/// component's current kind or view does not use, or that is not keyable
/// is shown dimmed with the reason. Returns the track picked, holding one
/// key of the field's present value at `playhead`.
fn new_track_menu(
    ui: &mut egui::Ui,
    timeline: &rot_scene::timeline::Timeline,
    objects: &[rot_scene::component_scene::ObjectNode],
    playhead: f32,
    enabled: bool,
) -> Option<rot_scene::timeline_property::TimelinePropertyTrack> {
    use rot_scene::timeline_property::{self as property, TimelinePropertyKey};
    let full = timeline.property_tracks.len() >= rot_scene::timeline::MAX_TIMELINE_TRACKS;
    let mut added = None;
    let menu = ui
        .add_enabled_ui(enabled && !full, |ui| {
            ui.menu_button(Text::SequencerNewTrack.plain(), |ui| {
                let id = egui::Id::unique("sequencer-field-search");
                let mut search: String = ui.data(|data| data.get_temp(id)).unwrap_or_default();
                ui.add(
                    egui::TextEdit::singleline(&mut search)
                        .hint_text(Text::SequencerFieldSearch.plain())
                        .desired_width(260.0),
                )
                .on_hover_text(Text::SequencerFieldSearchHelp.plain());
                let needle = search.trim().to_lowercase();
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        let mut shown = false;
                        for object in objects {
                            for part in &object.components {
                                let kind = property::component_type(&part.kind);
                                let heading = format!(
                                    "{} · {}",
                                    object.name,
                                    crate::scene_editor::component_help::heading(&part.kind)
                                        .plain()
                                );
                                let rows: Vec<_> = property::fields(kind)
                                    .into_iter()
                                    .filter_map(|(field, keyable)| {
                                        let entry = rot_assets::runtime_fields::runtime_field(
                                            kind, &field,
                                        )?;
                                        let text = format!("{heading} {} {field}", entry.label);
                                        (needle.is_empty() || text.to_lowercase().contains(&needle))
                                            .then_some((field, entry.label, keyable))
                                    })
                                    .collect();
                                if rows.is_empty() {
                                    continue;
                                }
                                shown = true;
                                ui.label(egui::RichText::new(&heading).strong());
                                for (field, label, keyable) in rows {
                                    let taken = timeline.property_tracks.iter().any(|track| {
                                        track.component == part.id && track.field == field
                                    });
                                    let present = property::read_field(part, &field);
                                    let reason = match &keyable {
                                        Err(reason) => Some(reason.to_string()),
                                        Ok(_) if taken => {
                                            Some(Text::TimelinePropertyTaken.plain().to_owned())
                                        }
                                        Ok(_) if present.is_none() => {
                                            Some(Text::SequencerFieldUnused.plain().to_owned())
                                        }
                                        Ok(_) => None,
                                    };
                                    let item = ui
                                        .add_enabled(reason.is_none(), egui::Button::new(label))
                                        .on_hover_text(&field)
                                        .on_disabled_hover_text(reason.unwrap_or_default());
                                    if item.clicked() {
                                        if let Some(value) = present {
                                            added = Some(property::TimelinePropertyTrack {
                                                target: object.id.clone(),
                                                component: part.id.clone(),
                                                field: field.clone(),
                                                keys: vec![TimelinePropertyKey {
                                                    time: playhead,
                                                    value,
                                                    ease: Default::default(),
                                                    curve: None,
                                                }],
                                            });
                                        }
                                        ui.close();
                                    }
                                }
                            }
                        }
                        if !shown {
                            ui.weak(Text::SequencerNoFields.plain());
                        }
                    });
                ui.data_mut(|data| data.insert_temp(id, search));
            })
            .response
        })
        .inner;
    menu.on_hover_text(Text::SequencerNewTrackHelp.plain())
        .on_disabled_hover_text(Text::SequencerNewTrackHelp.plain());
    added
}

/// The Record toggle: filled with the red accent while on.
fn record_button(ui: &mut egui::Ui, on: bool, enabled: bool) -> egui::Response {
    let text = egui::RichText::new(Text::SequencerRecord.plain());
    let button = if on {
        egui::Button::selectable(true, text.color(egui::Color32::WHITE))
            .fill(crate::editor_theme::ROT_RED)
    } else {
        egui::Button::selectable(false, text)
    };
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            enabled,
            on,
            Text::SequencerRecord.plain(),
        )
    });
    response
        .on_hover_text(Text::SequencerRecordHelp.plain())
        .on_disabled_hover_text(Text::SequencerRecordHelp.plain())
}

impl ComponentWorkspace {
    /// While Record is on, add or update the key at the playhead for each
    /// object in `edits` whose transform changed and that has a track on the
    /// pinned Timeline, and for each keyable field that changed on an object
    /// in it (adding the field's Property Track when it has none), so the
    /// keys commit with the edit as one Undo step.
    /// The Timeline's own object is merged into its entry when it is in
    /// `edits`. Edits from AI apps never come through here.
    pub(super) fn record_keys(&mut self, edits: &mut Vec<rot_scene::component_scene::ObjectNode>) {
        use rot_scene::timeline_record::RecordedKey;
        self.sequencer.recorded = None;
        if !self.sequencer.recording || edits.is_empty() {
            return;
        }
        let Some(target) = &self.sequencer.target else {
            return;
        };
        let scene = self.session.scene();
        let Some(owner_index) = scene.objects.iter().position(|o| o.id == target.owner) else {
            return;
        };
        if self
            .view_flags
            .get(owner_index)
            .is_some_and(|flags| flags.locked)
        {
            return;
        }
        let merged = edits.iter().position(|o| o.id == target.owner);
        let mut owner = merged.map_or_else(
            || scene.objects[owner_index].clone(),
            |at| edits[at].clone(),
        );
        if owner.components.iter().any(|part| {
            part.id == target.component
                && matches!(&part.kind, Component::Timeline(t) if !t.sequence.is_empty())
        }) {
            let part = target.component.clone();
            self.record_file_keys(&owner, &part, edits);
            return;
        }
        let Some(Component::Timeline(timeline)) = owner
            .components
            .iter_mut()
            .find(|part| part.id == target.component)
            .map(|part| &mut part.kind)
        else {
            return;
        };
        let before: std::collections::HashMap<&str, &rot_scene::component_scene::ObjectNode> =
            scene
                .objects
                .iter()
                .map(|object| (object.id.as_str(), object))
                .collect();
        let time = self.sequencer.seconds as f32;
        let mut changed = false;
        let mut full = Vec::new();
        for edit in edits.iter() {
            let Some(before) = before.get(edit.id.as_str()) else {
                continue;
            };
            // A changed keyable field takes a key on its Property Track too.
            let fields = timeline.record_fields(time, before, edit);
            let pose = timeline.record_pose(&edit.id, time, &before.transform, &edit.transform);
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
        if changed {
            match merged {
                Some(at) => edits[at] = owner,
                None => edits.push(owner),
            }
        }
    }
}

#[path = "component_sequencer_file.rs"]
pub(super) mod file;

#[cfg(test)]
#[path = "component_sequencer_curves_tests.rs"]
mod curves_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::ComponentSession;

    fn fixture() -> (tempfile::TempDir, ComponentWorkspace, String) {
        let scene = ComponentScene::read_json(
            include_bytes!("../../../../examples/content/timeline/lift-and-door.scene.json")
                .as_slice(),
        )
        .unwrap();
        let part = scene
            .objects
            .iter()
            .find(|o| o.id == "director")
            .unwrap()
            .components
            .iter()
            .find(|part| matches!(part.kind, Component::Timeline(_)))
            .unwrap()
            .id
            .clone();
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        (project, editor, part)
    }

    #[test]
    fn sequencer_stays_on_its_owner_and_releases_preview_on_close() {
        let (_project, mut editor, part) = fixture();
        let ctx = egui::Context::default();
        let revision = editor.session.revision();
        editor.open_sequencer("director", &part);
        editor.update_sequencer(&ctx);
        assert!(editor.sequencer.frame().is_some());
        editor.sequencer.seek(1.25);
        editor.select(Some("camera".into()));
        editor.update_sequencer(&ctx);
        assert_eq!(editor.sequencer.target.as_ref().unwrap().component, part);
        assert_eq!(editor.sequencer.seconds, 1.25);
        assert_eq!(editor.session.revision(), revision);
        assert!(!editor.session.is_dirty());
        editor.hide_pane(Pane::Timeline);
        assert!(editor.sequencer.frame().is_none());
        assert!(editor.sequencer.last_advance.is_none());
    }

    #[test]
    fn sequencer_ruler_works_with_sparse_or_locked_view_flags() {
        let (_project, mut editor, part) = fixture();
        use super::super::component_dock::PaneEnv;

        let ctx = egui::Context::default();
        editor.open_sequencer("director", &part);
        editor.update_sequencer(&ctx);
        let revision = editor.session.revision();
        editor.select(Some("camera".into()));
        let id = egui::Id::unique(("docked-timeline-sheet", part.as_str()));
        let mut time = 0.0;
        let mut frame = |editor: &mut ComponentWorkspace, events| {
            time += 0.02;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200.0, 600.0),
                    )),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if let Some(action) = editor.focused_panel_history(ui.ctx(), false) {
                        editor.command_from_ui(ui.ctx(), action);
                    }
                    ui.columns(2, |columns| {
                        let escape_pressed =
                            columns[0].input(|input| input.key_pressed(egui::Key::Escape));
                        editor.inspector_panel(
                            &mut columns[0],
                            PaneEnv {
                                blocked: false,
                                transform_active: false,
                                popup_was_open: false,
                                build_open: false,
                                asset_dialog: false,
                                escape_pressed,
                            },
                        );
                        editor.sequencer_pane(&mut columns[1], false);
                    });
                },
            );
            output.textures_delta.clear();
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let geometry = || {
            ctx.data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect, egui::Rangef)>(id.with("test-geometry"))
            })
            .unwrap()
        };
        frame(&mut editor, vec![]);
        assert!(editor.view_flags.is_empty());
        let (ruler, _, span) = geometry();
        let at = egui::pos2(span.center(), ruler.center().y);
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(at), button(at, true)],
        );
        frame(&mut editor, vec![button(at, false)]);
        assert!((editor.sequencer.seconds - 3.0).abs() < 0.001);

        // The Inspector paints first. Escape still belongs to the Timeline
        // while it holds a mark, and releasing the pointer must not commit.
        let (_, lanes, span) = geometry();
        let key = egui::pos2(
            span.min,
            lanes.top() + crate::ui_kit::tokens::ROW_HEIGHT * 0.5,
        );
        let moved = key + egui::vec2(70.0, 0.0);
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(key), button(key, true)],
        );
        frame(&mut editor, vec![egui::Event::PointerMoved(moved)]);
        assert!(super::super::component_timeline::sheet_drag_active(&ctx));
        frame(
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        frame(&mut editor, vec![button(moved, false)]);
        assert_eq!(
            editor.session.revision(),
            revision,
            "Escape discards the drag"
        );

        // A completed drag still focuses the sheet. Its shared Undo and
        // Redo chords must work without giving focus to another panel.
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(key), button(key, true)],
        );
        frame(&mut editor, vec![egui::Event::PointerMoved(moved)]);
        frame(&mut editor, vec![button(moved, false)]);
        assert!(editor.session.is_dirty());
        assert!(editor.sequencer.sheet_has_focus(&ctx));
        let history_key = |redo| {
            let modifiers = egui::Modifiers::CTRL
                | egui::Modifiers::COMMAND
                | if redo {
                    egui::Modifiers::SHIFT
                } else {
                    egui::Modifiers::NONE
                };
            [true, false]
                .map(|pressed| egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
                .to_vec()
        };
        frame(&mut editor, history_key(false));
        assert!(!editor.session.is_dirty());
        frame(&mut editor, history_key(true));
        assert!(editor.session.is_dirty());
        frame(&mut editor, history_key(false));
        assert!(!editor.session.is_dirty());

        let revision = editor.session.revision();
        editor.scene_view.locked.insert("director".into());
        editor.refresh_view();
        frame(&mut editor, vec![]);
        let (ruler, lanes, span) = geometry();
        let at = egui::pos2(egui::lerp(span.min..=span.max, 0.75), ruler.center().y);
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(at), button(at, true)],
        );
        frame(&mut editor, vec![button(at, false)]);
        assert!((editor.sequencer.seconds - 4.5).abs() < 0.001);

        let key = egui::pos2(
            span.min,
            lanes.top() + crate::ui_kit::tokens::ROW_HEIGHT * 0.5,
        );
        let moved = key + egui::vec2(70.0, 0.0);
        frame(
            &mut editor,
            vec![egui::Event::PointerMoved(key), button(key, true)],
        );
        frame(&mut editor, vec![egui::Event::PointerMoved(moved)]);
        frame(&mut editor, vec![button(moved, false)]);
        assert_eq!(editor.session.revision(), revision);
        assert!(!editor.session.is_dirty());
    }

    #[test]
    fn sequencer_advances_from_wall_time_and_pauses_at_the_last_frame() {
        let (_project, mut editor, part) = fixture();
        editor.open_sequencer("director", &part);
        editor.update_sequencer(&egui::Context::default());
        let transport = &mut editor.sequencer;
        let start = Instant::now();
        transport.toggle_playback(start);
        transport.advance(start + Duration::from_millis(6250));
        assert_eq!(transport.seconds, 0.25);
        transport.toggle_playback(start + Duration::from_millis(6250));
        transport.advance(start + Duration::from_secs(10));
        assert_eq!(transport.seconds, 0.25);
        transport.prepared.as_mut().unwrap().timeline.looping = false;
        transport.toggle_playback(start + Duration::from_secs(11));
        transport.advance(start + Duration::from_secs(22));
        assert_eq!(transport.seconds, 6.);
        assert!(transport.last_advance.is_none());
        transport.toggle_playback(start + Duration::from_secs(23));
        assert_eq!(transport.seconds, 0.);
    }
}
