//! Approved Lua and locally reviewed script changes share guarded publication.
use super::visual_script_source::source_page;
use super::visual_script_source::{byte_offset, required_string};
use super::ComponentWorkspace;
use crate::bridge::{Authority, RequestLease};
use crate::scene_editor::asset_commands::decimal;
use crate::scene_editor::project_assets::{
    ReviewedScriptKind, ReviewedScriptWrite, ReviewedScriptWriteResult,
};
use crate::strings::Text;
use eframe::egui;
#[cfg(target_os = "linux")]
use rot_assets::visual_script::read_project_visual_script;
use rot_assets::visual_script::{compile, is_visual_script, source_digest};
use rot_assets::{AssetInfo, AssetStateIdentity, AssetStore, MAX_LUA_SOURCE_BYTES};
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::{mpsc, Arc};

type ReviewError = (String, String);

#[derive(Default)]
pub(super) struct ScriptReview {
    next_id: u64,
    validating: Option<Validation>,
    draft: Option<Draft>,
    open: Option<OpenedReview>,
    publishing: Option<Publishing>,
    notice: Option<ReviewNotice>,
}

impl ScriptReview {
    fn active_kind(&self) -> Option<ReviewedScriptKind> {
        self.draft
            .as_ref()
            .map(|draft| draft.kind)
            .or_else(|| self.validating.as_ref().map(|pending| pending.draft.kind))
            .or_else(|| self.publishing.as_ref().map(|publishing| publishing.kind))
    }
}

struct Validation {
    review_required: bool,
    draft: Draft,
    token: String,
    lease: RequestLease,
    reply: mpsc::Receiver<Result<(), String>>,
}

struct Automatic {
    token: String,
    asset_id: String,
    source: String,
    app: Option<String>,
    commit: crate::bridge::CommitLease,
}

struct Publishing {
    automatic: Option<Automatic>,
    kind: ReviewedScriptKind,
    surface: ReviewSurface,
    reply: mpsc::Receiver<ReviewedScriptWriteResult>,
}

#[derive(Clone)]
enum ReviewSurface {
    Connection,
    Agent {
        document_epoch: u64,
        origin: Authority,
    },
}

impl ReviewSurface {
    fn visible_on(&self, editor: &ComponentWorkspace, in_agent: bool) -> bool {
        match self {
            Self::Connection => !in_agent,
            Self::Agent {
                document_epoch,
                origin,
            } => in_agent && editor.agent_review_origin_current(*document_epoch, origin),
        }
    }
}

struct ReviewNotice {
    surface: ReviewSurface,
    message: String,
}

struct Draft {
    id: u64,
    kind: ReviewedScriptKind,
    document_epoch: u64,
    scene_revision: u64,
    catalog: AssetStateIdentity,
    asset_id: String,
    source: String,
    digest: String,
    before: Arc<str>,
    text: Arc<str>,
    origin: Authority,
    app: Option<String>,
    label: String,
}

impl Draft {
    fn is_docked(&self) -> bool {
        self.app.as_deref().is_some_and(crate::trust::is_panel_name)
    }
}

struct OpenedReview {
    id: u64,
    surface: ReviewSurface,
    diff: SourceDiff,
    focus_close: bool,
}

struct SourceDiff {
    first_line: usize,
    removed: Vec<Range<usize>>,
    added: Vec<Range<usize>>,
}

fn display_source_line(line: &str) -> (String, bool) {
    let newline = line.ends_with('\n');
    let text = line.strip_suffix('\n').unwrap_or(line);
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\'' | '"') {
            shown.push(character);
        } else {
            shown.extend(character.escape_debug());
        }
    }
    (shown, newline)
}

impl SourceDiff {
    fn new(before: &str, after: &str) -> Self {
        fn lines(text: &str) -> Vec<Range<usize>> {
            let mut start = 0;
            text.split_inclusive('\n')
                .map(|line| {
                    let end = start + line.len();
                    std::mem::replace(&mut start, end)..end
                })
                .collect()
        }
        let mut removed = lines(before);
        let mut added = lines(after);
        let same = |(left, right): (&Range<usize>, &Range<usize>)| {
            before[left.clone()] == after[right.clone()]
        };
        let common = removed
            .iter()
            .zip(&added)
            .take_while(|pair| same(*pair))
            .count();
        let end = removed[common..]
            .iter()
            .rev()
            .zip(added[common..].iter().rev())
            .take_while(|pair| same(*pair))
            .count();
        removed.truncate(removed.len() - end);
        added.truncate(added.len() - end);
        removed.drain(..common);
        added.drain(..common);
        Self {
            first_line: common + 1,
            removed,
            added,
        }
    }

    fn show(&self, ui: &mut egui::Ui, draft: &Draft) {
        let colors = crate::editor_theme::colors(ui);
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        let height = (ui.ctx().content_rect().height() * 0.5).max(150.0);
        egui::ScrollArea::both()
            .id_salt(("script_review_diff", draft.id))
            .max_height(height)
            .show_rows(
                ui,
                row_height,
                self.removed.len() + self.added.len(),
                |ui, rows| {
                    for row in rows {
                        let (number, line, sign, color) = if let Some(range) = self.removed.get(row)
                        {
                            (
                                self.first_line + row,
                                &draft.before[range.clone()],
                                "-",
                                colors.error,
                            )
                        } else {
                            let offset = row - self.removed.len();
                            (
                                self.first_line + offset,
                                &draft.text[self.added[offset].clone()],
                                "+",
                                ui.visuals().strong_text_color(),
                            )
                        };
                        let (text, newline) = display_source_line(line);
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!("{sign}{number:>5} {text}"))
                                        .monospace()
                                        .color(color),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                            if !newline {
                                ui.weak("No newline at end of file");
                            }
                        });
                    }
                },
            );
    }
}

fn failure(code: &str, message: impl Into<String>) -> ReviewError {
    (code.into(), message.into())
}

impl ReviewedScriptKind {
    fn review_text(self) -> Text {
        match self {
            Self::Lua => Text::AiReviewLuaChange,
            Self::VisualScript => Text::AiReviewVisualScriptChange,
        }
    }

    fn apply_text(self) -> Text {
        match self {
            Self::Lua => Text::AiApplyLuaChange,
            Self::VisualScript => Text::AiApplyVisualScriptChange,
        }
    }

    fn invalid_code(self) -> &'static str {
        match self {
            Self::Lua => "invalid_lua",
            Self::VisualScript => "invalid_visual_script",
        }
    }

    fn check_failed_code(self) -> &'static str {
        match self {
            Self::Lua => "lua_check_failed",
            Self::VisualScript => "visual_script_check_failed",
        }
    }
}

fn changed_source(kind: ReviewedScriptKind) -> ReviewError {
    failure(
        "source_changed",
        format!(
            "The accepted {} source changed. Inspect it again before proposing an edit.",
            kind.kind_name()
        ),
    )
}

fn lua_source_offset(
    args: &Value,
    accepted_digest: Option<&str>,
    asset_revision: u64,
) -> Result<usize, ReviewError> {
    let expected_revision = args.get("expected_asset_revision");
    match (args.get("offset"), args.get("expected_source_digest")) {
        (None, None) if expected_revision.is_none() => Ok(0),
        (Some(offset), Some(digest)) => {
            if digest.as_str() != accepted_digest {
                return Err(changed_source(ReviewedScriptKind::Lua));
            }
            if let Some(expected_revision) = expected_revision {
                if decimal(expected_revision, "expected_asset_revision")? != asset_revision {
                    return Err(failure(
                        "stale_asset_revision",
                        "Assets changed. Read the Lua source again from the first page.",
                    ));
                }
            } else if cfg!(windows) {
                return Err(failure(
                    "invalid_arguments",
                    "Continue with expected_asset_revision from the first Lua source page.",
                ));
            }
            byte_offset(offset)
        }
        _ => Err(failure(
            "invalid_arguments",
            "Continue with offset and expected_source_digest together.",
        )),
    }
}

#[cfg(windows)]
fn windows_lua_source(store: &AssetStore, info: &AssetInfo) -> Result<String, ReviewError> {
    let digest = info
        .hash
        .as_deref()
        .ok_or_else(|| changed_source(ReviewedScriptKind::Lua))?;
    crate::platform::guarded_script_source::read_lua(store, &info.source, digest)
        .map_err(|message| failure("source_changed", message))
}

fn runtime_path(source: &str, kind: ReviewedScriptKind) -> bool {
    source.starts_with("Assets/")
        && !source.contains('\\')
        && !source.chars().any(char::is_control)
        && source
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
        && match kind {
            ReviewedScriptKind::Lua => source.ends_with(".lua"),
            ReviewedScriptKind::VisualScript => is_visual_script(source),
        }
}

fn replacement(
    args: &Value,
    original: &str,
    kind: ReviewedScriptKind,
) -> Result<Arc<str>, ReviewError> {
    let insert = required_string(args, "text")?;
    let (start, end) = match (args.get("start"), args.get("end")) {
        (None, None) => (0, original.len()),
        (Some(start), Some(end)) => (byte_offset(start)?, byte_offset(end)?),
        _ => {
            return Err(failure(
                "invalid_arguments",
                "Supply both start and end for a partial source change.",
            ));
        }
    };
    if start > end || !original.is_char_boundary(start) || !original.is_char_boundary(end) {
        return Err(failure(
            "invalid_arguments",
            "Offsets must be ordered UTF-8 boundaries within the source.",
        ));
    }
    if original.len() - (end - start) + insert.len() > MAX_LUA_SOURCE_BYTES {
        return Err(failure(
            "source_too_large",
            format!("The {} source exceeds 1 MiB.", kind.kind_name()),
        ));
    }
    if original[start..end] == *insert {
        return Err(failure(
            "source_unchanged",
            "The proposal matches the source.",
        ));
    }
    let mut text = String::with_capacity(original.len() - (end - start) + insert.len());
    text.push_str(&original[..start]);
    text.push_str(insert);
    text.push_str(&original[end..]);
    Ok(text.into())
}

impl ComponentWorkspace {
    fn project_script(
        &self,
        id: &str,
        kind: ReviewedScriptKind,
    ) -> Result<(&AssetStore, &AssetInfo, &Arc<str>), ReviewError> {
        let store = self
            .assets
            .as_ref()
            .ok_or_else(|| failure("assets_unavailable", "Wait for the project assets to load."))?;
        let (unavailable, extension) = match kind {
            ReviewedScriptKind::Lua => ("lua_script_unavailable", ".lua"),
            ReviewedScriptKind::VisualScript => ("visual_script_unavailable", ".vscript"),
        };
        if self.prefab_stage.is_some() {
            return Err(failure(
                unavailable,
                format!(
                    "Return to the project scene to review {} source.",
                    kind.kind_name()
                ),
            ));
        }
        let Some((info, text)) = store
            .ready_script(id)
            .filter(|(info, _)| runtime_path(&info.source, kind))
        else {
            return Err(failure(
                unavailable,
                format!("Choose a Ready {extension} asset under the project's Assets folder."),
            ));
        };
        Ok((store, info, text))
    }

    fn check_manual_script_edit(
        &self,
        id: &str,
        kind: ReviewedScriptKind,
    ) -> Result<(), ReviewError> {
        if kind == ReviewedScriptKind::VisualScript
            && self
                .visual_script
                .as_ref()
                .is_some_and(|editor| editor.id == id)
        {
            return Err(failure(
                "drafts_pending",
                "Finish editing this Visual Script in Assets first.",
            ));
        }
        Ok(())
    }

    pub(in crate::scene_editor) fn inspect_lua_source(&self, token: &str, args: &Value) -> Value {
        let result = (|| {
            let id = required_string(args, "asset_id")?;
            let (store, info, _imported) = self.project_script(id, ReviewedScriptKind::Lua)?;
            let offset = lua_source_offset(args, info.hash.as_deref(), store.revision())?;
            #[cfg(windows)]
            let live_source = windows_lua_source(store, info)?;
            #[cfg(windows)]
            let text = live_source.as_str();
            #[cfg(target_os = "linux")]
            let text = _imported.as_ref();
            let mut page = source_page(text, offset, None)?;
            page["asset_id"] = json!(id);
            page["source"] = json!(info.source);
            page["asset_revision"] = json!(store.revision().to_string());
            Ok(page)
        })();
        self.ai_response(token, result)
    }

    pub(in crate::scene_editor) fn dispatch_script_proposal(
        &mut self,
        kind: ReviewedScriptKind,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if lease.is_expired() {
            return;
        }
        let prepared = self.prepare_script_proposal(kind, token, args, &lease);
        let draft = match prepared {
            Ok(draft) => draft,
            Err(error) => {
                lease.respond(self.ai_response(token, Err(error)));
                return;
            }
        };
        let (send, reply) = mpsc::sync_channel(1);
        let text = draft.text.clone();
        let wake = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("script-proposal-check".into())
            .spawn(move || {
                let result = match kind {
                    ReviewedScriptKind::Lua => rot_behavior::check_lua_syntax(&text),
                    ReviewedScriptKind::VisualScript => compile(&text)
                        .map(|_| ())
                        .map_err(|error| error.to_string()),
                }
                .map_err(|error| error.chars().take(1024).collect());
                let _ = send.send(result);
                wake.request_repaint();
            });
        if let Err(error) = worker {
            lease.respond(self.ai_response(
                token,
                Err(failure(kind.check_failed_code(), error.to_string())),
            ));
            return;
        }
        self.script_review.next_id = draft.id;
        self.script_review.notice = None;
        self.script_review.validating = Some(Validation {
            review_required: kind != ReviewedScriptKind::Lua
                || self.workspace.prefs.review_each_lua_edit,
            draft,
            token: token.into(),
            lease,
            reply,
        });
    }

    fn prepare_script_proposal(
        &self,
        kind: ReviewedScriptKind,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<Draft, ReviewError> {
        if let Some(current) = self.script_review.active_kind() {
            return Err(failure(
                "proposal_busy",
                format!(
                    "Finish the current {} review in AI Connection.",
                    current.kind_name()
                ),
            ));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(failure("stale_session", "Inspect the open scene again."));
        }
        if decimal(&args["expected_revision"], "expected_revision")? != self.session.revision() {
            return Err(failure("stale_revision", "Inspect the open scene again."));
        }
        if self.ai_transition_pending() || self.authored_edit_pending() {
            return Err(failure(
                "drafts_pending",
                "Finish the current editor change first.",
            ));
        }
        let origin = lease
            .authority()
            .ok_or_else(|| failure("authority_required", "Approve this app in AI Connection."))?;
        let label = lease
            .client_display_name()
            .or_else(|| {
                origin
                    .key()
                    .map(|(_, pid)| format!("AI app (process {pid})"))
            })
            .ok_or_else(|| failure("authority_required", "Approve this app in AI Connection."))?;
        let asset_id = required_string(args, "asset_id")?;
        self.check_manual_script_edit(asset_id, kind)?;
        let (store, info, _imported) = self.project_script(asset_id, kind)?;
        let digest = required_string(args, "expected_source_digest")?;
        if info.hash.as_deref() != Some(digest) {
            return Err(changed_source(kind));
        }
        if decimal(&args["expected_asset_revision"], "expected_asset_revision")? != store.revision()
        {
            return Err(failure(
                "stale_asset_revision",
                format!("Inspect the {} source again.", kind.kind_name()),
            ));
        }
        let id = self.script_review.next_id.checked_add(1).ok_or_else(|| {
            failure(
                "proposal_unavailable",
                "Reopen the scene to start another review.",
            )
        })?;
        let before = match kind {
            #[cfg(target_os = "linux")]
            ReviewedScriptKind::Lua => Arc::clone(_imported),
            #[cfg(windows)]
            ReviewedScriptKind::Lua => Arc::from(windows_lua_source(store, info)?),
            ReviewedScriptKind::VisualScript => {
                // The catalog caches generated Lua. The diff uses the authored graph.
                #[cfg(target_os = "linux")]
                let raw = read_project_visual_script(store.root(), &info.source)
                    .map_err(|error| failure("source_unavailable", error.to_string()))?;
                #[cfg(windows)]
                let raw =
                    crate::platform::guarded_script_source::read_visual_script(store, &info.source)
                        .map_err(|error| failure("source_unavailable", error))?;
                if source_digest(&raw) != digest {
                    return Err(changed_source(kind));
                }
                Arc::from(raw)
            }
        };
        let text = replacement(args, &before, kind)?;
        Ok(Draft {
            id,
            kind,
            document_epoch: self.document_epoch,
            scene_revision: self.session.revision(),
            catalog: store.state_identity(),
            asset_id: info.id.clone(),
            source: info.source.clone(),
            digest: digest.into(),
            before,
            text,
            app: origin.client_name(),
            origin,
            label,
        })
    }

    fn check_script_draft(&self, draft: &Draft) -> Result<(), ReviewError> {
        if self.document_epoch != draft.document_epoch || !self.ai_listening_allowed() {
            return Err(failure(
                "stale_session",
                "The review belongs to a previous connection or document.",
            ));
        }
        if !draft.origin.review_origin_valid() {
            return Err(failure(
                "proposal_cancelled",
                "The app no longer has access to this review.",
            ));
        }
        if self.session.revision() != draft.scene_revision {
            return Err(failure(
                "stale_revision",
                format!(
                    "The scene changed. Ask for a fresh {} proposal.",
                    draft.kind.kind_name()
                ),
            ));
        }
        self.check_manual_script_edit(&draft.asset_id, draft.kind)?;
        let (store, info, _) = self.project_script(&draft.asset_id, draft.kind)?;
        if info.source != draft.source || info.hash.as_deref() != Some(&draft.digest) {
            return Err(changed_source(draft.kind));
        }
        if !store.matches_identity(&draft.catalog) {
            return Err(failure(
                "stale_asset_revision",
                format!(
                    "Assets changed. Ask for a fresh {} proposal.",
                    draft.kind.kind_name()
                ),
            ));
        }
        Ok(())
    }

    pub(in crate::scene_editor) fn poll_script_review(
        &mut self,
        ctx: &egui::Context,
        ai_paused: bool,
    ) {
        if let Some(pending) = self.script_review.validating.take() {
            if !pending.lease.is_expired() {
                match pending.reply.try_recv() {
                    Ok(Ok(())) if ai_paused => {
                        pending.lease.respond(self.ai_response(
                            &pending.token,
                            Err(failure("ai_paused", "The creator paused AI edits.")),
                        ));
                    }
                    Ok(Ok(()))
                        if !pending.review_required
                            && !self.workspace.prefs.review_each_lua_edit =>
                    {
                        self.publish_validated_lua(pending);
                    }
                    Ok(Ok(())) => match self.check_script_draft(&pending.draft) {
                        Ok(()) => {
                            let entry = if pending.draft.is_docked() {
                                Text::AgentPanelTitle
                            } else {
                                Text::AiConnection
                            };
                            let response = self.ai_response(
                                &pending.token,
                                Ok(json!({
                                    "status": "awaiting_review",
                                    "proposal_id": pending.draft.id.to_string(),
                                    "asset_id": pending.draft.asset_id,
                                    "source": pending.draft.source,
                                    "review": format!("{} → {}", entry.plain(), pending.draft.kind.review_text().plain()),
                                })),
                            );
                            pending.lease.run_immediate(|| {
                                self.script_review.draft = Some(pending.draft);
                                response
                            });
                        }
                        Err(error) => {
                            pending
                                .lease
                                .respond(self.ai_response(&pending.token, Err(error)));
                        }
                    },
                    Ok(Err(message)) => {
                        pending.lease.respond(self.ai_response(
                            &pending.token,
                            Err(failure(pending.draft.kind.invalid_code(), message)),
                        ));
                    }
                    Err(mpsc::TryRecvError::Empty) => self.script_review.validating = Some(pending),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        pending.lease.respond(self.ai_response(
                            &pending.token,
                            Err(failure(
                                pending.draft.kind.check_failed_code(),
                                match pending.draft.kind {
                                    ReviewedScriptKind::Lua => "Lua syntax could not be checked.",
                                    ReviewedScriptKind::VisualScript => {
                                        "Visual Script could not be checked."
                                    }
                                },
                            )),
                        ));
                    }
                }
            }
        }
        if self.script_review.draft.as_ref().is_some_and(|draft| {
            draft.document_epoch != self.document_epoch
                || draft.origin.explicitly_disconnected()
                || !self.ai_listening_allowed()
        }) {
            self.clear_script_review();
        }

        let Some(publishing) = self.script_review.publishing.take() else {
            return;
        };
        let name = publishing.kind.kind_name();
        let outcome=match publishing.reply.try_recv(){
            Ok(outcome)=>outcome,
            Err(mpsc::TryRecvError::Empty)=>{
                self.script_review.publishing=Some(publishing);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected)=>Err(failure("outcome_unknown",
                format!("The result is unknown. Inspect the {name} source and import status before retrying."))),
        };
        self.poll_assets(ctx);
        let message = match &outcome {
            Ok(_) => format!("{name} change imported."),
            Err((_, message)) => message.clone(),
        };
        if let Some(auto) = publishing.automatic {
            if outcome.is_ok() && self.agent_panel.goal_owner(auto.app.as_deref()) {
                self.track_goal_revision(true);
            }
            let result = outcome.map(|(revision, digest)| {
                json!({
                    "status":"applied","asset_id":auto.asset_id,"source":auto.source,
                    "asset_revision":revision.to_string(),"source_digest":digest,
                })
            });
            auto.commit
                .complete_edit(self.ai_response(&auto.token, result));
        }
        self.script_review.notice = Some(ReviewNotice {
            surface: publishing.surface,
            message,
        });
    }

    pub(in crate::scene_editor) fn clear_script_review(&mut self) {
        self.script_review.validating = None;
        self.script_review.draft = None;
        self.script_review.open = None;
    }

    pub(in crate::scene_editor) fn clear_provider_script_review(
        &mut self,
        provider: crate::scene_editor::agent_panel::Provider,
    ) {
        let draft = self
            .script_review
            .draft
            .as_ref()
            .or_else(|| self.script_review.validating.as_ref().map(|p| &p.draft));
        if draft
            .and_then(|d| d.app.as_deref())
            .is_some_and(|app| provider.owns_panel(app))
        {
            self.clear_script_review();
        }
    }

    pub(in crate::scene_editor) fn clear_script_review_from_app(&mut self, app: &str) {
        let current = self.script_review.draft.as_ref().or_else(|| {
            self.script_review
                .validating
                .as_ref()
                .map(|pending| &pending.draft)
        });
        if current.is_some_and(|draft| draft.app.as_deref() == Some(app)) {
            self.clear_script_review();
        }
    }

    pub(in crate::scene_editor) fn script_review_publishing(&self) -> bool {
        self.script_review.publishing.is_some()
    }

    pub(in crate::scene_editor) fn show_script_review_entry(&mut self, ui: &mut egui::Ui) {
        self.show_script_review_entry_on(ui, false);
    }

    pub(super) fn show_agent_script_review_entry(&mut self, ui: &mut egui::Ui) {
        self.show_script_review_entry_on(ui, true);
    }

    fn agent_review_origin_current(&self, document_epoch: u64, origin: &Authority) -> bool {
        document_epoch == self.document_epoch
            && self.ai_listening_allowed()
            && origin.review_origin_valid()
    }

    fn script_review_entry_draft(&self, in_agent: bool) -> Option<&Draft> {
        self.script_review.draft.as_ref().filter(|draft| {
            !in_agent
                || draft.is_docked()
                    && self.agent_review_origin_current(draft.document_epoch, &draft.origin)
        })
    }

    fn open_script_review(&mut self, in_agent: bool) {
        let Some(draft) = self.script_review_entry_draft(in_agent) else {
            return;
        };
        if !in_agent && !draft.origin.review_origin_valid() {
            self.clear_script_review();
            self.script_review.notice = Some(ReviewNotice {
                surface: ReviewSurface::Connection,
                message: "The app no longer has access to this review.".into(),
            });
            return;
        }
        let surface = if in_agent {
            ReviewSurface::Agent {
                document_epoch: draft.document_epoch,
                origin: draft.origin.clone(),
            }
        } else {
            ReviewSurface::Connection
        };
        self.script_review.open = Some(OpenedReview {
            id: draft.id,
            surface,
            diff: SourceDiff::new(&draft.before, &draft.text),
            focus_close: true,
        });
    }

    fn show_script_review_entry_on(&mut self, ui: &mut egui::Ui, in_agent: bool) {
        if let Some(draft) = self.script_review_entry_draft(in_agent) {
            let label = draft.kind.review_text().plain();
            let open = if in_agent {
                crate::ui_kit::button(ui, label)
            } else {
                ui.button(label)
            };
            crate::editor_theme::paint_focus_ring(ui, &open);
            if open.clicked() {
                self.open_script_review(in_agent);
            }
        }
        if let Some(publishing) = self
            .script_review
            .publishing
            .as_ref()
            .filter(|publishing| publishing.surface.visible_on(self, in_agent))
        {
            ui.weak(format!(
                "Importing the {} change…",
                publishing.kind.kind_name()
            ));
        }
        if let Some(notice) = self
            .script_review
            .notice
            .as_ref()
            .filter(|notice| notice.surface.visible_on(self, in_agent))
        {
            ui.label(&notice.message);
        }
    }

    pub(in crate::scene_editor) fn show_script_review(&mut self, ctx: &egui::Context) {
        let Some(mut open) = self.script_review.open.take() else {
            return;
        };
        let Some(draft) = self
            .script_review
            .draft
            .as_ref()
            .filter(|draft| draft.id == open.id)
        else {
            return;
        };
        let can_apply = self.runtime.play_save_data_idle();
        let in_agent = matches!(open.surface, ReviewSurface::Agent { .. });
        let notice = self
            .script_review
            .notice
            .as_ref()
            .filter(|notice| notice.surface.visible_on(self, in_agent));
        let modal = egui::Modal::new(egui::Id::unique(("script_source_review", open.id)))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 80.0).clamp(320.0, 760.0));
                ui.heading(draft.kind.review_text().plain());
                ui.label(&draft.source);
                ui.weak(&draft.label);
                ui.separator();
                open.diff.show(ui, draft);
                if let Some(notice) = notice {
                    ui.colored_label(ui.visuals().error_fg_color, &notice.message);
                }
                ui.horizontal(|ui| {
                    let close = ui.button(Text::ComponentCancel.plain());
                    if open.focus_close {
                        close.request_focus();
                    }
                    crate::editor_theme::paint_focus_ring(ui, &close);
                    let discard = ui.button(Text::VisualScriptDiscard.plain());
                    crate::editor_theme::paint_focus_ring(ui, &discard);
                    let apply = ui
                        .add_enabled_ui(can_apply, |ui| {
                            crate::editor_theme::primary_button(ui, draft.kind.apply_text().plain())
                        })
                        .inner
                        .on_disabled_hover_text(format!(
                            "Stop Play before applying the {} change.",
                            draft.kind.kind_name()
                        ));
                    (close.clicked(), discard.clicked(), apply.clicked())
                })
                .inner
            });
        open.focus_close = false;
        let (close, discard, apply) = modal.inner;
        if discard {
            self.clear_script_review();
            self.script_review.notice = None;
        } else if apply {
            if let Err((code, message)) = self.apply_script_review(open.id, &open.surface) {
                self.script_review.notice = Some(ReviewNotice {
                    surface: open.surface.clone(),
                    message,
                });
                if code == "proposal_cancelled" {
                    self.clear_script_review();
                } else {
                    self.script_review.open = Some(open);
                }
            }
        } else if !(close || modal.should_close()) {
            self.script_review.open = Some(open);
        }
    }

    fn publication_job(&self, draft: &Draft) -> Result<ReviewedScriptWrite, ReviewError> {
        self.check_script_draft(draft)?;
        if !self.runtime.play_save_data_idle() {
            return Err(failure(
                "play_active",
                format!(
                    "Stop Play before applying the {} change.",
                    draft.kind.kind_name()
                ),
            ));
        }
        let assets_busy = self.asset_import.is_some()
            || self.ai_asset_write.is_some()
            || self.ai_visual_script_write.is_some();
        #[cfg(target_os = "linux")]
        let assets_busy = assets_busy || self.terrain_reply.is_some();
        if self.ai_transition_pending() || self.authored_edit_pending() || assets_busy {
            return Err(failure(
                "drafts_pending",
                "Finish the current editor change first.",
            ));
        }
        let kind = draft.kind;
        let job = ReviewedScriptWrite {
            kind,
            id: draft.asset_id.clone(),
            source: draft.source.clone(),
            expected_digest: draft.digest.clone(),
            text: draft.text.to_string(),
            catalog: draft.catalog.clone(),
        };
        Ok(job)
    }

    fn publish_validated_lua(&mut self, pending: Validation) {
        let Validation {
            draft,
            token,
            lease,
            ..
        } = pending;
        debug_assert!(matches!(draft.kind, ReviewedScriptKind::Lua));
        let prepared = self.publication_job(&draft).and_then(|job| {
            let worker = self.asset_watcher.as_ref().ok_or_else(|| {
                failure("assets_unavailable", "Wait for the project assets to load.")
            })?;
            Ok((job, worker))
        });
        let (job, worker) = match prepared {
            Ok(pair) => pair,
            Err(error) => {
                lease.respond(self.ai_response(&token, Err(error)));
                return;
            }
        };
        // Unlike a creator's Apply after EOF, an automatic write requires the
        // original live request. Expiry or revocation before this wins.
        let Ok(commit) = lease.try_commit() else {
            return;
        };
        let reply = match worker.write_reviewed_script(job) {
            Ok(reply) => reply,
            Err(message) => {
                commit.complete(self.ai_response(&token, Err(failure("asset_busy", message))));
                return;
            }
        };
        let surface = if draft.is_docked() {
            ReviewSurface::Agent {
                document_epoch: draft.document_epoch,
                origin: draft.origin,
            }
        } else {
            ReviewSurface::Connection
        };
        self.script_review.publishing = Some(Publishing {
            automatic: Some(Automatic {
                token,
                asset_id: draft.asset_id,
                source: draft.source,
                app: draft.app,
                commit,
            }),
            kind: draft.kind,
            surface,
            reply,
        });
    }

    fn apply_script_review(&mut self, id: u64, surface: &ReviewSurface) -> Result<(), ReviewError> {
        let draft = self
            .script_review
            .draft
            .as_ref()
            .filter(|draft| draft.id == id)
            .ok_or_else(|| {
                failure(
                    "proposal_cancelled",
                    "This script proposal is no longer available.",
                )
            })?;
        let job = self.publication_job(draft)?;
        let kind = draft.kind;
        let worker = self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| failure("assets_unavailable", "Wait for the project assets to load."))?;
        let reply = draft
            .origin
            .admit_local_review(|| worker.write_reviewed_script(job))
            .ok_or_else(|| {
                failure(
                    "proposal_cancelled",
                    "The app no longer has access to this review.",
                )
            })?
            .map_err(|message| failure("asset_busy", message))?;
        self.clear_script_review();
        self.script_review.notice = None;
        self.script_review.publishing = Some(Publishing {
            automatic: None,
            kind,
            surface: surface.clone(),
            reply,
        });
        Ok(())
    }
}

#[test]
fn lua_source_continuation_refuses_a_moved_asset_with_the_same_digest() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Assets")).unwrap();
    std::fs::write(root.path().join("Assets/Walk.lua"), "return {}\n").unwrap();
    let mut store = AssetStore::open(root.path()).unwrap();
    let before = store.import("walk", "Assets/Walk.lua").unwrap();
    let mut continuation = json!({
        "offset": 1,
        "expected_source_digest": before.hash,
        "expected_asset_revision": store.revision().to_string(),
    });
    assert_eq!(
        lua_source_offset(&continuation, before.hash.as_deref(), store.revision()),
        Ok(1)
    );
    let moved = store.rename("walk", "Assets/Moved.lua").unwrap();
    assert_eq!(moved.id, before.id);
    assert_eq!(moved.hash, before.hash);
    assert_eq!(
        lua_source_offset(&continuation, moved.hash.as_deref(), store.revision())
            .unwrap_err()
            .0,
        "stale_asset_revision"
    );
    continuation
        .as_object_mut()
        .unwrap()
        .remove("expected_asset_revision");
    let without_revision =
        lua_source_offset(&continuation, moved.hash.as_deref(), store.revision());
    if cfg!(windows) {
        assert_eq!(without_revision.unwrap_err().0, "invalid_arguments");
    } else {
        assert_eq!(without_revision, Ok(1));
    }
}

#[cfg(test)]
fn wait_for<T>(mut poll: impl FnMut() -> Option<T>, message: &str) -> T {
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(Instant::now() < deadline, "{message}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, ComponentSession, ScriptSourceKind,
    };
    use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session};
    use std::time::{Duration, Instant};
    use std::{fs, path::Path};

    #[test]
    fn lua_review_ranges_are_utf8_and_keep_unchanged_source() {
        let original = "-- 🌱\nreturn {}\n";
        let edited = replacement(
            &json!({"start":3, "end":7, "text":"🌲"}),
            original,
            ReviewedScriptKind::Lua,
        )
        .unwrap();
        assert_eq!(edited.as_ref(), "-- 🌲\nreturn {}\n");
        assert_eq!(
            replacement(
                &json!({"start":4,"end":7,"text":"skip"}),
                original,
                ReviewedScriptKind::Lua
            )
            .unwrap_err()
            .0,
            "invalid_arguments",
        );
        assert_eq!(
            replacement(&json!({"text":original}), original, ReviewedScriptKind::Lua)
                .unwrap_err()
                .0,
            "source_unchanged",
        );
        for source in [
            "Editor/Turn.lua",
            "Assets/../Turn.lua",
            "Assets/.private/Turn.lua",
            "Assets/Turn.LUA",
            "Assets/Turn.vscript",
        ] {
            assert!(!runtime_path(source, ReviewedScriptKind::Lua));
        }
        assert!(runtime_path(
            "Assets/Logic/Turn.lua",
            ReviewedScriptKind::Lua
        ));
        for source in [
            "Editor/Turn.vscript",
            "Assets/../Turn.vscript",
            "Assets/Turn.lua",
        ] {
            assert!(!runtime_path(source, ReviewedScriptKind::VisualScript));
        }
        assert!(runtime_path(
            "Assets/Logic/Turn.vscript",
            ReviewedScriptKind::VisualScript
        ));
    }

    #[test]
    fn lua_review_accepts_project_modules_and_preserves_conflicting_source() {
        const CALLER: &str = "Assets/Caller.lua";
        const SHARED: &str = "Assets/Logic/Shared.lua";
        const UNUSED: &str = "Assets/Logic/Unused.lua";
        const VISUAL: &str = "Assets/Logic/Graph.vscript";
        const CALLER_TEXT: &str = "local shared = require('Logic/Shared')\nreturn {on_update = function(o) if shared.speed > 0 then return o end end}\n";
        const BEFORE: &str = "return { speed = 3 }\n";
        const REVIEWED: &str = "return { speed = 6 }\n";
        const EXTERNAL: &str = "return { speed = 10 }\n";
        const PREFAB: &str = "prefab-18ea72b6abf728b3";

        let scratch = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&scratch).unwrap();
        let folder = tempfile::tempdir_in(scratch.canonicalize().unwrap()).unwrap();
        let root = folder.path();
        fs::create_dir_all(root.join("Assets/Logic")).unwrap();
        for (name, text) in [
            (CALLER, CALLER_TEXT),
            (SHARED, BEFORE),
            (UNUSED, BEFORE),
            (VISUAL, r#"{"events":[]}"#),
        ] {
            fs::write(root.join(name), text).unwrap();
        }
        rot_assets::publish_project_prefab(
            root,
            "Assets/Riverside.prefab",
            PREFAB,
            None,
            Some(include_bytes!(
                "../../../../examples/rot-yard/Assets/Riverside.prefab"
            )),
        )
        .unwrap();
        let (store, _) = AssetStore::open_project(root).unwrap();
        let asset_id = |source: &str| {
            store
                .infos()
                .find(|info| info.source == source)
                .unwrap()
                .id
                .clone()
        };
        let [caller, shared, unused, visual] = [CALLER, SHARED, UNUSED, VISUAL].map(asset_id);
        assert!(store.ready_script(&visual).is_some());
        drop(store);

        let path = root.join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let owner = scene.objects[0].id.clone();
        scene.objects[0].components.push(ComponentInstance {
            id: "caller-script".into(),
            enabled: true,
            kind: Component::Script {
                source_kind: Some(ScriptSourceKind::Asset),
                movement: Default::default(),
                binding: BehaviorBinding {
                    target: BindingTarget::Object(owner),
                    source_id: caller.clone(),
                    enabled: true,
                    properties: Default::default(),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                },
            },
        });
        scene.save_new(&path).unwrap();
        let saved_scene = fs::read(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        wait_for(
            || {
                editor.poll_assets(&ctx);
                (!editor.assets_loading()).then_some(())
            },
            "initial assets did not import",
        );
        let inspect = |editor: &ComponentWorkspace, id: &str| {
            editor.inspect_lua_source("test-token", &json!({"asset_id": id}))
        };
        for (id, source, text) in [
            (&caller, CALLER, CALLER_TEXT),
            (&shared, SHARED, BEFORE),
            (&unused, UNUSED, BEFORE),
        ] {
            let answer = inspect(&editor, id);
            assert_eq!(answer["ok"], true, "{answer}");
            assert_eq!(answer["result"]["asset_id"], *id);
            assert_eq!(answer["result"]["source"], source);
            assert_eq!(answer["result"]["text"], text);
        }
        for id in [visual.as_str(), SHARED] {
            assert_eq!(
                inspect(&editor, id)["error"]["code"],
                "lua_script_unavailable"
            );
        }

        editor.workspace.prefs.review_each_lua_edit = true;
        let propose = |editor: &mut ComponentWorkspace, id: &str, text: &str| {
            let pinned = inspect(editor, id)["result"].clone();
            let (lease, mut reply, _origin) = crate::bridge::owned_test_lease_from_app(
                Instant::now() + Duration::from_secs(10),
                Some("claude-code"),
            );
            editor.dispatch_script_proposal(
                ReviewedScriptKind::Lua,
                &ctx,
                "test-token",
                &json!({
                    "asset_id": id,
                    "expected_session_token": "test-token",
                    "expected_revision": editor.session.revision().to_string(),
                    "expected_asset_revision": pinned["asset_revision"],
                    "expected_source_digest": pinned["source_digest"],
                    "text": text,
                }),
                lease,
            );
            let result = wait_for(
                || {
                    editor.poll_script_review(&ctx, false);
                    reply()
                },
                "proposal did not answer",
            );
            assert_eq!(result["result"]["status"], "awaiting_review", "{result}");
            assert_eq!(result["result"]["asset_id"], id);
            result["result"]["proposal_id"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        };
        propose(&mut editor, &unused, REVIEWED);
        editor.clear_script_review();
        assert_eq!(fs::read_to_string(root.join(UNUSED)).unwrap(), BEFORE);

        let proposal = propose(&mut editor, &shared, REVIEWED);
        let file = root.join(SHARED);
        assert_eq!(fs::read_to_string(&file).unwrap(), BEFORE);
        editor.runtime.poll(&ctx);
        let running = editor.ai_command(
            "test-token",
            "behavior_runtime_reset",
            &json!({
                "expected_session_token": "test-token",
                "expected_revision": editor.session.revision().to_string(),
            }),
        );
        assert_eq!(running["ok"], true, "{running}");
        wait_for(
            || {
                editor.poll_runtime(&ctx);
                editor.runtime.in_play_mode().then_some(())
            },
            "Play did not open",
        );
        assert_eq!(
            editor
                .apply_script_review(proposal, &ReviewSurface::Connection)
                .unwrap_err()
                .0,
            "play_active"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), BEFORE);
        editor
            .runtime
            .stop(super::super::RUNTIME_GENERATION, editor.session.revision());
        wait_for(
            || {
                editor.poll_runtime(&ctx);
                editor.runtime.play_save_data_idle().then_some(())
            },
            "Play did not stop",
        );
        editor
            .apply_script_review(proposal, &ReviewSurface::Connection)
            .unwrap();
        wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                (!editor.script_review_publishing()).then_some(())
            },
            "Lua change did not finish publishing",
        );
        assert_eq!(
            editor
                .script_review
                .notice
                .as_ref()
                .map(|notice| notice.message.as_str()),
            Some("Lua change imported.")
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), REVIEWED);
        let updated = inspect(&editor, &shared);
        assert_eq!(updated["result"]["asset_id"], shared);
        assert_eq!(updated["result"]["source"], SHARED);
        assert_eq!(updated["result"]["text"], REVIEWED);

        let proposal = propose(&mut editor, &shared, BEFORE);
        fs::write(&file, EXTERNAL).unwrap();
        wait_for(
            || {
                editor.poll_assets(&ctx);
                (inspect(&editor, &shared)["result"]["text"] == EXTERNAL).then_some(())
            },
            "external Lua edit was not imported",
        );
        assert_eq!(
            editor
                .apply_script_review(proposal, &ReviewSurface::Connection)
                .unwrap_err()
                .0,
            "source_changed"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), EXTERNAL);
        assert_eq!(editor.script_review.draft.as_ref().unwrap().id, proposal);
        assert!(!editor.script_review_publishing());
        assert_eq!(fs::read(&path).unwrap(), saved_scene);
        assert_eq!(fs::read_to_string(root.join(CALLER)).unwrap(), CALLER_TEXT);

        editor.clear_script_review();
        editor.open_prefab_stage(PREFAB).unwrap();
        let prefab = inspect(&editor, &shared);
        assert_eq!(prefab["error"]["code"], "lua_script_unavailable");
        assert!(prefab["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Return to the project scene"));
    }

    #[test]
    fn lua_review_diff_shows_exact_changed_lines() {
        let before = "-- same\nlocal speed = 3\r\nreturn speed\n";
        let after = "-- same\nlocal speed = 9\nreturn speed\n";
        let diff = SourceDiff::new(before, after);
        assert_eq!(diff.first_line, 2);
        assert_eq!(diff.removed.len(), 1);
        assert_eq!(diff.added.len(), 1);
        assert_eq!(&before[diff.removed[0].clone()], "local speed = 3\r\n");
        assert_eq!(&after[diff.added[0].clone()], "local speed = 9\n");
    }

    #[test]
    fn lua_review_line_annotations_do_not_alias_user_text() {
        assert_eq!(
            display_source_line("-- text\r\n"),
            ("-- text\\r".into(), true)
        );
        assert_eq!(display_source_line("-- text␍\n"), ("-- text␍".into(), true));
        assert_eq!(
            display_source_line("-- text\\r\n"),
            ("-- text\\\\r".into(), true)
        );
        assert_eq!(
            display_source_line("-- \u{202e}"),
            ("-- \\u{202e}".into(), false)
        );
    }
}

#[cfg(test)]
mod publication_tests {
    use super::*;
    use crate::scene_editor::{Host, OpenedScene, SceneEditor};
    use crate::workspace::Action;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use std::fs;
    use std::time::{Duration, Instant};

    const DOCKED: &str = "rot-panel-codex-0123456789abcdef01234567";
    const EXTERNAL: &str = "codex-mcp-client";
    const BEFORE: &str = "return { value = 1 }\n";
    const AFTER: &str = "return { value = 2 }\n";

    fn lua_project() -> (
        tempfile::TempDir,
        ComponentWorkspace,
        egui::Context,
        String,
        std::path::PathBuf,
    ) {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let source = root.join("Assets/Marker.lua");
        fs::write(&source, BEFORE).unwrap();
        let scene = root.join("marker.scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("marker")).unwrap())
            .unwrap()
            .save_new(&scene)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(scene.clone(), ComponentSession::open(&scene).unwrap());
        editor.ai_workspace().prefs.allow_ai_connections = true;
        let ctx = egui::Context::default();
        let id = wait_for(
            || {
                editor.poll_assets(&ctx);
                editor
                    .assets
                    .as_ref()?
                    .infos()
                    .find(|info| info.source == "Assets/Marker.lua")
                    .map(|info| info.id.clone())
            },
            "Marker.lua did not import",
        );
        (project, editor, ctx, id, source)
    }

    fn dispatch(
        editor: &mut ComponentWorkspace,
        ctx: &egui::Context,
        id: &str,
        app: &str,
        text: &str,
    ) -> (impl FnMut() -> Option<Value> + use<>, Authority) {
        let kind = ReviewedScriptKind::Lua;
        let (store, info, _) = editor.project_script(id, kind).unwrap();
        let args = json!({
            "asset_id": id,
            "expected_session_token": "test-token",
            "expected_revision": editor.session.revision().to_string(),
            "expected_asset_revision": store.revision().to_string(),
            "expected_source_digest": info.hash,
            "text": text,
        });
        let (lease, reply, origin) = crate::bridge::owned_test_lease_from_app(
            Instant::now() + Duration::from_secs(10),
            Some(app),
        );
        editor.dispatch_script_proposal(kind, ctx, "test-token", &args, lease);
        (reply, origin)
    }

    #[test]
    fn automatic_lua_keeps_the_live_request_through_validation_and_confirms_reimport() {
        let (_project, mut editor, ctx, id, source) = lua_project();
        assert!(!editor.workspace.prefs.review_each_lua_edit);
        let (mut reply, _origin) = dispatch(&mut editor, &ctx, &id, EXTERNAL, AFTER);
        editor.workspace.prefs.review_each_lua_edit = true;
        let staged = wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                reply()
            },
            "review preference was ignored",
        );
        assert_eq!(staged["result"]["status"], "awaiting_review");
        assert_eq!(fs::read_to_string(&source).unwrap(), BEFORE);
        editor.clear_script_review();
        editor.workspace.prefs.review_each_lua_edit = false;
        let (mut reply, _origin) = dispatch(&mut editor, &ctx, &id, DOCKED, AFTER);
        let paused = wait_for(
            || {
                editor.poll_script_review(&ctx, true);
                reply()
            },
            "pause was ignored",
        );
        assert_eq!(paused["error"]["code"], "ai_paused");
        assert_eq!(fs::read_to_string(&source).unwrap(), BEFORE);

        // Revocation before admission loses the request and cannot publish.
        let (_reply, origin) = dispatch(&mut editor, &ctx, &id, EXTERNAL, AFTER);
        origin.revoke();
        wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                editor.script_review.active_kind().is_none().then_some(())
            },
            "withdrawn proposal did not retire",
        );
        assert_eq!(fs::read_to_string(&source).unwrap(), BEFORE);

        let (mut reply, _origin) = dispatch(&mut editor, &ctx, &id, EXTERNAL, AFTER);
        let applied = wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                reply()
            },
            "automatic write did not finish",
        );
        assert_eq!(applied["result"]["status"], "applied", "{applied}");
        assert_eq!(applied["result"]["source_digest"], source_digest(AFTER));
        assert_eq!(applied["result"]["asset_id"], id);
        assert_eq!(fs::read_to_string(&source).unwrap(), AFTER);
        assert!(editor.script_review.active_kind().is_none());
        let inspected = editor.inspect_lua_source("test-token", &json!({"asset_id":id}));
        assert_eq!(inspected["result"]["text"], AFTER);
    }

    #[test]
    fn revocation_after_commit_drains_the_write_and_reimport() {
        let (_project, mut editor, ctx, id, source) = lua_project();
        let (_reply, origin) = dispatch(&mut editor, &ctx, &id, DOCKED, AFTER);
        let pending = editor.script_review.validating.take().unwrap();
        pending
            .reply
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        editor.publish_validated_lua(pending);
        assert!(editor.script_review_publishing());
        origin.revoke();
        editor.clear_script_review();
        wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                (!editor.script_review_publishing()).then_some(())
            },
            "committed write did not finish",
        );
        assert_eq!(fs::read_to_string(source).unwrap(), AFTER);
        let inspected = editor.inspect_lua_source("test-token", &json!({"asset_id":id}));
        assert_eq!(inspected["result"]["text"], AFTER);
    }

    #[test]
    fn automatic_lua_rechecks_the_source_before_publication() {
        let (_project, mut editor, ctx, id, source) = lua_project();
        let (mut reply, _origin) = dispatch(&mut editor, &ctx, &id, DOCKED, AFTER);
        let manual = "return { value = 3 }\n";
        fs::write(&source, manual).unwrap();
        let refusal = wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                reply()
            },
            "stale proposal did not return",
        );
        assert_eq!(refusal["ok"], false, "{refusal}");
        assert_eq!(fs::read_to_string(&source).unwrap(), manual);
    }

    #[test]
    fn agent_script_review_keeps_docked_proposals_after_eof_and_routes_publication() {
        let (_project, mut editor, ctx, id, source) = lua_project();
        editor.ai_workspace().prefs.review_each_lua_edit = true;
        let propose = |editor: &mut ComponentWorkspace, app: &str, text: &str| {
            let (mut reply, origin) = dispatch(editor, &ctx, &id, app, text);
            let result = wait_for(
                || {
                    editor.poll_script_review(&ctx, false);
                    reply()
                },
                "source proposal did not answer",
            );
            assert_eq!(result["result"]["status"], "awaiting_review", "{result}");
            (result, origin)
        };

        let (result, _) = propose(&mut editor, EXTERNAL, AFTER);
        assert_eq!(
            result["result"]["review"],
            "AI Connection → Review Lua Change"
        );
        editor.open_script_review(true);
        assert!(editor.script_review.open.is_none());
        editor.open_script_review(false);
        let external = &editor.script_review.open.as_ref().unwrap().surface;
        assert!(!external.visible_on(&editor, true));
        assert!(external.visible_on(&editor, false));
        editor.clear_script_review();

        let (result, origin) = propose(&mut editor, DOCKED, AFTER);
        assert_eq!(result["result"]["review"], "Agent → Review Lua Change");
        // Peer EOF closes request authority but the accepted local review
        // remains available through the current document's endpoint.
        origin.revoke();
        assert!(!origin.live());
        let epoch = editor.document_epoch;
        editor.document_epoch = epoch.wrapping_add(1);
        editor.open_script_review(true);
        assert!(editor.script_review.open.is_none());
        editor.document_epoch = epoch;
        editor.open_script_review(true);
        let open = editor.script_review.open.take().unwrap();
        assert!(open.surface.visible_on(&editor, true));
        assert_eq!(fs::read_to_string(&source).unwrap(), BEFORE);
        editor.apply_script_review(open.id, &open.surface).unwrap();
        let publishing = editor.script_review.publishing.as_ref().unwrap();
        assert!(publishing.surface.visible_on(&editor, true));
        assert!(!publishing.surface.visible_on(&editor, false));
        wait_for(
            || {
                editor.poll_script_review(&ctx, false);
                (!editor.script_review_publishing()).then_some(())
            },
            "Agent review did not finish publishing",
        );
        let notice = editor.script_review.notice.as_ref().unwrap();
        assert!(notice.surface.visible_on(&editor, true));
        assert!(!notice.surface.visible_on(&editor, false));
        assert_eq!(notice.message, "Lua change imported.");
        assert_eq!(fs::read_to_string(&source).unwrap(), AFTER);
        editor.document_epoch = epoch.wrapping_add(1);
        assert!(!notice.surface.visible_on(&editor, true));
        assert!(!notice.surface.visible_on(&editor, false));

        propose(&mut editor, DOCKED, BEFORE);
        assert!(editor.script_review.notice.is_none());
        assert!(editor.script_review_entry_draft(true).is_some());
        editor.clear_provider_script_review(crate::scene_editor::agent_panel::Provider::ClaudeCode);
        assert!(editor.script_review_entry_draft(true).is_some());
        editor.clear_provider_script_review(crate::scene_editor::agent_panel::Provider::Codex);
        assert!(editor.script_review_entry_draft(true).is_none());
        assert_eq!(fs::read_to_string(&source).unwrap(), AFTER);
    }

    #[test]
    fn local_script_review_publication_drains_before_commands_replace_or_close() {
        for close in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let original = folder.path().join("old.scene.json");
            let next = folder.path().join("new.scene.json");
            for (path, id) in [(&original, "old"), (&next, "new")] {
                ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                    .unwrap()
                    .save_new(path)
                    .unwrap();
            }
            let ctx = egui::Context::default();
            let mut host = Host {
                editor: SceneEditor::with_component_for_test(
                    original.clone(),
                    ComponentSession::open(&original).unwrap(),
                ),
                input: Default::default(),
                bridge: None,
            };
            let (release, reply) = mpsc::sync_channel(1);
            let component = host.editor.component.as_mut().unwrap();
            assert!(!component.asset_publish_pending());
            assert!(!component.play_check_blocked());
            component.script_review.publishing = Some(Publishing {
                automatic: None,
                kind: ReviewedScriptKind::VisualScript,
                surface: ReviewSurface::Connection,
                reply,
            });
            assert!(component.asset_publish_pending());
            assert!(component.play_check_blocked());
            let revision = component.session.revision();
            component.command(Action::CreateEmpty);
            assert_eq!(component.session.revision(), revision);
            if close {
                host.editor.component_recovery_close = Some(host.editor.recovery.retire());
            } else {
                host.editor.open_document(OpenedScene::open(&next).unwrap());
            }
            let held = Instant::now() + Duration::from_millis(100);
            while Instant::now() < held {
                host.logic_tick(&ctx);
                assert!(!host.editor.close_ready_to_exit);
                assert_eq!(host.editor.component.as_ref().unwrap().path, original);
                std::thread::sleep(Duration::from_millis(2));
            }

            release.send(Ok((0, "accepted".into()))).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            while if close {
                !host.editor.close_ready_to_exit
            } else {
                host.component_replacement_pending()
            } {
                assert!(
                    Instant::now() < deadline,
                    "the admitted write failed to drain"
                );
                host.logic_tick(&ctx);
                std::thread::sleep(Duration::from_millis(2));
            }
            if !close {
                assert_eq!(host.editor.component.as_ref().unwrap().path, next);
            }
        }
    }
}
