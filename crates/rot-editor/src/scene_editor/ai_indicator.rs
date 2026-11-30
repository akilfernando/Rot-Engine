//! The AI indicator state refreshed by the host and read-only MCP gating.
use super::*;
use std::time::{Duration, Instant};

const TOAST: Duration = Duration::from_secs(4);

/// What the AI status indicator shows, refreshed by the host every frame.
#[derive(Default)]
pub(super) struct AiStatus {
    /// Connected apps in display order, including separate streams of one app.
    connected: Vec<((String, u32), String)>,
    /// An app is waiting for Allow or Deny.
    pub(super) asking: Option<String>,
    pub(super) last_edit: Option<Instant>,
    /// The creator paused AI edits; requests that change the scene wait.
    pub(super) paused: bool,
    toast: Option<(String, Instant)>,
}

impl AiStatus {
    #[cfg(any(unix, windows))]
    pub(super) fn indicator(&self, ui: &mut egui::Ui, shortcut: &str) -> egui::Response {
        use crate::strings::Text;

        let status = if !self.connected.is_empty() {
            let names: Vec<_> = self.connected.iter().map(|(_, app)| app.as_str()).collect();
            Text::AiIndicatorConnected
                .plain()
                .replace("{app}", &names.join(", "))
        } else if let Some(app) = &self.asking {
            Text::AiIndicatorAsking.plain().replace("{app}", app)
        } else {
            Text::AiNoConnection.plain().to_owned()
        };
        let label = Text::AiConnection.plain();
        let tooltip = if shortcut.is_empty() {
            format!("{label} · {status}")
        } else {
            format!("{label} ({shortcut}) · {status}")
        };
        let tint = if !self.connected.is_empty() {
            let elapsed = self.last_edit.map(|last| last.elapsed().as_secs_f32());
            let pulse_length = 1.2;
            let opacity = if let Some(t) = elapsed.filter(|&t| t < pulse_length) {
                ui.ctx().request_repaint_after(Duration::from_millis(80));
                0.8 + 0.2 * (std::f32::consts::TAU * t / pulse_length).cos()
            } else {
                1.0
            };
            crate::editor_theme::ROT_RED.gamma_multiply(opacity)
        } else {
            crate::branding::idle_tint(ui)
        };
        crate::branding::connection_indicator(ui, tint, label).on_hover_text(tooltip)
    }

    /// Report the stream that changed while keeping the others visible.
    pub(super) fn set_connected(&mut self, connected: Vec<((String, u32), String)>) {
        let added = connected
            .iter()
            .find(|(key, _)| !self.connected.iter().any(|(old, _)| old == key));
        let removed = self
            .connected
            .iter()
            .find(|(key, _)| !connected.iter().any(|(new, _)| new == key));
        let message = if let Some((_, app)) = added {
            Some(
                crate::strings::Text::AiConnectedToast
                    .plain()
                    .replace("{app}", app),
            )
        } else {
            removed.map(|(_, app)| {
                crate::strings::Text::AiDisconnectedToast
                    .plain()
                    .replace("{app}", app)
            })
        };
        if let Some(message) = message {
            self.toast = Some((message, Instant::now()));
        }
        if connected != self.connected {
            self.connected = connected;
        }
    }
}

/// Whether an AI request only reads, so it runs even while AI edits are paused.
pub(super) fn read_only(op: &str) -> bool {
    op.ends_with("_inspect")
        || matches!(
            op,
            "behavior_runtime_state"
                | "behavior_action"
                | "viewport_capture_start"
                | "viewport_capture_pick"
                | "workspace_descriptor"
        )
}

/// The toast's layer, which viewport captures do not count as covering.
pub(super) fn toast_id() -> egui::Id {
    egui::Id::unique("ai_toast")
}

impl SceneEditor {
    /// One line at the bottom right for four seconds.
    pub(super) fn ai_toast_ui(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = &self.ai_status.toast else {
            return;
        };
        if since.elapsed() >= TOAST || text.is_empty() {
            self.ai_status.toast = None;
            return;
        }
        ctx.request_repaint_after(TOAST.saturating_sub(since.elapsed()));
        egui::Area::new(toast_id())
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.add(egui::Label::new(text.as_str()).extend());
                });
            });
    }
}

#[cfg(any(unix, windows))]
impl Host {
    pub(super) fn refresh_ai_status(&mut self) {
        let peers = self
            .bridge
            .as_ref()
            .map(crate::bridge::Bridge::approved_peers)
            .unwrap_or_default();
        self.editor.ai_status.set_connected(
            peers
                .iter()
                .map(|peer| (peer.key.clone(), display_peer(peer)))
                .collect(),
        );
        self.editor.ai_status.last_edit = peers.iter().filter_map(|peer| peer.activity).max();
        self.editor.ai_status.asking = self.bridge.as_ref().and_then(|bridge| {
            bridge
                .pending_peer(true)
                .or_else(|| bridge.pending_peer(false))
                .map(|(peer, _)| display_peer(&peer))
        });
    }
}

#[cfg(any(unix, windows))]
pub(super) fn display_peer(peer: &crate::bridge::PeerInfo) -> String {
    peer.app.as_deref().map_or_else(
        || crate::strings::Text::AiActivityApp.plain().to_owned(),
        crate::trust::display_name,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_and_disconnect_each_show_a_toast() {
        let mut status = AiStatus::default();
        let claude = (("one".into(), 1), "Claude Code".into());
        let codex = (("two".into(), 2), "Codex".into());
        status.set_connected(vec![claude.clone()]);
        assert_eq!(status.toast.as_ref().unwrap().0, "Claude Code connected");
        status.toast = None;
        status.set_connected(vec![claude.clone()]);
        assert!(status.toast.is_none(), "no toast without a change");
        status.set_connected(vec![claude.clone(), codex.clone()]);
        assert_eq!(status.toast.as_ref().unwrap().0, "Codex connected");
        status.set_connected(vec![codex]);
        assert_eq!(status.toast.as_ref().unwrap().0, "Claude Code disconnected");
        assert!(read_only("scene_inspect") && !read_only("scene_transform"));
    }
}
