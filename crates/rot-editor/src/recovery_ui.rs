//! Window-owned discovery and bounded background checkpoint scheduling.
use crate::recovery::{Candidate, Journal, Store};
use crate::recovery_worker::{Capture, Command, Reply, Worker};
use crate::strings::Text;
use crate::ui_kit::{
    self as kit,
    tokens::{ICON, SPACE_L, SPACE_S, SPACE_XL, TEXT_TITLE},
};
use eframe::egui;
use std::{
    path::PathBuf,
    sync::mpsc::{TryRecvError, TrySendError},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub(super) enum Intent {
    Restore(String),
    RestorePrefab(String),
    /// Discard, or Accept once the recovery is published in the project.
    Discard(String),
}

/// Unfinished typing is shown for re-entry and never applied.
fn unfinished_field(ui: &mut egui::Ui, field: &crate::recovery::FieldDraft) {
    use crate::recovery::DraftCheck;
    ui.label(Text::RecoveryUnfinishedTyping.plain())
        .on_hover_text(Text::RecoveryUnfinishedTypingHint.plain());
    let place: Vec<&str> = [&field.target_name, &field.component, &field.field]
        .into_iter()
        .map(String::as_str)
        .filter(|part| !part.is_empty())
        .collect();
    ui.weak(place.join(" › "));
    // A read-only text box keeps the exact text selectable.
    let mut text = field.text.as_str();
    ui.add(
        egui::TextEdit::singleline(&mut text)
            .desired_width(f32::INFINITY)
            .font(egui::TextStyle::Monospace),
    );
    match field.check {
        DraftCheck::Invalid => {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                Text::RecoveryTypedInvalid.plain(),
            );
        }
        DraftCheck::Valid => {
            ui.weak(Text::RecoveryTypedValid.plain());
        }
        DraftCheck::Unchecked => {
            ui.weak(Text::RecoveryTypedUnchecked.plain());
        }
    }
    ui.weak(format!(
        "{} {}",
        Text::RecoveryTypedWas.plain(),
        field.original
    ));
}
type Stamp = (u64, u64, u64, bool);
pub(super) struct RecoveryUi {
    pub store: Option<Store>,
    worker: Option<Worker>,
    pub candidates: Vec<Candidate>,
    pub open: bool,
    pub preparing_component: bool,
    pub warning: String,
    notice: String,
    warning_generation: u64,
    submitted: Option<(Option<Stamp>, u64)>,
    deadline: crate::recovery::Deadline,
    observed: Option<Stamp>,
    component_save_generation: Option<u64>,
    wanted: bool,
    busy: bool,
    focused: bool,
    epoch: u64,
    request: u64,
    boundary: Option<u64>,
    pending_control: Option<Command>,
    ack: Option<(u64, Result<(), String>)>,
    context: Option<egui::Context>,
    broken: bool,
    failed_adopt: Option<Journal>,
    shutdown: bool,
    shutdown_ack: bool,
    #[cfg(test)]
    start_error: Option<String>,
}
impl RecoveryUi {
    pub fn disabled() -> Self {
        Self {
            store: None,
            worker: None,
            candidates: Vec::new(),
            open: false,
            preparing_component: false,
            warning: String::new(),
            notice: String::new(),
            warning_generation: 0,
            submitted: None,
            deadline: crate::recovery::Deadline::default(),
            observed: None,
            component_save_generation: None,
            wanted: false,
            busy: false,
            focused: false,
            epoch: 0,
            request: 0,
            boundary: None,
            pending_control: None,
            ack: None,
            context: None,
            broken: false,
            failed_adopt: None,
            shutdown: false,
            shutdown_ack: false,
            #[cfg(test)]
            start_error: None,
        }
    }
    pub fn load() -> Self {
        if cfg!(test) {
            return Self::disabled();
        }
        let mut value = match Self::directory().and_then(Store::open) {
            Ok(store) => Self::at(store),
            Err(error) => {
                let mut value = Self::disabled();
                value.set_warning(error);
                value
            }
        };
        value.open = !value.candidates.is_empty();
        value
    }
    pub(crate) fn directory() -> Result<PathBuf, String> {
        let root = if let Some(path) = std::env::var_os("ROT_RECOVERY_DIR") {
            PathBuf::from(path)
        } else if let Some(path) = std::env::var_os("ROT_EDITOR_STATE") {
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err("ROT_EDITOR_STATE must be absolute to isolate recovery.".into());
            }
            path.parent()
                .ok_or("Editor state has no parent directory.")?
                .join("recovery")
        } else if let Some(path) = rot_support::platform::dirs::state_dir_raw() {
            path.join("rot").join("recovery")
        } else {
            return Err("Cannot locate local recovery storage; set ROT_RECOVERY_DIR.".into());
        };
        if !root.is_absolute() {
            return Err("Recovery directory must be absolute; set ROT_RECOVERY_DIR.".into());
        }
        Ok(root)
    }
    pub fn at(store: Store) -> Self {
        let mut value = Self::disabled();
        value.store = Some(store);
        value.refresh();
        value
    }
    /// Keeps the record of another open scene, in the same folder.
    pub fn for_another_scene(&self) -> Self {
        let mut value = Self::disabled();
        value.store.clone_from(&self.store);
        value.context.clone_from(&self.context);
        value
    }
    /// The Recovery window belongs to the editor window, not to the scene
    /// whose record this keeps: `next` shows it from now on.
    pub fn hand_window_to(&mut self, next: &mut Self) {
        next.candidates = std::mem::take(&mut self.candidates);
        next.open = std::mem::take(&mut self.open);
        next.focused = std::mem::take(&mut self.focused);
        next.preparing_component = std::mem::take(&mut self.preparing_component);
        next.notice = std::mem::take(&mut self.notice);
        next.set_warning(std::mem::take(&mut self.warning));
    }
    pub fn refresh(&mut self) {
        if let Some(store) = &self.store {
            match store.scan() {
                Ok(mut candidates) => {
                    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.timestamp));
                    self.candidates = candidates;
                }
                Err(error) => self.set_warning(error),
            }
        }
    }
    pub fn set_warning(&mut self, warning: String) {
        self.warning = warning;
        self.warning_generation = self.warning_generation.wrapping_add(1);
    }
    /// A one-line result shown in the Recovery window until it closes.
    pub fn set_notice(&mut self, notice: String) {
        self.notice = notice;
    }
    /// Close the window, as Keep for Later does.
    pub fn close(&mut self) {
        self.open = false;
        self.focused = false;
        self.notice.clear();
    }
    pub fn show_picker(&mut self) {
        self.refresh();
        self.open = true;
        self.focused = false;
    }
    fn ensure_worker(&mut self) -> Result<(), String> {
        if self.broken {
            return Err(Text::RecoveryRestart.plain().into());
        }
        if self.worker.is_none() {
            #[cfg(test)]
            if let Some(error) = self.start_error.take() {
                return Err(error);
            }
            if let Some(store) = &self.store {
                self.worker = Some(Worker::start(store.clone(), self.context.clone())?);
                self.worker.as_ref().unwrap().set_epoch(self.epoch);
            }
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn observe(
        &mut self,
        revision: u64,
        draft_generation: u64,
        name_generation: u64,
        pending: bool,
        now: Instant,
    ) {
        self.observe_stamp(
            (revision, draft_generation, name_generation, pending),
            now,
            true,
        );
    }
    /// `drafts` keys unfinished typing or a prefab draft kept beside the
    /// committed scene; 0 means none. With no unsaved changes and no drafts,
    /// this window's slot is retired: the project file holds everything.
    pub fn observe_component(
        &mut self,
        revision: u64,
        save_generation: u64,
        dirty: bool,
        drafts: u64,
        now: Instant,
    ) {
        if self
            .component_save_generation
            .replace(save_generation)
            .is_some_and(|old| old != save_generation)
        {
            self.retire();
        }
        self.observe_stamp((revision, drafts, 0, dirty || drafts != 0), now, true);
    }
    pub fn reset_document(&mut self) {
        self.component_save_generation = None;
        self.observed = None;
    }
    fn observe_stamp(&mut self, next: Stamp, now: Instant, retire_clean: bool) {
        let (_, _, _, pending) = next;
        if self.observed != Some(next) {
            self.observed = Some(next);
            if pending && self.store.is_some() && !self.shutdown {
                self.wanted = true;
                self.deadline.changed(now);
            } else {
                self.wanted = false;
                self.deadline.clear();
                if retire_clean && self.boundary.is_none() && (self.busy || self.worker.is_some()) {
                    self.retire();
                }
                self.observed = Some(next);
            }
        }
    }
    pub fn due(&self, now: Instant) -> bool {
        self.wanted
            && !self.busy
            && self.boundary.is_none()
            && !self.shutdown
            && !self.broken
            && self.deadline.ready(now)
    }
    pub fn cancel_schedule(&mut self) {
        self.wanted = false;
        self.deadline.clear();
    }
    pub fn reschedule(&mut self) {
        self.observed = None;
    }
    pub fn schedule(&self, ctx: &egui::Context, now: Instant) {
        if !self.busy && self.boundary.is_none() && !self.shutdown && !self.broken {
            if let Some(delay) = self.deadline.remaining(now) {
                ctx.request_repaint_after(delay);
            }
        }
    }
    pub fn dispatch(&mut self, capture: Capture) -> Result<(), String> {
        if let Err(error) = self.ensure_worker() {
            self.cancel_schedule();
            return Err(error);
        }
        let Some(worker) = &self.worker else {
            self.cancel_schedule();
            return Err("Recovery storage unavailable.".into());
        };
        if self.busy || self.boundary.is_some() {
            return Err(Text::RecoveryFinishing.plain().into());
        }
        match worker.send(Command::Checkpoint {
            epoch: self.epoch,
            capture,
        }) {
            Ok(()) => {
                self.busy = true;
                self.submitted = Some((self.observed, self.warning_generation));
                self.wanted = false;
                self.deadline.clear();
                Ok(())
            }
            Err(TrySendError::Full(_)) => Err(Text::RecoveryFinishing.plain().into()),
            Err(TrySendError::Disconnected(_)) => {
                self.broken = true;
                self.cancel_schedule();
                Err(Text::RecoveryRestart.plain().into())
            }
        }
    }
    pub fn retire(&mut self) -> u64 {
        self.boundary(None, true)
    }
    pub fn fence(&mut self) -> u64 {
        self.boundary(None, false)
    }
    fn boundary(&mut self, adopt: Option<Journal>, retire: bool) -> u64 {
        if let Some(id) = self.boundary {
            assert!(adopt.is_none(), "adoption requires a free boundary");
            return id;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.request = self.request.wrapping_add(1);
        let id = self.request;
        self.boundary = Some(id);
        self.cancel_schedule();
        self.observed = None;
        if self.worker.is_none() && adopt.is_none() && !self.broken {
            self.ack = Some((id, Ok(())));
            self.boundary = None;
            return id;
        }
        if let Err(error) = self.ensure_worker() {
            self.failed_adopt = adopt;
            self.ack = Some((id, Err(error)));
            self.boundary = None;
            return id;
        }
        if let Some(worker) = &self.worker {
            worker.set_epoch(self.epoch);
            self.pending_control = Some(Command::Boundary {
                id,
                epoch: self.epoch,
                adopt: adopt.map(Box::new),
                retire,
            });
            self.flush_control();
        } else {
            self.ack = Some((id, Ok(())));
            self.boundary = None;
        }
        id
    }
    pub fn boundary_pending(&self) -> bool {
        self.boundary.is_some()
    }
    fn flush_control(&mut self) {
        let Some(command) = self.pending_control.take() else {
            return;
        };
        let Some(worker) = &self.worker else {
            self.pending_control = Some(command);
            return;
        };
        match worker.send(command) {
            Ok(()) => {}
            Err(TrySendError::Full(command)) => self.pending_control = Some(command),
            Err(TrySendError::Disconnected(command)) => {
                self.broken = true;
                match command {
                    Command::Boundary { id, adopt, .. } => {
                        self.failed_adopt = adopt.map(|journal| *journal);
                        self.boundary = None;
                        self.ack = Some((id, Err(Text::RecoveryRestart.plain().into())));
                    }
                    Command::Shutdown => {
                        self.shutdown_ack = true;
                    }
                    Command::Checkpoint { .. } => unreachable!(),
                }
            }
        }
    }
    fn reply(&mut self, reply: Reply) {
        match reply {
            Reply::Checkpoint { epoch, result } => {
                self.busy = false;
                let (state_matches, warning_matches) = self
                    .submitted
                    .take()
                    .map(|(state, warning)| {
                        (state == self.observed, warning == self.warning_generation)
                    })
                    .unwrap_or((false, false));
                if epoch == self.epoch {
                    match result {
                        Ok(()) if state_matches && warning_matches => {
                            self.set_warning(String::new())
                        }
                        Ok(()) => {}
                        Err(error) => {
                            if state_matches {
                                self.cancel_schedule();
                            }
                            if warning_matches {
                                self.set_warning(format!(
                                    "{}\n{error}",
                                    Text::RecoverySaveFailed.plain()
                                ));
                            }
                        }
                    }
                }
            }
            Reply::Boundary { id, epoch, result } => {
                if epoch == self.epoch && self.boundary == Some(id) {
                    if let Err(error) = &result {
                        self.set_warning(format!(
                            "{}\n{error}",
                            Text::RecoveryCleanupFailed.plain()
                        ));
                    }
                    self.boundary = None;
                    self.ack = Some((id, result));
                }
            }
            Reply::Shutdown => self.shutdown_ack = true,
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        self.context = Some(ctx.clone());
        loop {
            let result = self.worker.as_ref().map(Worker::poll);
            match result {
                Some(Ok(reply)) => self.reply(reply),
                Some(Err(TryRecvError::Disconnected)) => {
                    if self.shutdown {
                        self.shutdown_ack = true;
                    }
                    if !self.shutdown_ack {
                        self.broken = true;
                        self.busy = false;
                        self.set_warning(Text::RecoveryRestart.plain().into());
                        if let Some(id) = self.boundary.take() {
                            self.ack = Some((id, Err(self.warning.clone())));
                        }
                    }
                    break;
                }
                _ => break,
            }
        }
        self.flush_control();
    }
    pub fn take_ack(&mut self) -> Option<(u64, Result<(), String>)> {
        self.ack.take()
    }
    #[cfg(test)]
    pub fn checkpoint(&mut self, snapshot: Result<crate::recovery::Snapshot, String>) {
        self.dispatch(Box::new(move || snapshot)).unwrap();
        self.wait_idle();
    }
    #[cfg(test)]
    pub fn wait_idle(&mut self) {
        while self.busy || self.boundary.is_some() {
            let reply = self.worker.as_ref().unwrap().wait().unwrap();
            self.reply(reply);
            self.flush_control();
        }
    }
    #[cfg(test)]
    pub fn disconnect_wait(&mut self) {
        self.wait_idle();
        if let Some(worker) = &mut self.worker {
            worker.disconnect_wait();
        }
    }
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<Intent> {
        if !self.open {
            return None;
        }
        let mut intent = None;
        egui::Modal::new(egui::Id::unique("recovery_picker"))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 72.0).clamp(220.0, 600.0));
                kit::dialog_heading(ui, Text::RecoveryHeading.plain());
                let body_height = (ctx.content_rect().height() - 170.0).clamp(64.0, 520.0);
                kit::dialog_body(ui, "recovery_list", body_height, |ui| {
                    if self.preparing_component {
                        ui.vertical_centered(|ui| {
                            ui.add_space(SPACE_L);
                            kit::motif::spinner(ui, ICON);
                            ui.label(Text::RecoveryPreparingScene.plain());
                            ui.add_space(SPACE_L);
                        });
                        return;
                    }
                    if self.candidates.is_empty() {
                        if self.warning.is_empty() {
                            kit::empty_state(ui, Text::RecoveryNone.plain(), None);
                            ui.add_space(SPACE_XL);
                        } else {
                            ui.label(Text::RecoveryNone.plain());
                        }
                        return;
                    }
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()
                        .map(|time| time.as_secs());
                    for (index, candidate) in self.candidates.iter().enumerate() {
                        if index != 0 {
                            ui.add_space(SPACE_S);
                        }
                        ui.push_id(&candidate.id, |ui| {
                            kit::section_card(ui).show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                if let Some(action) =
                                    Self::candidate_ui(ui, candidate, now, &mut self.focused)
                                {
                                    intent = Some(action);
                                }
                            });
                        });
                    }
                });
                if self.preparing_component {
                    return;
                }
                if let Some(warning) = self.warning.lines().next() {
                    ui.add_space(SPACE_S);
                    kit::status_warning(ui, warning).on_hover_text(&self.warning);
                }
                if !self.notice.is_empty() {
                    ui.add_space(SPACE_S);
                    ui.add(egui::Label::new(self.notice.as_str()).wrap());
                }
                let refresh = Text::RecoveryRefresh.plain();
                let keep = Text::RecoveryKeep.plain();
                kit::dialog_footer(ui, &[refresh, keep], |ui| {
                    if kit::button(ui, refresh).clicked() {
                        self.refresh();
                    }
                    let keep = if self.candidates.is_empty() {
                        kit::primary_button(ui, keep)
                    } else {
                        kit::button(ui, keep)
                    };
                    if !self.focused {
                        keep.request_focus();
                        self.focused = true;
                    }
                    if keep.clicked()
                        || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    {
                        self.close();
                    }
                });
            });
        intent
    }

    fn candidate_ui(
        ui: &mut egui::Ui,
        candidate: &Candidate,
        now: Option<u64>,
        focused: &mut bool,
    ) -> Option<Intent> {
        let filename = candidate
            .origin
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy());
        let title = filename
            .as_deref()
            .or(candidate.scene_id.as_deref())
            .unwrap_or(Text::RecoveryUnreadable.plain());
        ui.label(egui::RichText::new(title).font(kit::semibold(TEXT_TITLE)));
        let age = now.and_then(|now| now.checked_sub(candidate.timestamp));
        let saved = match age {
            Some(seconds @ 0..=59) => format!("Saved {seconds}s ago"),
            Some(seconds @ 60..=3599) => format!("Saved {} min ago", seconds / 60),
            Some(seconds @ 3600..=86399) => {
                format!("Saved {}h ago", seconds / 3600)
            }
            Some(seconds) => format!("Saved {} days ago", seconds / 86400),
            None => "Recorded time is later than the system clock".into(),
        };
        ui.weak(saved);
        if candidate.component {
            ui.label(Text::RecoveryComponentScope.plain())
                .on_hover_text(Text::RecoveryComponentScopeHint.plain());
        }
        if let Some(prefab) = &candidate.prefab {
            ui.label(format!("{} {prefab}", Text::RecoveryPrefabDraft.plain()));
        }
        if let Some(field) = &candidate.field {
            unfinished_field(ui, field);
        }
        if let Some(published) = &candidate.published {
            if let Some(scene) = published.scene.as_ref().and_then(|path| path.file_name()) {
                ui.label(format!(
                    "{} {}",
                    Text::RecoveryPublishedScene.plain(),
                    scene.to_string_lossy()
                ));
            }
            if let Some(prefab) = &published.prefab {
                ui.label(format!(
                    "{} {prefab}",
                    Text::RecoveryPublishedPrefab.plain()
                ));
            }
        }
        egui::CollapsingHeader::new(Text::RecoveryDetails.plain())
            .id_salt(&candidate.id)
            .show(ui, |ui| {
                if let Some(path) = &candidate.origin {
                    ui.add(egui::Label::new(path.display().to_string()).wrap());
                }
                if let Some(scene_id) = &candidate.scene_id {
                    ui.label(format!("Scene ID {scene_id}"));
                }
                ui.label(format!("ID {}", candidate.id));
                ui.label(format!("Recorded Unix time {}", candidate.timestamp));
                if let Some(sequence) = candidate.sequence {
                    ui.label(format!(
                        "Sequence {sequence} within this checkpoint journal"
                    ));
                }
                if let Some(revision) = candidate.revision {
                    ui.label(format!("Scene version {revision}"));
                }
            });
        if let Some(error) = &candidate.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        ui.add_space(SPACE_S);
        let mut intent = None;
        ui.horizontal_wrapped(|ui| {
            let usable = candidate.error.is_none();
            // Once a copy is in the project, Accept is the next step.
            let published = candidate.published.is_some();
            if published {
                let accept = kit::button(ui, Text::RecoveryAccept.plain())
                    .on_hover_text(Text::RecoveryAcceptHint.plain());
                if !*focused {
                    accept.request_focus();
                    *focused = true;
                }
                if accept.clicked() {
                    intent = Some(Intent::Discard(candidate.id.clone()));
                }
            }
            let restore_label = if candidate.component {
                Text::RecoveryAsNewScene
            } else {
                Text::RecoveryRestore
            };
            let restore = ui
                .add_enabled_ui(usable, |ui| kit::button(ui, restore_label.plain()))
                .inner
                .on_hover_text(if candidate.component {
                    Text::RecoveryComponentCopyHint.plain()
                } else {
                    Text::RecoveryCopyHint.plain()
                });
            if !*focused && usable {
                restore.request_focus();
                *focused = true;
            }
            if restore.clicked() {
                intent = Some(Intent::Restore(candidate.id.clone()));
            }
            if candidate.prefab.is_some()
                && ui
                    .add_enabled_ui(usable, |ui| {
                        kit::button(ui, Text::RecoveryPrefabAsNew.plain())
                    })
                    .inner
                    .on_hover_text(Text::RecoveryPrefabCopyHint.plain())
                    .clicked()
            {
                intent = Some(Intent::RestorePrefab(candidate.id.clone()));
            }
            if !published
                && kit::button(ui, Text::RecoveryDiscard.plain())
                    .on_hover_text(Text::RecoveryCopyHint.plain())
                    .clicked()
            {
                intent = Some(Intent::Discard(candidate.id.clone()));
            }
        });
        intent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc, Arc,
        },
        time::Duration,
    };

    #[test]
    fn recovery_picker_keeps_keyboard_defaults_across_states() {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let frame = |recovery: &mut RecoveryUi, key: Option<egui::Key>| {
            let mut intent = None;
            let events = key
                .into_iter()
                .flat_map(|key| {
                    [true, false].map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                })
                .collect();
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    intent = recovery.ui(ui.ctx());
                },
            )
            .textures_delta
            .clear();
            intent
        };
        let mut recovery = RecoveryUi::disabled();
        recovery.show_picker();
        assert!(frame(&mut recovery, None).is_none());
        assert!(frame(&mut recovery, Some(egui::Key::Enter)).is_none());
        assert!(!recovery.open);
        assert!(!recovery.focused);

        let candidate = |id: &str, error| Candidate {
            id: id.into(),
            origin: Some(PathBuf::from(format!("{id}.scene.json"))),
            scene_id: None,
            timestamp: 0,
            sequence: None,
            revision: None,
            component: true,
            field: None,
            prefab: None,
            published: None,
            error,
        };
        recovery.candidates = vec![
            candidate("unreadable", Some("An unreadable checkpoint".into())),
            candidate("ready", None),
        ];
        recovery.show_picker();
        assert!(frame(&mut recovery, None).is_none());
        assert!(matches!(
            frame(&mut recovery, Some(egui::Key::Enter)),
            Some(Intent::Restore(id)) if id == "ready"
        ));

        recovery.preparing_component = true;
        assert!(frame(&mut recovery, Some(egui::Key::Escape)).is_none());
        assert!(recovery.open);

        recovery.preparing_component = false;
        recovery.set_notice("Prepared".into());
        assert!(frame(&mut recovery, Some(egui::Key::Escape)).is_none());
        assert!(!recovery.open);
        assert!(recovery.notice.is_empty());

        recovery.candidates[1].published = Some(crate::recovery::Published::default());
        recovery.show_picker();
        assert!(frame(&mut recovery, None).is_none());
        assert!(matches!(
            frame(&mut recovery, Some(egui::Key::Enter)),
            Some(Intent::Discard(id)) if id == "ready"
        ));
    }

    #[test]
    fn covering_component_save_retires_even_with_capture_in_flight() {
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        let root = tempfile::tempdir().unwrap();
        let origin = root.path().join("scene.json");
        let legacy = rot_scene::Session::new(rot_scene::Scene::demo()).unwrap();
        let scene = ComponentScene::from_legacy(&legacy).unwrap();
        scene.save_new(&origin).unwrap();
        let mut session = ComponentSession::open(&origin).unwrap();
        let recovery_root = root.path().join("recovery");
        let mut recovery = RecoveryUi::at(Store::open(recovery_root.clone()).unwrap());
        let mut object = session.scene().objects[0].clone();
        object.name = "First dirty revision".into();
        session.put_object(0, object.clone()).unwrap();
        let (path, digest, pin) = session.recovery_snapshot().unwrap();
        recovery.observe_component(1, 0, true, 0, Instant::now());
        recovery.checkpoint(crate::recovery::Snapshot::capture_component(
            &pin, path, digest, 1,
        ));
        drop(pin);

        object.name = "Second dirty revision".into();
        session.put_object(1, object).unwrap();
        recovery.observe_component(2, 0, true, 0, Instant::now());
        let (path, digest, pin) = session.recovery_snapshot().unwrap();
        let (started, begin) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        recovery
            .dispatch(Box::new(move || {
                started.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                crate::recovery::Snapshot::capture_component(&pin, path, digest, 2)
            }))
            .unwrap();
        begin.recv_timeout(Duration::from_secs(5)).unwrap();
        session.save(&origin).unwrap();
        recovery.observe_component(
            2,
            session.save_generation(),
            session.is_dirty(),
            0,
            Instant::now(),
        );
        release.send(()).unwrap();
        recovery.wait_idle();
        assert!(recovery
            .take_ack()
            .is_some_and(|(_, result)| result.is_ok()));
        assert!(std::fs::read_dir(recovery_root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("window-")
        }));
        assert_eq!(
            ComponentSession::open(origin).unwrap().scene(),
            session.scene()
        );
    }

    fn snapshot() -> crate::recovery::Snapshot {
        crate::recovery::Snapshot::capture(
            &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
            None,
            &serde_json::json!({}),
        )
        .unwrap()
    }
    #[test]
    fn busy_edits_coalesce_failure_waits_for_new_edit_and_clean_revert_retires() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("recovery")).unwrap();
        let mut recovery = RecoveryUi::at(store.clone());
        let now = Instant::now();
        let retired = recovery.retire();
        assert!(matches!(recovery.take_ack(),Some((id,Ok(()))) if id==retired));
        assert!(
            recovery.worker.is_none(),
            "a no-work boundary should not start a thread"
        );
        recovery.observe(1, 0, 0, true, now);
        recovery.observe(1, 0, 0, true, now + Duration::from_secs(1));
        assert!(
            recovery.due(now + Duration::from_secs(2)),
            "idle frames must not postpone a checkpoint"
        );
        recovery.start_error = Some("injected worker start failure".into());
        assert_eq!(
            recovery
                .dispatch(Box::new(|| panic!(
                    "capture cannot run after start failure"
                )))
                .unwrap_err(),
            "injected worker start failure"
        );
        recovery.observe(1, 0, 0, true, now + Duration::from_secs(30));
        assert!(
            !recovery.due(now + Duration::from_secs(60)),
            "start failure must suspend the submitted state rather than cloning/retrying every frame"
        );
        assert!(
            recovery.deadline.remaining(now).is_none(),
            "no expired repaint timer may remain after start failure"
        );
        recovery.observe(1, 1, 0, true, now + Duration::from_secs(3));
        assert!(
            recovery.due(now + Duration::from_secs(5)),
            "a genuine new edit retries worker startup"
        );
        let count = Arc::new(AtomicUsize::new(0));
        let captured = count.clone();
        let (started, begin) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        recovery
            .dispatch(Box::new(move || {
                captured.fetch_add(1, Ordering::SeqCst);
                started.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(snapshot())
            }))
            .unwrap();
        begin.recv_timeout(Duration::from_secs(5)).unwrap();
        for generation in 1..10 {
            recovery.observe(1, generation, 0, true, now + Duration::from_secs(3));
        }
        assert!(
            !recovery.due(now + Duration::from_secs(60)),
            "busy state must not allocate queued checkpoint copies or spin an expired timer"
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        release.send(()).unwrap();
        recovery.wait_idle();
        assert!(
            std::fs::read_dir(dir.path().join("recovery"))
                .unwrap()
                .any(|entry| entry.unwrap().path().join("checkpoint.json").is_file()),
            "the first dispatched checkpoint after a no-worker boundary must actually publish"
        );
        assert!(
            recovery.due(now + Duration::from_secs(5)),
            "latest changed state remains pending after the worker finishes"
        );
        recovery.checkpoint(Err("injected capture failure".into()));
        recovery.observe(1, 9, 0, true, now + Duration::from_secs(30));
        assert!(
            !recovery.due(now + Duration::from_secs(60)),
            "failure cannot retry I/O every frame"
        );
        assert!(recovery.warning.contains("injected capture failure"));
        recovery.observe(2, 9, 0, true, now + Duration::from_secs(61));
        assert!(
            recovery.due(now + Duration::from_secs(63)),
            "a new authored revision restarts checkpointing"
        );
        let (started, begin) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        recovery
            .dispatch(Box::new(move || {
                started.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(snapshot())
            }))
            .unwrap();
        begin.recv_timeout(Duration::from_secs(5)).unwrap();
        recovery.set_warning("Newer discovery warning".into());
        release.send(()).unwrap();
        recovery.wait_idle();
        assert_eq!(
            recovery.warning, "Newer discovery warning",
            "an earlier same-epoch success cannot clear a newer scan/UI warning"
        );
        recovery.checkpoint(Ok(snapshot()));
        assert!(recovery.warning.is_empty());
        recovery.observe(2, 9, 0, false, now + Duration::from_secs(64));
        recovery.wait_idle();
        recovery.disconnect_wait();
        drop(recovery);
        assert!(
            store.scan().unwrap().is_empty(),
            "fully clean state must not resurrect deliberately reverted drafts"
        );
        let mut disabled = RecoveryUi::disabled();
        disabled.observe(1, 1, 1, true, now);
        assert!(!disabled.due(now + Duration::from_secs(60)));
    }
}
