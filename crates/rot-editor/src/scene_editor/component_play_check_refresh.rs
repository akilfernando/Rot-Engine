//! Review an app's request to refresh the saved check for the active scene.
use super::super::play_checks::RefreshStatus;
use super::ComponentWorkspace;
use crate::bridge::{Authority, RequestLease};
use crate::scene_editor::asset_commands::decimal;
use crate::strings::Text;
use eframe::egui;
use rot_assets::{AssetStateIdentity, AssetStore};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

type RequestError = (String, String);

pub(super) struct RefreshRequest {
    id: u64,
    origin: Authority,
    app_label: String,
    from_agent: bool,
    agent_review: AgentReview,
    document_epoch: u64,
    scene_revision: u64,
    asset_identity: Option<AssetStateIdentity>,
    next_origin_check: Instant,
}

enum ReviewCard {
    Connection,
    AgentDialog { focus_close: bool },
}

enum AgentReview {
    Closed,
    Open { focus_close: bool },
    ReturnFocus,
}

impl RefreshRequest {
    fn review_location(&self) -> &'static str {
        if self.from_agent {
            "Agent"
        } else {
            "AI Connection"
        }
    }

    fn invalid_reason(
        &self,
        workspace: &ComponentWorkspace,
        check_origin: bool,
    ) -> Option<&'static str> {
        if !workspace.ai_listening_allowed()
            || self.origin.explicitly_disconnected()
            || self.document_epoch != workspace.document_epoch
            || check_origin && !self.origin.review_origin_valid()
        {
            Some("The refresh request's connection or document changed.")
        } else if workspace.session.is_dirty()
            || workspace.inspector_changed()
            || workspace.authored_edit_pending()
            || self.scene_revision != workspace.session.revision()
            || self.asset_identity != workspace.assets.as_ref().map(AssetStore::state_identity)
        {
            Some("The scene or assets changed. Request a fresh Play Check review.")
        } else {
            None
        }
    }
}

fn error(code: &str, message: impl Into<String>) -> RequestError {
    (code.into(), message.into())
}

impl ComponentWorkspace {
    fn check_refresh_request(
        &self,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<(Authority, String), RequestError> {
        if !args.as_object().is_some_and(|args| args.len() == 3) {
            return Err(error(
                "invalid_arguments",
                "Supply the session, scene and asset guards.",
            ));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(error("stale_session", "Inspect the open scene again."));
        }
        if decimal(&args["expected_revision"], "expected_revision")? != self.session.revision() {
            return Err(error("stale_revision", "Inspect the open scene again."));
        }
        if decimal(&args["expected_asset_revision"], "expected_asset_revision")?
            != self.assets.as_ref().map_or(0, AssetStore::revision)
        {
            return Err(error(
                "stale_asset_revision",
                "Inspect the project assets again.",
            ));
        }
        if let Some(request) = &self.play_check_refresh {
            return Err(error(
                "play_check_busy",
                format!(
                    "Finish the current Play Check refresh in {}.",
                    request.review_location()
                ),
            ));
        }
        if self.session.is_dirty() || self.inspector_changed() || self.authored_edit_pending() {
            return Err(error(
                "scene_unsaved",
                "Save the open scene before refreshing its check.",
            ));
        }
        let origin = lease
            .authority()
            .ok_or_else(|| error("authority_required", "Approve this app in AI Connection."))?;
        let label = lease
            .client_display_name()
            .or_else(|| {
                origin
                    .key()
                    .map(|(_, pid)| format!("AI app (process {pid})"))
            })
            .ok_or_else(|| error("authority_required", "Approve this app in AI Connection."))?;
        Ok((origin, label))
    }

    pub(in crate::scene_editor) fn dispatch_play_check_refresh(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        self.poll_play_check_refresh_request(ctx);
        let (origin, app_label) = match self.check_refresh_request(token, args, &lease) {
            Ok(request) => request,
            Err(reason) => {
                lease.respond(self.ai_response(token, Err(reason)));
                return;
            }
        };
        let from_agent = origin
            .client_name()
            .as_deref()
            .is_some_and(crate::trust::is_panel_name);
        lease.run_immediate(|| {
            let result = self.start_play_check_refresh(ctx).map(|id| {
                let request = RefreshRequest {
                    id,
                    origin,
                    app_label,
                    from_agent,
                    agent_review: AgentReview::Closed,
                    document_epoch: self.document_epoch,
                    scene_revision: self.session.revision(),
                    asset_identity: self.assets.as_ref().map(AssetStore::state_identity),
                    next_origin_check: Instant::now(),
                };
                let response = json!({
                    "operation_id": id.to_string(),
                    "state": "preparing",
                    "review": request.review_location(),
                });
                self.play_check_refresh = Some(request);
                response
            });
            self.ai_response(
                token,
                result.map_err(|reason| error("play_check_unavailable", reason)),
            )
        });
    }

    pub(super) fn poll_play_check_refresh_request(&mut self, ctx: &egui::Context) {
        let Some(mut request) = self.play_check_refresh.take() else {
            return;
        };
        if self.play_check_refresh_status(request.id).is_none() {
            return;
        }
        let now = Instant::now();
        let check_origin = now >= request.next_origin_check;
        if check_origin {
            request.next_origin_check = now + Duration::from_millis(500);
        }
        if let Some(reason) = request.invalid_reason(self, check_origin) {
            self.dismiss_play_check_refresh(request.id, reason);
            return;
        }
        ctx.request_repaint_after(request.next_origin_check.saturating_duration_since(now));
        self.play_check_refresh = Some(request);
    }

    pub(in crate::scene_editor) fn clear_play_check_refresh_request(&mut self, app: Option<&str>) {
        if self
            .play_check_refresh
            .as_ref()
            .is_some_and(|request| app.is_none() || request.origin.client_name().as_deref() == app)
        {
            let request = self
                .play_check_refresh
                .take()
                .expect("matched refresh request");
            self.dismiss_play_check_refresh(
                request.id,
                "The app's Play Check request was withdrawn.",
            );
        }
    }

    pub(in crate::scene_editor) fn show_play_check_refresh_request(&mut self, ui: &mut egui::Ui) {
        self.show_play_check_refresh_card(ui, ReviewCard::Connection);
    }

    pub(super) fn show_agent_play_check_refresh_request(&mut self, ui: &mut egui::Ui) {
        let Some(request) = self.play_check_refresh.as_ref().filter(|request| {
            request.from_agent
                && request.document_epoch == self.document_epoch
                && self.ai_listening_allowed()
        }) else {
            return;
        };
        let id = request.id;
        match self.play_check_refresh_status(id) {
            Some(RefreshStatus::Preparing) => {
                ui.label(Text::PreparingPlayCheckRefresh.plain());
                return;
            }
            Some(RefreshStatus::Publishing) => {
                ui.label(Text::SavingPlayCheckRefresh.plain());
                return;
            }
            Some(RefreshStatus::Ready { .. }) => {}
            None => return,
        }

        let label = Text::ReviewPlayCheckRefresh.plain();
        let entry = crate::ui_kit::button(ui, label);
        crate::editor_theme::paint_focus_ring(ui, &entry);
        let Some(request) = &mut self.play_check_refresh else {
            return;
        };
        if entry.clicked() {
            request.agent_review = AgentReview::Open { focus_close: true };
            ui.ctx().request_repaint();
        } else if entry.enabled() && matches!(request.agent_review, AgentReview::ReturnFocus) {
            entry.request_focus();
            request.agent_review = AgentReview::Closed;
        }
    }

    pub(super) fn show_agent_play_check_refresh_dialog(
        &mut self,
        ctx: &egui::Context,
        available: bool,
    ) -> bool {
        let Some(request) = &self.play_check_refresh else {
            return false;
        };
        let AgentReview::Open { focus_close } = request.agent_review else {
            return false;
        };
        let id = request.id;
        if !available
            || !self.agent_dock_displayed()
            || !matches!(
                self.play_check_refresh_status(id),
                Some(RefreshStatus::Ready { .. })
            )
        {
            if let Some(request) = &mut self.play_check_refresh {
                request.agent_review = AgentReview::Closed;
            }
            return false;
        }

        let modal = egui::Modal::new(egui::Id::unique(("agent_play_check_refresh", id)))
            .frame(crate::editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(240.0, 520.0));
                ui.heading(Text::ReviewPlayCheckRefresh.plain());
                self.show_play_check_refresh_card(ui, ReviewCard::AgentDialog { focus_close })
            });
        if let Some(request) = &mut self.play_check_refresh {
            request.agent_review = if modal.inner || modal.should_close() {
                ctx.request_repaint();
                AgentReview::ReturnFocus
            } else {
                AgentReview::Open { focus_close: false }
            };
        }
        true
    }

    fn show_play_check_refresh_card(&mut self, ui: &mut egui::Ui, card: ReviewCard) -> bool {
        let Some(request) = &self.play_check_refresh else {
            return true;
        };
        let can_confirm = match self.play_check_refresh_status(request.id) {
            Some(RefreshStatus::Preparing) => {
                ui.label(Text::PreparingPlayCheckRefresh.plain());
                false
            }
            Some(RefreshStatus::Ready { name, changed }) => {
                ui.label(
                    Text::PlayCheckRefreshRequestedBy
                        .plain()
                        .replace("{app}", &request.app_label)
                        .replace("{check}", name),
                );
                ui.label(
                    Text::PlayCheckRefreshChanges
                        .plain()
                        .replace("{changes}", &changed.join(", ")),
                );
                ui.label(Text::PlayCheckRefreshKeepsExpectations.plain());
                true
            }
            Some(RefreshStatus::Publishing) | None => return true,
        };
        let (confirm, dismiss, close) = ui
            .horizontal_wrapped(|ui| {
                let close = match card {
                    ReviewCard::AgentDialog { focus_close } => {
                        let close = ui.button(Text::PlayChecksClose.plain());
                        if focus_close {
                            close.request_focus();
                        }
                        crate::editor_theme::paint_focus_ring(ui, &close);
                        close.clicked()
                    }
                    ReviewCard::Connection => false,
                };
                let confirm = ui.add_enabled(
                    can_confirm,
                    egui::Button::new(Text::ConfirmPlayCheckRefresh.plain()),
                );
                let dismiss = ui.button(Text::DismissPlayCheckRefresh.plain());
                crate::editor_theme::paint_focus_ring(ui, &confirm);
                crate::editor_theme::paint_focus_ring(ui, &dismiss);
                (confirm.clicked(), dismiss.clicked(), close)
            })
            .inner;
        if dismiss {
            if let Some(request) = self.play_check_refresh.take() {
                self.dismiss_play_check_refresh(
                    request.id,
                    "The creator dismissed the refresh request.",
                );
            }
        } else if confirm {
            let Some(request) = self.play_check_refresh.take() else {
                return true;
            };
            let result = match request.invalid_reason(self, false) {
                Some(reason) => Err(reason.to_string()),
                None => request
                    .origin
                    .admit_local_review(|| self.approve_play_check_refresh(request.id, ui.ctx()))
                    .unwrap_or_else(|| Err("The app no longer has access to this request.".into())),
            };
            match result {
                Ok(()) => self.play_check_refresh = Some(request),
                Err(reason) => {
                    self.dismiss_play_check_refresh(request.id, &reason);
                    self.error = Some(reason);
                }
            }
        }
        confirm || dismiss || close
    }
}
