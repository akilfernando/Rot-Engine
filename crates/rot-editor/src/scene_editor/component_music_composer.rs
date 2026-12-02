//! Project score authoring. Draft history is local to the composer, and
//! publication is guarded by the originally loaded score digest.
#[path = "component_music_roll.rs"]
mod roll;

use super::ComponentWorkspace;
use crate::{editor_theme, scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{
    music::{self, ExportKind, ExportReceipt, Instrument, Note, Pattern, Score, ScoreDocument},
    AssetKind, AssetStatus, AssetStore, ResolvedSound,
};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};

const HISTORY_LIMIT: usize = 24;

#[derive(Default)]
pub(super) struct Composer {
    open: bool,
    ids: Vec<String>,
    draft: Option<Draft>,
    confirm: Option<Leave>,
    conflict: bool,
    error: Option<String>,
    player: rot_app::audio::Audition,
    preview: Option<Job<Arc<ResolvedSound>>>,
    export: Option<Job<(String, ExportKind, ExportReceipt)>>,
    importing: Option<(ExportReceipt, Instant)>,
    sound_asset: Option<String>,
    sound_receipt: Option<ExportReceipt>,
    midi_receipt: Option<ExportReceipt>,
}

struct Draft {
    id: String,
    digest: Option<String>,
    saved: Option<Score>,
    dirty: bool,
    score: Score,
    undo: Vec<Score>,
    redo: Vec<Score>,
    pattern: usize,
    occurrence: Option<usize>,
    cursor: roll::Cursor,
    duration: u8,
    velocity: u8,
    sound: String,
    midi: String,
}

impl Draft {
    fn new(id: String) -> Self {
        Self {
            sound: id.clone(),
            midi: id.clone(),
            id,
            digest: None,
            saved: None,
            dirty: true,
            score: Score::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            pattern: 0,
            occurrence: Some(0),
            cursor: Default::default(),
            duration: 1,
            velocity: 96,
        }
    }

    fn loaded(document: ScoreDocument) -> Self {
        let mut draft = Self::new(document.id.clone());
        draft.mark_saved(document);
        draft
    }

    fn mark_saved(&mut self, document: ScoreDocument) {
        self.score = document.score;
        self.saved = Some(self.score.clone());
        self.dirty = false;
        self.digest = Some(document.digest);
        self.clamp_selection();
    }

    fn dirty(&self) -> bool {
        self.dirty
    }

    fn update_dirty(&mut self) {
        self.dirty = self.saved.as_ref() != Some(&self.score);
    }

    fn edit(&mut self, change: impl FnOnce(&mut Score)) -> Result<bool, String> {
        let mut candidate = self.score.clone();
        change(&mut candidate);
        if candidate == self.score {
            return Ok(false);
        }
        candidate.compile()?;
        let previous = std::mem::replace(&mut self.score, candidate);
        push_history(&mut self.undo, previous);
        self.redo.clear();
        self.update_dirty();
        self.clamp_selection();
        Ok(true)
    }

    fn history(&mut self, redo: bool) -> bool {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(score) = from.pop() else {
            return false;
        };
        push_history(to, std::mem::replace(&mut self.score, score));
        self.update_dirty();
        self.clamp_selection();
        true
    }

    fn clamp_selection(&mut self) {
        self.pattern = self
            .pattern
            .min(self.score.patterns.len().saturating_sub(1));
        self.occurrence = self.occurrence.and_then(|index| {
            (!self.score.arrangement.is_empty())
                .then(|| index.min(self.score.arrangement.len() - 1))
        });
    }

    fn toggle_note(&mut self) -> Result<bool, String> {
        let pattern = self.pattern;
        let Some(current) = self.score.patterns.get(pattern) else {
            return Ok(false);
        };
        let existing = self.cursor.note(current);
        let note = Note {
            pitch: self.cursor.pitch,
            start: self.cursor.step,
            duration: self.duration.min(music::STEPS_PER_BAR - self.cursor.step),
            velocity: self.velocity,
        };
        self.edit(|score| {
            let notes = &mut score.patterns[pattern].notes;
            if let Some(index) = existing {
                notes.remove(index);
            } else {
                notes.push(note);
            }
        })
    }
}

fn push_history(history: &mut Vec<Score>, previous: Score) {
    if history.len() == HISTORY_LIMIT {
        history.remove(0);
    }
    history.push(previous);
}

#[derive(Clone)]
enum Leave {
    Close,
    EditorClose,
    New,
    Open(String),
}

struct Job<T> {
    active: Arc<AtomicBool>,
    result: mpsc::Receiver<Result<T, String>>,
}

impl<T: Send + 'static> Job<T> {
    fn start(
        name: &str,
        ctx: &egui::Context,
        task: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        let active = Arc::new(AtomicBool::new(true));
        let work_active = Arc::clone(&active);
        let (send, result) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let outcome = task(&work_active);
                let _ = send.send(outcome);
                ctx.request_repaint();
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { active, result })
    }

    fn cancel(&self) {
        self.active.store(false, Ordering::Release);
    }

    fn take(job: &mut Option<Self>) -> Option<(bool, Result<T, String>)> {
        let pending = job.as_ref()?;
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("The music worker stopped.".into()),
        };
        let active = pending.active.load(Ordering::Acquire);
        *job = None;
        Some((active, result))
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

impl Composer {
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    fn open(&mut self, root: &Path) {
        self.open = true;
        self.scan(root);
    }

    fn scan(&mut self, root: &Path) {
        match music::list_scores(root) {
            Ok(ids) => self.ids = ids,
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn stop(&mut self) {
        if let Some(job) = &self.preview {
            job.cancel();
        }
        self.player.stop();
    }

    fn preview(&mut self, ctx: &egui::Context) {
        let Some(score) = self.draft.as_ref().map(|draft| draft.score.clone()) else {
            return;
        };
        match Job::start("rot-music-preview", ctx, move |active| {
            score.compile()?.audition(|| active.load(Ordering::Acquire))
        }) {
            Ok(job) => self.preview = Some(job),
            Err(error) => self.error = Some(error),
        }
    }

    fn output(&mut self, root: &Path, kind: ExportKind, ctx: &egui::Context) {
        let Some(draft) = &self.draft else { return };
        let Some(digest) = draft.digest.clone() else {
            return;
        };
        let id = draft.id.clone();
        let output = output_id(draft, kind).to_owned();
        let project = match super::super::project_startup::ProjectDirectory::capture(root) {
            Ok(project) => project,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };
        let root = root.to_path_buf();
        match Job::start("rot-music-export", ctx, move |active| {
            let receipt = music::publish_export_if(
                &root,
                &id,
                &digest,
                kind,
                &output,
                || active.load(Ordering::Acquire),
                || project.verify().is_ok(),
            )?;
            Ok((id, kind, receipt))
        }) {
            Ok(job) => self.export = Some(job),
            Err(error) => self.error = Some(error),
        }
    }

    /// Returns true when the watcher should refresh after a written WAV.
    fn poll(&mut self, ctx: &egui::Context, playing: bool, assets: Option<&AssetStore>) -> bool {
        if playing {
            self.stop();
        }
        if let Some(Err(error)) = self.player.poll() {
            if self.open {
                self.error = Some(error);
            }
        }
        if let Some((true, result)) = Job::take(&mut self.preview) {
            if !playing && self.open {
                let wake = ctx.clone();
                if let Err(error) =
                    result.and_then(|clip| self.player.play(clip, move || wake.request_repaint()))
                {
                    self.error = Some(error);
                }
            }
        }

        let mut refresh = false;
        if let Some((true, result)) = Job::take(&mut self.export) {
            match result {
                Ok((id, kind, receipt)) => {
                    if kind == ExportKind::Sound {
                        refresh = true;
                    }
                    if self.draft.as_ref().is_some_and(|draft| draft.id == id) {
                        self.accept_export(kind, receipt);
                    }
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some((receipt, started)) = &self.importing {
            if let Some(id) = assets.and_then(|assets| rendered_sound_id(assets, receipt)) {
                self.sound_asset = Some(id.to_owned());
                self.importing = None;
            } else if started.elapsed() > Duration::from_secs(10) {
                self.error = Some(format!(
                    "{} was written. Check its import status in Assets.",
                    receipt.source
                ));
                self.importing = None;
            } else {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
        refresh
    }

    fn accept_export(&mut self, kind: ExportKind, receipt: ExportReceipt) {
        match kind {
            ExportKind::Sound => {
                self.importing = Some((receipt.clone(), Instant::now()));
                self.sound_receipt = Some(receipt);
                self.sound_asset = None;
            }
            ExportKind::Midi => self.midi_receipt = Some(receipt),
        }
    }

    fn inspect_export(&mut self, root: &Path, kind: ExportKind) {
        let Some(draft) = &self.draft else { return };
        match kind {
            ExportKind::Sound => {
                self.sound_receipt = None;
                self.importing = None;
                self.sound_asset = None;
            }
            ExportKind::Midi => self.midi_receipt = None,
        }
        match music::inspect_export(root, &draft.id, kind, output_id(draft, kind)) {
            Ok(Some(receipt)) => self.accept_export(kind, receipt),
            Ok(None) => {}
            Err(error) => self.error = Some(error),
        }
    }

    fn load(&mut self, root: &Path, id: &str) {
        match music::load_score(root, id) {
            Ok(document) => {
                self.draft = Some(Draft::loaded(document));
                self.conflict = false;
                self.inspect_export(root, ExportKind::Sound);
                self.inspect_export(root, ExportKind::Midi);
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn save(&mut self, root: &Path) {
        let Some(draft) = &mut self.draft else { return };
        let old_id = draft.id.clone();
        match music::save_score(root, &draft.id, &draft.score, draft.digest.as_deref()) {
            Ok(document) => {
                draft.mark_saved(document);
                self.error = None;
                self.conflict = false;
                if !self.ids.contains(&old_id) {
                    self.scan(root);
                }
            }
            Err(error) => {
                self.conflict = error == music::STALE_SCORE;
                self.error = Some(error);
            }
        }
    }

    fn request_leave(&mut self, root: &Path, leave: Leave) -> bool {
        self.stop();
        if self.draft.as_ref().is_some_and(Draft::dirty) {
            self.confirm = Some(leave);
            return false;
        }
        self.leave(root, leave)
    }

    /// True when the native editor window should resume closing.
    fn leave(&mut self, root: &Path, leave: Leave) -> bool {
        self.stop();
        self.confirm = None;
        self.conflict = false;
        self.error = None;
        match leave {
            Leave::Close | Leave::EditorClose => {
                self.open = false;
                self.draft = None;
            }
            Leave::New => {
                let id = std::iter::once("score".to_owned())
                    .chain((2..).map(|n| format!("score-{n}")))
                    .find(|id| !self.ids.contains(id))
                    .expect("finite score list");
                self.draft = Some(Draft::new(id));
                self.importing = None;
                self.sound_receipt = None;
                self.midi_receipt = None;
                self.sound_asset = None;
            }
            Leave::Open(ref id) => self.load(root, id),
        }
        matches!(leave, Leave::EditorClose)
    }

    fn show(
        &mut self,
        root: &Path,
        ctx: &egui::Context,
        workspace: &crate::workspace::Workspace,
        playing: bool,
    ) -> bool {
        if !self.open {
            return false;
        }
        let choosing = self.confirm.is_some() || self.conflict;
        let escape = !component_field::owns_input(ctx)
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if !choosing && !component_field::owns_input(ctx) {
            if let Some(action) = workspace.history_shortcut(ctx) {
                if self
                    .draft
                    .as_mut()
                    .is_some_and(|draft| draft.history(action == crate::workspace::Action::Redo))
                {
                    self.stop();
                }
            }
        }
        let mut action = None;
        egui::Modal::new(egui::Id::unique("music-composer"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                let screen = ctx.content_rect();
                ui.set_width((screen.width() - 64.0).clamp(330.0, 880.0));
                ui.horizontal(|ui| {
                    ui.heading(Text::LabelMusicComposer.plain());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::button(ui, "Close").clicked() {
                            action = Some(UiAction::Leave(Leave::Close));
                        }
                    });
                });
                if self.confirm.is_some() {
                    ui.label("Discard unsaved changes to this score?");
                    ui.horizontal(|ui| {
                        if ui_kit::button(ui, "Keep Editing").clicked() {
                            action = Some(UiAction::Cancel);
                        }
                        if ui_kit::button(ui, "Discard Changes").clicked() {
                            action = Some(UiAction::Discard);
                        }
                    });
                } else if self.conflict {
                    ui.label("The saved score changed. Reload it or keep editing this draft.");
                    ui.horizontal(|ui| {
                        if ui_kit::button(ui, "Keep Editing").clicked() {
                            action = Some(UiAction::Cancel);
                        }
                        if ui_kit::button(ui, "Reload Score").clicked() {
                            action = Some(UiAction::Reload);
                        }
                    });
                } else {
                    let content_height = (screen.height() - 130.0).clamp(120.0, 694.0);
                    // A freshly opened composer can be only one row high. Give
                    // the score viewport room even before egui measures that
                    // larger modal on the next frame.
                    let minimum = if self.draft.is_some() {
                        content_height
                    } else {
                        0.0
                    };
                    ui_kit::visible_scrollbar(
                        ui,
                        egui::ScrollArea::vertical()
                            .min_scrolled_height(minimum)
                            .max_height(content_height)
                            .auto_shrink([false, true]),
                        |ui| self.controls(ui, playing, &mut action),
                    );
                }
                if let Some(error) = &self.error {
                    ui_kit::status_error(ui, error);
                }
            });
        if escape {
            action = Some(if choosing {
                UiAction::Cancel
            } else {
                UiAction::Leave(Leave::Close)
            });
        }
        self.apply_ui(root, ctx, action)
    }

    fn apply_ui(&mut self, root: &Path, ctx: &egui::Context, action: Option<UiAction>) -> bool {
        let Some(action) = action else { return false };
        ctx.request_repaint();
        match action {
            UiAction::Leave(leave) => return self.request_leave(root, leave),
            UiAction::Discard => {
                if let Some(leave) = self.confirm.take() {
                    return self.leave(root, leave);
                }
            }
            UiAction::Cancel => {
                self.confirm = None;
                self.conflict = false;
            }
            UiAction::Reload => {
                if let Some(id) = self.draft.as_ref().map(|draft| draft.id.clone()) {
                    self.load(root, &id);
                }
            }
            UiAction::Save => self.save(root),
            UiAction::Preview => self.preview(ctx),
            UiAction::Stop => self.stop(),
            UiAction::Output(kind) => self.output(root, kind, ctx),
            UiAction::Inspect(kind) => self.inspect_export(root, kind),
            UiAction::Refresh => self.scan(root),
        }
        false
    }
}

enum UiAction {
    Leave(Leave),
    Discard,
    Cancel,
    Reload,
    Save,
    Preview,
    Stop,
    Output(ExportKind),
    Inspect(ExportKind),
    Refresh,
}

fn output_id(draft: &Draft, kind: ExportKind) -> &str {
    match kind {
        ExportKind::Sound => &draft.sound,
        ExportKind::Midi => &draft.midi,
    }
}

impl Composer {
    fn controls(&mut self, ui: &mut egui::Ui, playing: bool, action: &mut Option<UiAction>) {
        self.file_controls(ui, action);
        let Some(draft) = &mut self.draft else { return };
        let (tempo, patch) = score_controls(ui, draft);
        let music_change = (|| {
            let mut changed = false;
            if tempo != draft.score.tempo_bpm || patch != draft.score.instrument {
                changed |= draft.edit(|score| {
                    score.tempo_bpm = tempo;
                    score.instrument = patch;
                })?;
            }
            changed |= pattern_controls(ui, draft)?;
            if let Some(pattern) = draft.score.patterns.get(draft.pattern) {
                let activate = roll::show(ui, pattern, &mut draft.cursor);
                if activate {
                    changed |= draft.toggle_note()?;
                }
                changed |= note_controls(ui, draft)?;
            }
            ui.separator();
            changed |= arrangement_controls(ui, draft)?;
            Ok::<_, String>(changed)
        })();
        match music_change {
            Ok(true) => {
                self.error = None;
                self.stop();
            }
            Err(error) => self.error = Some(error),
            Ok(false) => {}
        }
        ui.separator();
        self.output_controls(ui, playing, action);
    }

    fn file_controls(&mut self, ui: &mut egui::Ui, action: &mut Option<UiAction>) {
        let mut history = None;
        ui.horizontal_wrapped(|ui| {
            if ui_kit::button(ui, "New").clicked() {
                *action = Some(UiAction::Leave(Leave::New));
            }
            picker(ui, "music-open", "Open", |ui| {
                for id in &self.ids {
                    if ui.selectable_label(false, id).clicked() {
                        *action = Some(UiAction::Leave(Leave::Open(id.clone())));
                        return true;
                    }
                }
                if ui_kit::button(ui, "Refresh Scores").clicked() {
                    *action = Some(UiAction::Refresh);
                }
                false
            });
            if let Some(draft) = &mut self.draft {
                if ui
                    .add_enabled(draft.dirty(), egui::Button::new("Save"))
                    .clicked()
                {
                    *action = Some(UiAction::Save);
                }
                if ui
                    .add_enabled(!draft.undo.is_empty(), egui::Button::new("Undo"))
                    .clicked()
                {
                    history = Some(false);
                }
                if ui
                    .add_enabled(!draft.redo.is_empty(), egui::Button::new("Redo"))
                    .clicked()
                {
                    history = Some(true);
                }
                if draft.digest.is_none() {
                    let score_label = ui.label("Score ID");
                    ui.push_id("music-score-id", |ui| {
                        let old = draft.id.clone();
                        component_field::text(ui, &mut draft.id, |field| {
                            field.desired_width(125.0)
                        })
                        .labelled_by(score_label.id);
                        if draft.id != old {
                            draft.sound.clone_from(&draft.id);
                            draft.midi.clone_from(&draft.id);
                        }
                    });
                } else {
                    let marker = if draft.dirty() { " *" } else { "" };
                    ui.strong(format!("{}{marker}", draft.id));
                }
            }
        });
        if let Some(redo) = history {
            if self.draft.as_mut().is_some_and(|draft| draft.history(redo)) {
                self.error = None;
                self.stop();
            }
        }
    }

    fn output_controls(&mut self, ui: &mut egui::Ui, playing: bool, action: &mut Option<UiAction>) {
        let Some(draft) = &mut self.draft else { return };
        let preview_pending = self.preview.is_some();
        let previewing = self.player.active();
        let export_ready = !draft.dirty() && self.export.is_none();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !playing && !preview_pending && !previewing,
                    egui::Button::new("Play"),
                )
                .clicked()
            {
                *action = Some(UiAction::Preview);
            }
            if ui
                .add_enabled(preview_pending || previewing, egui::Button::new("Stop"))
                .clicked()
            {
                *action = Some(UiAction::Stop);
            }
            if preview_pending {
                ui.label("Preparing preview…");
            } else if previewing {
                ui.label("Playing score");
            }
        });
        for (kind, field, label) in [
            (ExportKind::Sound, &mut draft.sound, "Render Sound"),
            (ExportKind::Midi, &mut draft.midi, "Export MIDI"),
        ] {
            ui.horizontal_wrapped(|ui| {
                let prefix = if kind == ExportKind::Sound {
                    "Assets/"
                } else {
                    "Music/"
                };
                let suffix = if kind == ExportKind::Sound {
                    ".wav"
                } else {
                    ".mid"
                };
                let output_label = ui.label(prefix);
                let old = field.clone();
                ui.push_id(label, |ui| {
                    component_field::text(ui, field, |edit| {
                        edit.desired_width(130.0).hint_text("Output ID")
                    })
                    .labelled_by(output_label.id);
                });
                ui.label(suffix);
                if *field != old {
                    *action = Some(UiAction::Inspect(kind));
                }
                if ui
                    .add_enabled(export_ready && !field.is_empty(), egui::Button::new(label))
                    .on_disabled_hover_text(if self.export.is_some() {
                        "An export is running."
                    } else {
                        "Save the score before exporting."
                    })
                    .clicked()
                {
                    *action = Some(UiAction::Output(kind));
                }
                match kind {
                    ExportKind::Sound => {
                        if let Some(receipt) = &self.sound_receipt {
                            let rendered = render_status(draft.digest.as_deref(), receipt);
                            if let Some(asset) = &self.sound_asset {
                                ui.label(format!("{rendered} · Sound ID {asset}"));
                            } else if self.importing.is_some() {
                                ui.label(format!("{rendered} · Importing…"));
                            } else {
                                ui.label(rendered);
                            }
                        }
                    }
                    ExportKind::Midi => {
                        if let Some(receipt) = &self.midi_receipt {
                            ui.label(render_status(draft.digest.as_deref(), receipt));
                        }
                    }
                }
            });
        }
        if self.export.is_some() {
            ui.label("Export in progress…");
        }
    }
}

/// The asset watcher has accepted the exact WAV produced by the score worker.
pub(in crate::scene_editor) fn rendered_sound_id<'a>(
    assets: &'a AssetStore,
    receipt: &ExportReceipt,
) -> Option<&'a str> {
    assets
        .infos()
        .find(|info| {
            info.source == receipt.source
                && info.kind == AssetKind::Sound
                && info.status == AssetStatus::Ready
                && info.hash.as_deref() == Some(&receipt.output_digest)
        })
        .map(|info| info.id.as_str())
}

fn render_status(current: Option<&str>, receipt: &ExportReceipt) -> String {
    let short: String = receipt.score_digest.chars().take(8).collect();
    if current == Some(&receipt.score_digest) {
        format!("Saved revision {short}")
    } else {
        format!("Older revision {short}")
    }
}

fn score_controls(ui: &mut egui::Ui, draft: &Draft) -> (f64, Instrument) {
    let mut tempo = draft.score.tempo_bpm;
    let mut patch = draft.score.instrument;
    ui.horizontal_wrapped(|ui| {
        ui.vertical(|ui| {
            let label = ui.label(Text::MusicTempo.plain());
            component_field::number(ui, &mut tempo, Text::MusicTempo, 1.0, 1.0..=f64::MAX)
                .labelled_by(label.id);
        });
        ui.vertical(|ui| {
            ui.label("Instrument");
            picker(ui, "music-instrument", instrument_name(patch), |ui| {
                [Instrument::Pulse, Instrument::Saw]
                    .into_iter()
                    .any(|item| {
                        ui.selectable_value(&mut patch, item, instrument_name(item))
                            .clicked()
                    })
            });
        });
    });
    (tempo, patch)
}

fn picker(ui: &mut egui::Ui, id: &str, label: &str, contents: impl FnOnce(&mut egui::Ui) -> bool) {
    let focus = crate::scene_editor::combo_focus::ComboFocus::capture(ui, id);
    let response = egui::ComboBox::from_id_salt(id)
        .selected_text(label)
        .show_ui(ui, |ui| {
            let selected = contents(ui);
            if selected {
                ui.close();
            }
            selected
        });
    focus.restore(ui, &response.response, response.inner == Some(true));
}

fn instrument_name(instrument: Instrument) -> &'static str {
    match instrument {
        Instrument::Pulse => "Pulse Lead",
        Instrument::Saw => "Saw Lead",
    }
}

fn pattern_controls(ui: &mut egui::Ui, draft: &mut Draft) -> Result<bool, String> {
    let mut add = false;
    let mut remove = false;
    let mut rename = None;
    ui.horizontal_wrapped(|ui| {
        ui.strong("Pattern");
        let current = draft
            .score
            .patterns
            .get(draft.pattern)
            .map_or("Choose Pattern", |p| p.name.as_str());
        picker(ui, "music-pattern", current, |ui| {
            draft
                .score
                .patterns
                .iter()
                .enumerate()
                .any(|(index, pattern)| {
                    ui.selectable_value(&mut draft.pattern, index, &pattern.name)
                        .clicked()
                })
        });
        add = ui_kit::button(ui, "Add Pattern").clicked();
        if let Some(pattern) = draft.score.patterns.get(draft.pattern) {
            remove = ui_kit::button(ui, "Delete Pattern")
                .on_hover_text(
                    "Delete this pattern after removing its occurrences from the arrangement.",
                )
                .clicked();
            let mut name = pattern.name.clone();
            let name_label = ui.label("Name");
            ui.push_id(("pattern-name", &pattern.id), |ui| {
                component_field::text(ui, &mut name, |edit| edit.desired_width(105.0))
                    .labelled_by(name_label.id);
            });
            if name != pattern.name {
                rename = Some(name);
            }
            if ui_kit::button(ui, "Octave Down").clicked() {
                draft.cursor.change_octave(false);
            }
            if ui_kit::button(ui, "Octave Up").clicked() {
                draft.cursor.change_octave(true);
            }
        }
    });
    if add {
        let (id, name) = (1..)
            .map(|index| (format!("pattern-{index}"), format!("Pattern {index}")))
            .find(|(id, _)| !draft.score.patterns.iter().any(|pattern| pattern.id == *id))
            .expect("finite pattern list");
        let index = draft.score.patterns.len();
        let changed = draft.edit(|score| {
            score.patterns.push(Pattern {
                id,
                name,
                notes: Vec::new(),
            })
        })?;
        draft.pattern = index;
        return Ok(changed);
    }
    let index = draft.pattern;
    if remove {
        return draft.edit(|score| {
            score.patterns.remove(index);
        });
    }
    if let Some(name) = rename {
        return draft.edit(|score| score.patterns[index].name = name);
    }
    Ok(false)
}

fn note_controls(ui: &mut egui::Ui, draft: &mut Draft) -> Result<bool, String> {
    let index = draft.pattern;
    let note_index = draft.cursor.note(&draft.score.patterns[index]);
    let note = note_index.map(|note| &draft.score.patterns[index].notes[note]);
    let mut duration = i32::from(note.map_or(draft.duration, |note| note.duration));
    let mut velocity = i32::from(note.map_or(draft.velocity, |note| note.velocity));
    let start = note.map_or(draft.cursor.step, |note| note.start);
    let mut remove = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(draft.cursor.caption());
        ui.push_id(
            ("note-fields", index, draft.cursor.pitch, draft.cursor.step),
            |ui| {
                let duration_label = ui.label(Text::MusicDuration.plain());
                component_field::number(
                    ui,
                    &mut duration,
                    Text::MusicDuration,
                    1.0,
                    1..=i32::from(music::STEPS_PER_BAR - start),
                )
                .labelled_by(duration_label.id);
                let velocity_label = ui.label(Text::MusicVelocity.plain());
                component_field::number(ui, &mut velocity, Text::MusicVelocity, 1.0, 1..=127)
                    .labelled_by(velocity_label.id);
            },
        );
        remove = ui
            .add_enabled(note_index.is_some(), egui::Button::new("Remove Note"))
            .clicked();
    });
    if remove {
        return draft.toggle_note();
    }
    let (duration, velocity) = (duration as u8, velocity as u8);
    if let Some(note) = note_index {
        let existing = &draft.score.patterns[index].notes[note];
        if duration == existing.duration && velocity == existing.velocity {
            return Ok(false);
        }
        draft.edit(|score| {
            let note = &mut score.patterns[index].notes[note];
            note.duration = duration;
            note.velocity = velocity;
        })
    } else {
        draft.duration = duration;
        draft.velocity = velocity;
        Ok(false)
    }
}

fn arrangement_controls(ui: &mut egui::Ui, draft: &mut Draft) -> Result<bool, String> {
    enum Change {
        Add(String),
        Remove(usize),
        Move(usize, usize),
    }
    let mut change = None;
    let count = draft.score.arrangement.len();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Arrangement");
        if let Some(pattern) = draft.score.patterns.get(draft.pattern) {
            if ui_kit::button(ui, "Add to Arrangement").clicked() {
                change = Some(Change::Add(pattern.id.clone()));
            }
        }
        if let Some(index) = draft.occurrence {
            if ui
                .add_enabled(index > 0, egui::Button::new("Move Earlier"))
                .clicked()
            {
                change = Some(Change::Move(index, index - 1));
            }
            if ui
                .add_enabled(index + 1 < count, egui::Button::new("Move Later"))
                .clicked()
            {
                change = Some(Change::Move(index, index + 1));
            }
            if ui_kit::button(ui, "Remove Occurrence").clicked() {
                change = Some(Change::Remove(index));
            }
        }
    });
    ui_kit::visible_scrollbar(
        ui,
        egui::ScrollArea::horizontal()
            .id_salt("music-arrangement")
            .auto_shrink([false, true]),
        |ui| {
            ui.horizontal(|ui| {
                for (index, id) in draft.score.arrangement.iter().enumerate() {
                    let name = draft
                        .score
                        .patterns
                        .iter()
                        .find(|pattern| &pattern.id == id)
                        .map_or(id.as_str(), |pattern| &pattern.name);
                    ui.selectable_value(
                        &mut draft.occurrence,
                        Some(index),
                        format!("{} · {name}", index + 1),
                    );
                }
            });
        },
    );
    match change {
        Some(Change::Add(id)) => {
            let changed = draft.edit(|score| score.arrangement.push(id))?;
            draft.occurrence = Some(count);
            Ok(changed)
        }
        Some(Change::Remove(index)) => draft.edit(|score| {
            score.arrangement.remove(index);
        }),
        Some(Change::Move(index, destination)) => {
            let changed = draft.edit(|score| score.arrangement.swap(index, destination))?;
            draft.occurrence = Some(destination);
            Ok(changed)
        }
        None => Ok(false),
    }
}

impl ComponentWorkspace {
    pub(super) fn open_music_composer(&mut self) {
        self.sound_audition.stop();
        self.music_composer
            .open(super::project_directory(&self.path));
    }

    pub(super) fn show_music_composer(&mut self, ctx: &egui::Context) {
        if self.music_composer.show(
            super::project_directory(&self.path),
            ctx,
            &self.workspace,
            self.runtime.in_play_mode(),
        ) {
            self.request_exit(false);
        }
    }

    pub(super) fn defer_music_composer_close(&mut self, ctx: &egui::Context) -> bool {
        if !self.music_composer.is_open() || !ctx.input(|input| input.viewport().close_requested())
        {
            return false;
        }
        if self
            .music_composer
            .request_leave(super::project_directory(&self.path), Leave::EditorClose)
        {
            return false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        true
    }

    pub(super) fn poll_music_composer(&mut self, ctx: &egui::Context) {
        let refresh =
            self.music_composer
                .poll(ctx, self.runtime.in_play_mode(), self.assets.as_ref());
        #[cfg(any(target_os = "linux", windows))]
        if refresh {
            if let Some(watcher) = &self.asset_watcher {
                let _ = watcher.refresh();
            }
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        let _ = refresh;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_score_preserves_draft_on_conflict_and_reloads_explicitly() {
        let root = tempfile::tempdir().unwrap();
        let mut composer = Composer::default();
        composer.open(root.path());
        assert!(!composer.request_leave(root.path(), Leave::New));
        let draft = composer.draft.as_mut().unwrap();
        assert!(draft.toggle_note().unwrap());
        let note = draft.score.patterns[0].notes[0];
        assert_eq!(
            (note.pitch, note.start, note.duration, note.velocity),
            (69, 0, 1, 96)
        );
        assert!(draft.history(false));
        assert!(draft.score.patterns[0].notes.is_empty());
        assert!(draft.history(true));
        composer.save(root.path());
        let draft = composer.draft.as_mut().unwrap();
        assert!(!draft.dirty());
        assert!(draft
            .edit(|score| {
                score.instrument = Instrument::Saw;
                score.patterns[0].notes[0].duration = 3;
                score.arrangement.push("a".into());
            })
            .unwrap());
        let document = music::load_score(root.path(), "score").unwrap();
        let mut changed = document.score;
        changed.tempo_bpm = 100.0;
        music::save_score(root.path(), "score", &changed, Some(&document.digest)).unwrap();
        composer.save(root.path());
        assert!(composer.conflict);
        assert_eq!(
            composer.draft.as_ref().unwrap().score.instrument,
            Instrument::Saw
        );
        assert_eq!(
            music::load_score(root.path(), "score").unwrap().score,
            changed
        );
        composer.apply_ui(
            root.path(),
            &egui::Context::default(),
            Some(UiAction::Reload),
        );
        assert!(!composer.conflict);
        let reopened = composer.draft.as_ref().unwrap();
        assert!(!reopened.dirty());
        assert_eq!(reopened.score, changed);
    }

    #[test]
    fn native_render_reimports_the_same_sound_and_exports_midi() {
        use std::{collections::BTreeSet, path::PathBuf};

        let root = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut composer = Composer::default();
        composer.open(root.path());
        composer.request_leave(root.path(), Leave::New);
        composer.draft.as_mut().unwrap().toggle_note().unwrap();
        composer.save(root.path());
        let mut store = AssetStore::open(root.path()).unwrap();
        let wait = |composer: &mut Composer, kind: ExportKind| {
            composer.output(root.path(), kind, &ctx);
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut refresh = false;
            while composer.export.is_some() {
                refresh |= composer.poll(&ctx, false, None);
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(composer.error, None);
            assert_eq!(refresh, kind == ExportKind::Sound);
        };
        let changed = BTreeSet::from([PathBuf::from("Assets/score.wav")]);
        let reimport = |composer: &mut Composer, store: &mut AssetStore| {
            assert!(store.reconcile_project_files(&changed, || true).is_empty());
            composer.poll(&ctx, false, Some(store));
            composer.sound_asset.clone().expect("accepted Sound")
        };
        wait(&mut composer, ExportKind::Sound);
        let initial_id = reimport(&mut composer, &mut store);
        let initial = composer.sound_receipt.clone().unwrap();
        composer
            .draft
            .as_mut()
            .unwrap()
            .edit(|score| score.instrument = Instrument::Saw)
            .unwrap();
        composer.save(root.path());
        wait(&mut composer, ExportKind::Sound);
        assert_eq!(reimport(&mut composer, &mut store), initial_id);
        let rendered = composer.sound_receipt.as_ref().unwrap();
        assert_ne!(rendered.output_digest, initial.output_digest);
        assert_ne!(rendered.score_digest, initial.score_digest);
        wait(&mut composer, ExportKind::Midi);
        assert!(std::fs::read(root.path().join("Music/score.mid"))
            .unwrap()
            .starts_with(b"MThd"));
    }

    #[test]
    fn opening_a_score_expands_the_previously_empty_composer() {
        let ctx = egui::Context::default();
        let root = tempfile::tempdir().unwrap();
        music::save_score(root.path(), "score", &Score::default(), None).unwrap();
        let workspace = crate::workspace::Workspace::detached();
        let mut composer = Composer::default();
        composer.open(root.path());
        let frame = |composer: &mut Composer| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1260.0, 900.0),
                    )),
                    ..Default::default()
                },
                |_| {
                    composer.show(root.path(), &ctx, &workspace, false);
                },
            );
            output.textures_delta.clear();
            egui::AreaState::load(&ctx, egui::Id::unique("music-composer"))
                .unwrap()
                .rect()
                .height()
        };
        frame(&mut composer);
        assert!(frame(&mut composer) < 200.0);
        composer.apply_ui(
            root.path(),
            &ctx,
            Some(UiAction::Leave(Leave::Open("score".into()))),
        );
        frame(&mut composer);
        assert!(frame(&mut composer) > 500.0);
    }

    #[test]
    fn idle_composer_does_not_request_asset_work_or_repaints() {
        use std::sync::atomic::AtomicUsize;

        let mut composer = Composer {
            open: true,
            draft: Some(Draft::new("score".into())),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let repaints = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&repaints);
        ctx.set_request_repaint_callback(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let start = Instant::now();
        for _ in 0..100_000 {
            assert!(!std::hint::black_box(&mut composer).poll(&ctx, false, None));
        }
        let elapsed = start.elapsed();
        assert_eq!(repaints.load(Ordering::Relaxed), 0);
        assert!(composer.preview.is_none() && composer.export.is_none());
        println!("Idle composer: 100,000 owner polls in {elapsed:?}, no repaint or asset work.");
    }

    #[test]
    fn preview_cancel_discards_the_worker_result_after_close() {
        let mut composer = Composer {
            open: true,
            draft: Some(Draft::new("score".into())),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        composer.preview(&ctx);
        composer.leave(Path::new("."), Leave::Close);
        let deadline = Instant::now() + Duration::from_secs(3);
        while composer.preview.is_some() {
            composer.poll(&ctx, false, None);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!composer.player.active());
    }
}
