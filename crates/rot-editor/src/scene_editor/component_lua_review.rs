//! Approved project source can be proposed over MCP, then published by local review.
use super::visual_script_source::{byte_offset, required_string, source_page};
use super::ComponentWorkspace;
use crate::bridge::{Authority, RequestLease};
use crate::scene_editor::asset_commands::decimal;
use crate::scene_editor::project_assets::{LuaSourceWrite, LuaSourceWriteResult};
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetInfo, AssetStateIdentity, AssetStore, MAX_LUA_SOURCE_BYTES};
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::{mpsc, Arc};

type ReviewError = (String, String);

#[derive(Default)]
pub(super) struct LuaReview {
    next_id: u64,
    validating: Option<Validation>,
    draft: Option<Draft>,
    open: Option<OpenedReview>,
    publishing: Option<mpsc::Receiver<LuaSourceWriteResult>>,
    notice: Option<String>,
}

struct Validation {
    draft: Draft,
    token: String,
    lease: RequestLease,
    reply: mpsc::Receiver<Result<(), String>>,
}

struct Draft {
    id: u64,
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

struct OpenedReview {
    id: u64,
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
            .id_salt(("lua_review_diff", draft.id))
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

fn changed_source() -> ReviewError {
    failure(
        "source_changed",
        "The accepted Lua source changed. Inspect it again before proposing an edit.",
    )
}

fn runtime_path(source: &str) -> bool {
    source.starts_with("Assets/")
        && !source.contains('\\')
        && !source.chars().any(char::is_control)
        && source
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
        && source.ends_with(".lua")
}

fn replacement(args: &Value, original: &str) -> Result<Arc<str>, ReviewError> {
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
        return Err(failure("source_too_large", "The Lua source exceeds 1 MiB."));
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
    fn project_lua(&self, id: &str) -> Result<(&AssetStore, &AssetInfo, &Arc<str>), ReviewError> {
        let store = self
            .assets
            .as_ref()
            .ok_or_else(|| failure("assets_unavailable", "Wait for the project assets to load."))?;
        if self.prefab_stage.is_some() {
            return Err(failure(
                "lua_script_unavailable",
                "Return to the project scene to review Lua source.",
            ));
        }
        let Some((info, text)) = store
            .ready_script(id)
            .filter(|(info, _)| runtime_path(&info.source))
        else {
            return Err(failure(
                "lua_script_unavailable",
                "Choose a Ready .lua asset under the project's Assets folder.",
            ));
        };
        Ok((store, info, text))
    }

    pub(in crate::scene_editor) fn inspect_lua_source(&self, token: &str, args: &Value) -> Value {
        let result = (|| {
            let id = required_string(args, "asset_id")?;
            let (store, info, text) = self.project_lua(id)?;
            let offset = match (args.get("offset"), args.get("expected_source_digest")) {
                (None, None) => 0,
                (Some(offset), Some(digest)) => {
                    if digest.as_str() != info.hash.as_deref() {
                        return Err(changed_source());
                    }
                    byte_offset(offset)?
                }
                _ => {
                    return Err(failure(
                        "invalid_arguments",
                        "Continue with offset and expected_source_digest together.",
                    ));
                }
            };
            let mut page = source_page(text, offset, None)?;
            page["asset_id"] = json!(id);
            page["source"] = json!(info.source);
            page["asset_revision"] = json!(store.revision().to_string());
            Ok(page)
        })();
        self.ai_response(token, result)
    }

    pub(in crate::scene_editor) fn dispatch_lua_proposal(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if lease.is_expired() {
            return;
        }
        let prepared = self.prepare_lua_proposal(token, args, &lease);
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
            .name("lua-proposal-check".into())
            .spawn(move || {
                let result = rot_behavior::check_lua_syntax(&text)
                    .map_err(|error| error.chars().take(1024).collect());
                let _ = send.send(result);
                wake.request_repaint();
            });
        if let Err(error) = worker {
            lease.respond(
                self.ai_response(token, Err(failure("lua_check_failed", error.to_string()))),
            );
            return;
        }
        self.lua_review.next_id = draft.id;
        self.lua_review.notice = None;
        self.lua_review.validating = Some(Validation {
            draft,
            token: token.into(),
            lease,
            reply,
        });
    }

    fn prepare_lua_proposal(
        &self,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<Draft, ReviewError> {
        if self.lua_review.validating.is_some()
            || self.lua_review.draft.is_some()
            || self.lua_review.publishing.is_some()
        {
            return Err(failure(
                "proposal_busy",
                "Finish the current Lua review in AI Connection.",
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
        let (store, info, before) = self.project_lua(required_string(args, "asset_id")?)?;
        let digest = required_string(args, "expected_source_digest")?;
        if info.hash.as_deref() != Some(digest) {
            return Err(changed_source());
        }
        if decimal(&args["expected_asset_revision"], "expected_asset_revision")? != store.revision()
        {
            return Err(failure(
                "stale_asset_revision",
                "Inspect the Lua source again.",
            ));
        }
        let id = self.lua_review.next_id.checked_add(1).ok_or_else(|| {
            failure(
                "proposal_unavailable",
                "Reopen the scene to start another review.",
            )
        })?;
        let text = replacement(args, before)?;
        Ok(Draft {
            id,
            document_epoch: self.document_epoch,
            scene_revision: self.session.revision(),
            catalog: store.state_identity(),
            asset_id: info.id.clone(),
            source: info.source.clone(),
            digest: digest.into(),
            before: before.clone(),
            text,
            app: origin.client_name(),
            origin,
            label,
        })
    }

    fn check_lua_draft(&self, draft: &Draft) -> Result<(), ReviewError> {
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
                "The scene changed. Ask for a fresh Lua proposal.",
            ));
        }
        let (store, info, _) = self.project_lua(&draft.asset_id)?;
        if info.source != draft.source || info.hash.as_deref() != Some(&draft.digest) {
            return Err(changed_source());
        }
        if !store.matches_identity(&draft.catalog) {
            return Err(failure(
                "stale_asset_revision",
                "Assets changed. Ask for a fresh Lua proposal.",
            ));
        }
        Ok(())
    }

    pub(in crate::scene_editor) fn poll_lua_review(
        &mut self,
        ctx: &egui::Context,
        ai_paused: bool,
    ) {
        if let Some(pending) = self.lua_review.validating.take() {
            if !pending.lease.is_expired() {
                match pending.reply.try_recv() {
                    Ok(Ok(())) if ai_paused => {
                        pending.lease.respond(self.ai_response(
                            &pending.token,
                            Err(failure("ai_paused", "The creator paused AI edits.")),
                        ));
                    }
                    Ok(Ok(())) => match self.check_lua_draft(&pending.draft) {
                        Ok(()) => {
                            let response = self.ai_response(
                                &pending.token,
                                Ok(json!({
                                    "status": "awaiting_review",
                                    "proposal_id": pending.draft.id.to_string(),
                                    "asset_id": pending.draft.asset_id,
                                    "source": pending.draft.source,
                                    "review": "AI Connection → Review Lua Change",
                                })),
                            );
                            pending.lease.run_immediate(|| {
                                self.lua_review.draft = Some(pending.draft);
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
                        pending.lease.respond(
                            self.ai_response(&pending.token, Err(failure("invalid_lua", message))),
                        );
                    }
                    Err(mpsc::TryRecvError::Empty) => self.lua_review.validating = Some(pending),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        pending.lease.respond(self.ai_response(
                            &pending.token,
                            Err(failure(
                                "lua_check_failed",
                                "Lua syntax could not be checked.",
                            )),
                        ));
                    }
                }
            }
        }
        if self.lua_review.draft.as_ref().is_some_and(|draft| {
            draft.document_epoch != self.document_epoch
                || draft.origin.explicitly_disconnected()
                || !self.ai_listening_allowed()
        }) {
            self.clear_lua_review();
        }

        let Some(reply) = self.lua_review.publishing.take() else {
            return;
        };
        let message = match reply.try_recv() {
            Ok(Ok(_)) => {
                self.poll_assets(ctx);
                "Lua change imported.".to_owned()
            }
            Ok(Err((_, message))) => {
                self.poll_assets(ctx);
                message
            }
            Err(mpsc::TryRecvError::Empty) => {
                self.lua_review.publishing = Some(reply);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                "The result is unknown. Inspect the Lua source and import status before retrying."
                    .into()
            }
        };
        self.lua_review.notice = Some(message);
    }

    pub(in crate::scene_editor) fn clear_lua_review(&mut self) {
        self.lua_review.validating = None;
        self.lua_review.draft = None;
        self.lua_review.open = None;
    }

    pub(in crate::scene_editor) fn clear_lua_review_from_app(&mut self, app: &str) {
        let current = self.lua_review.draft.as_ref().or_else(|| {
            self.lua_review
                .validating
                .as_ref()
                .map(|pending| &pending.draft)
        });
        if current.is_some_and(|draft| draft.app.as_deref() == Some(app)) {
            self.clear_lua_review();
        }
    }

    pub(in crate::scene_editor) fn lua_review_publishing(&self) -> bool {
        self.lua_review.publishing.is_some()
    }

    pub(in crate::scene_editor) fn show_lua_review_entry(&mut self, ui: &mut egui::Ui) {
        if let Some(draft) = &self.lua_review.draft {
            let open = ui.button(Text::AiReviewLuaChange.plain());
            crate::editor_theme::paint_focus_ring(ui, &open);
            if open.clicked() {
                if draft.origin.review_origin_valid() {
                    self.lua_review.open = Some(OpenedReview {
                        id: draft.id,
                        diff: SourceDiff::new(&draft.before, &draft.text),
                        focus_close: true,
                    });
                } else {
                    self.clear_lua_review();
                    self.lua_review.notice =
                        Some("The app no longer has access to this review.".into());
                }
            }
        }
        if self.lua_review.publishing.is_some() {
            ui.weak("Importing the Lua change…");
        }
        if let Some(message) = &self.lua_review.notice {
            ui.label(message);
        }
    }

    pub(in crate::scene_editor) fn show_lua_review(&mut self, ctx: &egui::Context) {
        let Some(mut open) = self.lua_review.open.take() else {
            return;
        };
        let Some(draft) = self
            .lua_review
            .draft
            .as_ref()
            .filter(|draft| draft.id == open.id)
        else {
            return;
        };
        let can_apply = self.runtime.play_save_data_idle();
        let modal = egui::Modal::new(egui::Id::unique(("lua_source_review", open.id)))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 80.0).clamp(320.0, 760.0));
                ui.heading(Text::AiReviewLuaChange.plain());
                ui.label(&draft.source);
                ui.weak(&draft.label);
                ui.separator();
                open.diff.show(ui, draft);
                if let Some(message) = &self.lua_review.notice {
                    ui.colored_label(ui.visuals().error_fg_color, message);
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
                            crate::editor_theme::primary_button(ui, Text::AiApplyLuaChange.plain())
                        })
                        .inner
                        .on_disabled_hover_text("Stop Play before applying the Lua change.");
                    (close.clicked(), discard.clicked(), apply.clicked())
                })
                .inner
            });
        open.focus_close = false;
        let (close, discard, apply) = modal.inner;
        if discard {
            self.clear_lua_review();
            self.lua_review.notice = None;
        } else if apply {
            if let Err((code, message)) = self.apply_lua_review(open.id) {
                self.lua_review.notice = Some(message);
                if code == "proposal_cancelled" {
                    self.clear_lua_review();
                } else {
                    self.lua_review.open = Some(open);
                }
            }
        } else if !(close || modal.should_close()) {
            self.lua_review.open = Some(open);
        }
    }

    fn apply_lua_review(&mut self, id: u64) -> Result<(), ReviewError> {
        let draft = self
            .lua_review
            .draft
            .as_ref()
            .filter(|draft| draft.id == id)
            .ok_or_else(|| {
                failure(
                    "proposal_cancelled",
                    "This Lua proposal is no longer available.",
                )
            })?;
        self.check_lua_draft(draft)?;
        if !self.runtime.play_save_data_idle() {
            return Err(failure(
                "play_active",
                "Stop Play before applying the Lua change.",
            ));
        }
        if self.ai_transition_pending()
            || self.authored_edit_pending()
            || self.ai_asset_write.is_some()
            || self.asset_import.is_some()
            || self.ai_script_create.is_some()
            || self.terrain_reply.is_some()
        {
            return Err(failure(
                "drafts_pending",
                "Finish the current editor change first.",
            ));
        }
        let worker = self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| failure("assets_unavailable", "Wait for the project assets to load."))?;
        let job = LuaSourceWrite {
            id: draft.asset_id.clone(),
            source: draft.source.clone(),
            expected_digest: draft.digest.clone(),
            text: draft.text.to_string(),
            catalog: draft.catalog.clone(),
        };
        let reply = draft
            .origin
            .admit_local_review(|| worker.write_lua_source(job))
            .ok_or_else(|| {
                failure(
                    "proposal_cancelled",
                    "The app no longer has access to this review.",
                )
            })?
            .map_err(|message| failure("asset_busy", message))?;
        self.clear_lua_review();
        self.lua_review.notice = None;
        self.lua_review.publishing = Some(reply);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::{Host, OpenedScene, SceneEditor};
    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, ComponentSession, ScriptSourceKind,
    };
    use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session};
    use std::time::{Duration, Instant};
    use std::{fs, path::Path};

    fn wait_for<T>(mut poll: impl FnMut() -> Option<T>, message: &str) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(value) = poll() {
                return value;
            }
            assert!(Instant::now() < deadline, "{message}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn lua_review_ranges_are_utf8_and_keep_unchanged_source() {
        let original = "-- 🌱\nreturn {}\n";
        let edited = replacement(&json!({"start":3, "end":7, "text":"🌲"}), original).unwrap();
        assert_eq!(edited.as_ref(), "-- 🌲\nreturn {}\n");
        assert_eq!(
            replacement(&json!({"start":4,"end":7,"text":"skip"}), original)
                .unwrap_err()
                .0,
            "invalid_arguments",
        );
        assert_eq!(
            replacement(&json!({"text":original}), original)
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
            assert!(!runtime_path(source));
        }
        assert!(runtime_path("Assets/Logic/Turn.lua"));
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

        let propose = |editor: &mut ComponentWorkspace, id: &str, text: &str| {
            let pinned = inspect(editor, id)["result"].clone();
            let (lease, mut reply, _origin) = crate::bridge::owned_test_lease_from_app(
                Instant::now() + Duration::from_secs(10),
                Some("claude-code"),
            );
            editor.dispatch_lua_proposal(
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
                    editor.poll_lua_review(&ctx, false);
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
        editor.clear_lua_review();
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
            editor.apply_lua_review(proposal).unwrap_err().0,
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
        editor.apply_lua_review(proposal).unwrap();
        wait_for(
            || {
                editor.poll_lua_review(&ctx, false);
                (!editor.lua_review_publishing()).then_some(())
            },
            "Lua change did not finish publishing",
        );
        assert_eq!(
            editor.lua_review.notice.as_deref(),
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
            editor.apply_lua_review(proposal).unwrap_err().0,
            "source_changed"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), EXTERNAL);
        assert_eq!(editor.lua_review.draft.as_ref().unwrap().id, proposal);
        assert!(!editor.lua_review_publishing());
        assert_eq!(fs::read(&path).unwrap(), saved_scene);
        assert_eq!(fs::read_to_string(root.join(CALLER)).unwrap(), CALLER_TEXT);

        editor.clear_lua_review();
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

    #[test]
    fn local_lua_publication_drains_before_replace_or_close_without_a_bridge() {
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
            host.editor
                .component
                .as_mut()
                .unwrap()
                .lua_review
                .publishing = Some(reply);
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
