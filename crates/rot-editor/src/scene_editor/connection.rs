//! Exact-owner native binding UI; client registration remains separately fail-closed.
#[cfg(any(unix, windows))]
mod native;
#[cfg(any(target_os = "linux", windows))]
mod panel;
#[cfg(any(unix, windows))]
mod prompt;
use super::*;
#[cfg(any(unix, windows))]
use crate::strings::Text;
#[cfg(any(unix, windows))]
pub(super) use prompt::TrustUi;
#[cfg(any(unix, windows))]
mod apps_ui;
#[cfg(any(unix, windows))]
pub(super) use apps_ui::AppsDialog;

// Bounded CP2 consent seam; native wiring is a subsequent integration slice.
#[allow(dead_code)]
mod consent;

#[cfg(target_os = "linux")]
#[allow(dead_code)]
mod capsule;

#[cfg(target_os = "linux")]
#[allow(dead_code)]
mod worker;

#[cfg(all(test, unix))]
mod tests;

#[cfg(any(unix, windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) enum Answer {
    Always,
    #[cfg(any(target_os = "linux", windows))]
    Session,
    Once,
    Deny,
}

impl SceneEditor {
    pub(super) fn revoke_connection(&mut self) {
        #[cfg(any(unix, windows))]
        if let Some(authority) = &self.connection_authority {
            authority.revoke();
        }
        #[cfg(any(unix, windows))]
        if let Some(component) = &mut self.component {
            component.clear_ai_capture();
            component.clear_ai_scene_list();
            #[cfg(any(target_os = "linux", windows))]
            component.clear_ai_uses();
            #[cfg(any(target_os = "linux", windows))]
            component.clear_script_review();
            #[cfg(any(target_os = "linux", windows))]
            component.clear_build_request(None);
            #[cfg(any(target_os = "linux", windows))]
            component.clear_play_check_refresh_request(None);
            #[cfg(any(target_os = "linux", windows))]
            component.clear_scene_requests(None);
            #[cfg(any(target_os = "linux", windows))]
            component.clear_handoff(None);
        }
        #[cfg(unix)]
        {
            self.ai_trust.clear_save_grants();
        }
    }

    pub(super) fn connection_draining(&self) -> bool {
        #[cfg(any(unix, windows))]
        {
            self.connection_authority
                .as_ref()
                .is_some_and(crate::bridge::EndpointAuthority::draining)
        }
        #[cfg(not(any(unix, windows)))]
        {
            false
        }
    }

    /// Locally admitted work has its own lifetime, including after peer EOF.
    pub(super) fn publication_draining(&self) -> bool {
        #[cfg(windows)]
        if self
            .component
            .as_ref()
            .is_some_and(|component| component.material_create_publishing())
        {
            return true;
        }
        #[cfg(any(target_os = "linux", windows))]
        if self.component.as_ref().is_some_and(|component| {
            component.script_review_publishing()
                || component.script_create_publishing()
                || component.requested_build_draining()
        }) {
            return true;
        }
        self.connection_draining()
    }
}

#[cfg(any(unix, windows))]
// These explicit local owner APIs are CP2's integration seam, not MCP tools.
#[allow(dead_code)]
impl Host {
    /// Keep the editor findable by `rot-mcp` while a scene is open and AI apps
    /// are allowed. Adapters still need the approval below to get access.
    pub(super) fn keep_listening(&mut self, ctx: &egui::Context) {
        use std::time::{Duration, Instant};
        let editor = &self.editor;
        let allowed = editor
            .component
            .as_ref()
            .is_some_and(|component| component.ai_listening_allowed());
        let transition = editor
            .component
            .as_ref()
            .is_some_and(|component| component.ai_transition_pending());
        if let Some(bridge) = &mut self.bridge {
            let stale = editor.ai_listen_scene.as_deref() != editor.ai_scene_path();
            if !allowed || (editor.ai_listen && !transition && stale && !bridge.has_peers()) {
                bridge.disconnect();
            }
            return;
        }
        if !editor.ai_listen
            || !allowed
            || transition
            || editor.ai_listen_retry.is_some_and(|at| Instant::now() < at)
            || editor.recovery_transition.is_some()
            || editor.close_in_progress()
        {
            return;
        }
        if let Err(error) = self.open_endpoint(ctx) {
            log::warn!("AI apps cannot find this editor yet: {error}");
            self.editor.ai_listen_retry = Some(Instant::now() + Duration::from_secs(2));
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }

    pub(super) fn connect_adapter(&mut self, ctx: &egui::Context) -> Result<PathBuf, String> {
        self.open_endpoint(ctx)
    }

    fn open_endpoint(&mut self, ctx: &egui::Context) -> Result<PathBuf, String> {
        self.poll_connection(ctx);
        if self.bridge.is_some()
            || self.editor.recovery_transition.is_some()
            || self.editor.close_in_progress()
            || self
                .editor
                .component
                .as_ref()
                .is_some_and(|component| component.ai_transition_pending())
        {
            return Err("Wait for the old connection to close.".into());
        }
        if self
            .editor
            .component
            .as_ref()
            .is_none_or(|component| !component.ai_listening_allowed())
        {
            return Err(Text::AiAccessDisabled.plain().into());
        }
        let incarnation = self.editor.connection_incarnation.clone();
        let generation = crate::connection::unpredictable().map_err(|error| error.to_string())?;
        // Tests share one process ID, so they keep private endpoints.
        let bridge = if cfg!(test) {
            crate::bridge::Bridge::start_for(ctx.clone(), incarnation, generation.clone())
        } else {
            crate::bridge::Bridge::start_discoverable_with_consent(
                ctx.clone(),
                incarnation,
                generation.clone(),
                &crate::discovery::directory(),
                self.editor.ai_scene_path(),
                Some(self.editor.ai_trust.store.clone()),
                self.editor.ai_trust.consent.clone(),
            )
        }
        .map_err(|e| e.to_string())?;
        self.editor.connection_generation = generation;
        self.editor.ai_listen_retry = None;
        self.editor.ai_listen_scene = self.editor.ai_scene_path().map(Into::into);
        let path = bridge.locator_path();
        self.editor.connection_authority = Some(bridge.authority());
        self.bridge = Some(bridge);
        Ok(path)
    }

    pub(super) fn pending_adapter(&self) -> Option<(String, u32)> {
        self.bridge.as_ref()?.pending_owner()
    }

    pub(super) fn approve_adapter(&mut self, owner: &(String, u32)) -> bool {
        self.bridge
            .as_ref()
            .is_some_and(|bridge| bridge.approve_owner(owner))
    }

    pub(super) fn disconnect_adapter(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        self.stop_panel_turn();
        self.editor.revoke_connection();
        if let Some(bridge) = &mut self.bridge {
            bridge.disconnect();
        }
    }

    pub(in crate::scene_editor) fn disconnect_ai_peer(&mut self, key: &(String, u32)) {
        if let Some(bridge) = &self.bridge {
            bridge.disconnect_peer(key);
        }
    }

    /// Local human-owner receipt access; no unauthenticated MCP exception.
    #[allow(dead_code)]
    pub(super) fn terminal_connection_receipts(&self) -> &std::collections::VecDeque<Value> {
        &self.editor.retired_connection_receipts
    }

    /// Read-only CP2 presentation seam.
    pub(super) fn connection_status_ui(&self, ui: &mut egui::Ui) {
        let state = self.connection_state();
        let (status, description) = match state {
            "retired"
                if self
                    .editor
                    .component
                    .as_ref()
                    .is_some_and(|component| !component.ai_listening_allowed()) =>
            {
                (Text::AiConnectionsDisabled.plain(), "")
            }
            "retired" => (
                "Not listening",
                "Start Listening so AI apps can find this editor.",
            ),
            "revoked_draining" => ("Disconnecting…", "The AI app's last request is finishing."),
            "access_revoked" => (
                "Persistent access revoked",
                "Re-enroll this project to connect again.",
            ),
            "connection_error" => (
                "Connection refused",
                "Enrollment or the registered owner identity changed.",
            ),
            "listening_unbound" => (
                "Ready for AI apps",
                "Open your AI app; it finds this editor by itself.",
            ),
            "approval_required" => (
                "An AI app is asking to connect",
                "Allow it to let it read and change this project.",
            ),
            "bound"
                if self
                    .bridge
                    .as_ref()
                    .is_some_and(|bridge| bridge.approved_peers().len() > 1) =>
            {
                (Text::AiAppsConnected.plain(), "Scene edits share Undo.")
            }
            "bound" => ("AI app connected", "Scene edits share Undo."),
            _ => ("Connection state unavailable", ""),
        };
        let palette = crate::editor_theme::colors(ui);
        egui::Frame::new()
            .fill(palette.raised)
            .corner_radius(8.0)
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                    let dot = if state == "bound" {
                        crate::editor_theme::ROT_RED
                    } else {
                        palette.secondary
                    };
                    ui.painter().circle_filled(rect.center(), 3.5, dot);
                    ui.strong(status);
                });
                if !description.is_empty() {
                    ui.weak(description);
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.weak(Text::Project.plain());
                    ui.label(self.editor.document_label());
                });
            });
    }

    pub(super) fn connection_state(&self) -> &'static str {
        match &self.bridge {
            None => "retired",
            Some(bridge) if !bridge.authority().live() => "revoked_draining",
            Some(bridge) if bridge.approved() => "bound",
            Some(bridge)
                if bridge.pending_owner().is_some() || bridge.pending_peer(true).is_some() =>
            {
                "approval_required"
            }
            Some(_) => "listening_unbound",
        }
    }

    pub(super) fn poll_connection(&mut self, ctx: &egui::Context) {
        #[cfg(any(target_os = "linux", windows))]
        if self
            .editor
            .component
            .as_ref()
            .is_some_and(|c| !c.ai_listening_allowed())
        {
            self.editor.ai_trust.sessions.clear();
        }
        if let Some(bridge) = &mut self.bridge {
            if !bridge.authority().live() {
                self.editor.revoke_connection();
                bridge.disconnect();
            }
            if bridge.poll_retired() {
                for receipt in bridge.take_terminal_receipts() {
                    self.editor.retired_connection_receipts.push_back(receipt);
                    if self.editor.retired_connection_receipts.len() > 8 {
                        self.editor.retired_connection_receipts.pop_front();
                    }
                }
                self.bridge.take();
                self.editor.connection_authority = None;
            } else if !bridge.authority().live() {
                ctx.request_repaint_after(crate::connection::POLL);
            }
        }
    }
}
