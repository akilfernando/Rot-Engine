//! The AI indicator state refreshed by the host and read-only MCP gating.
use super::*;
use std::time::{Duration, Instant};

const TOAST: Duration = Duration::from_secs(4);
#[cfg(any(unix, windows))]
const RECENT_REQUEST: Duration = Duration::from_secs(2);

#[cfg(any(unix, windows))]
#[derive(Debug, PartialEq, Eq)]
enum ViewportActivity {
    Working(String),
    Finished {
        app: String,
        until: Instant,
        edited: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
struct ConnectedPeer {
    key: (String, u32),
    name: String,
    external: bool,
}

/// What the AI status indicator shows, refreshed by the host every frame.
#[derive(Default)]
pub(super) struct AiStatus {
    /// Connected apps in display order, including separate streams of one app.
    connected: Vec<ConnectedPeer>,
    /// An app is waiting for Allow or Deny.
    pub(super) asking: Option<String>,
    pub(super) last_edit: Option<Instant>,
    /// The creator paused AI edits; requests that change the scene wait.
    pub(super) paused: bool,
    #[cfg(any(target_os = "linux", windows))]
    pub(super) listening: bool,
    toast: Option<(String, Instant)>,
    #[cfg(any(unix, windows))]
    viewport_activity: Option<ViewportActivity>,
}

impl AiStatus {
    #[cfg(any(unix, windows))]
    pub(super) fn indicator(
        &self,
        ui: &mut egui::Ui,
        shortcut: &str,
        animate_logo: bool,
        goal: Option<&str>,
    ) -> egui::Response {
        use crate::strings::Text;

        let status = if !self.connected.is_empty() {
            let names: Vec<_> = self
                .connected
                .iter()
                .map(|peer| peer.name.as_str())
                .collect();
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
            let elapsed = self
                .last_edit
                .filter(|_| {
                    animate_logo
                        && crate::editor_theme::style(ui.ctx()) == crate::editor_theme::Style::Rot
                        && ui.input(|input| input.viewport().visible() != Some(false))
                })
                .map(|last| last.elapsed().as_secs_f32());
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
        if let Some(phase) = goal {
            let button = ui.add(
                egui::Button::new(Text::GoalPill.plain().replace("{status}", phase))
                    .fill(crate::editor_theme::colors(ui).raised)
                    .stroke(egui::Stroke::new(
                        1.0,
                        crate::editor_theme::colors(ui).divider,
                    ))
                    .corner_radius(crate::ui_kit::tokens::CONTROL_HEIGHT / 2.0),
            );
            crate::editor_theme::paint_focus_ring(ui, &button);
            button.on_hover_text(tooltip)
        } else {
            crate::branding::connection_indicator(ui, tint, label, animate_logo)
                .on_hover_text(tooltip)
        }
    }

    pub(super) fn paint_viewport_activity(&self, ui: &egui::Ui, viewport: egui::Rect) {
        #[cfg(not(any(unix, windows)))]
        let _ = (ui, viewport);
        #[cfg(any(unix, windows))]
        if let Some(activity) = &self.viewport_activity {
            activity.paint(ui, viewport);
        }
    }

    /// External streams announce changes. Docked turns show their status in Agent.
    fn set_connected(&mut self, connected: Vec<ConnectedPeer>) {
        let added = connected
            .iter()
            .filter(|peer| peer.external)
            .find(|peer| !self.connected.iter().any(|old| old.key == peer.key));
        let removed = self
            .connected
            .iter()
            .filter(|peer| peer.external)
            .find(|peer| !connected.iter().any(|new| new.key == peer.key));
        let message = if let Some(peer) = added {
            Some(
                crate::strings::Text::AiConnectedToast
                    .plain()
                    .replace("{app}", &peer.name),
            )
        } else {
            removed.map(|peer| {
                crate::strings::Text::AiDisconnectedToast
                    .plain()
                    .replace("{app}", &peer.name)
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

#[cfg(any(unix, windows))]
impl ViewportActivity {
    fn observe(peers: &[crate::bridge::PeerInfo], now: Instant) -> Option<Self> {
        if let Some((_, peer)) = peers
            .iter()
            .filter_map(|peer| Some((peer.working_since?, peer)))
            .max_by_key(|(since, _)| *since)
        {
            return Some(Self::Working(display_peer(peer)));
        }
        let (completed, peer) = peers
            .iter()
            .filter_map(|peer| Some((peer.last_request?, peer)))
            .max_by_key(|(completed, _)| *completed)?;
        let until = completed + RECENT_REQUEST;
        (until > now).then(|| Self::Finished {
            app: display_peer(peer),
            until,
            edited: peer.activity == Some(completed),
        })
    }

    fn paint(&self, ui: &egui::Ui, viewport: egui::Rect) {
        use crate::strings::Text;
        use crate::ui_kit::tokens::{
            RADIUS_CONTROL, SPACE_L, SPACE_M, SPACE_S, SPACE_XS, TEXT_SMALL,
        };

        let (app, wording, active) = match self {
            Self::Working(app) => (app, Text::AiViewportWorking, true),
            Self::Finished { app, until, edited } => {
                let remaining = until.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return;
                }
                ui.ctx().request_repaint_after(remaining);
                let wording = if *edited {
                    Text::AiViewportEditFinished
                } else {
                    Text::AiViewportRequestFinished
                };
                (app, wording, false)
            }
        };

        let horizontal_chrome = 2.0 * SPACE_S + SPACE_L;
        let text_width = viewport.width() - 2.0 * SPACE_M - horizontal_chrome;
        if text_width < 4.0 * TEXT_SMALL || viewport.height() < 3.0 * SPACE_L {
            return;
        }
        let text = wording.plain().replace("{app}", app);
        let colors = crate::editor_theme::colors(ui);
        let painter = ui.painter().with_clip_rect(viewport);
        let galley = painter.layout_job(egui::text::LayoutJob {
            wrap: egui::text::TextWrapping {
                max_width: text_width,
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('…'),
            },
            ..egui::text::LayoutJob::simple_singleline(
                text.clone(),
                egui::FontId::proportional(TEXT_SMALL),
                colors.text,
            )
        });
        let size = galley.size() + egui::vec2(horizontal_chrome, 2.0 * SPACE_XS);
        let origin = viewport.left_bottom() + egui::vec2(SPACE_M, -SPACE_M - size.y);
        let badge = egui::Rect::from_min_size(origin, size);
        painter.rect(
            badge,
            RADIUS_CONTROL,
            colors.raised,
            egui::Stroke::new(1.0, colors.divider),
            egui::StrokeKind::Inside,
        );
        painter.circle_filled(
            egui::pos2(badge.left() + SPACE_L, badge.center().y),
            SPACE_XS - 1.0,
            if active {
                colors.accent
            } else {
                colors.secondary
            },
        );
        painter.galley(
            origin + egui::vec2(SPACE_S + SPACE_L, SPACE_XS),
            galley,
            colors.text,
        );
        ui.ctx()
            .accesskit_node_builder(ui.scope_id().with("viewport_ai_status"), |node| {
                node.set_role(egui::Role::Status);
                node.set_label(text);
            });
    }
}

/// Whether an AI request only reads, so it runs even while AI edits are paused.
pub(super) fn read_only(op: &str) -> bool {
    op.ends_with("_inspect")
        || matches!(
            op,
            "behavior_runtime_state"
                | "behavior_runtime_variables"
                | "behavior_action"
                | "viewport_capture_start"
                | "viewport_capture_pick"
                | "workspace_descriptor"
                | "project_music_list"
                | "project_scene_list"
                | "asset_find_uses"
        )
}

pub(super) fn reports_edit(op: &str) -> bool {
    !read_only(op)
        && !matches!(
            op,
            "creation_build_request"
                | rot_support::agent_brief::REQUEST
                | rot_support::agent_brief::PROGRESS
                | "asset_reveal_request"
                | "play_check_refresh_request"
                | "scene_object_reveal_request"
                | "lua_script_source_propose"
                | "visual_script_source_propose"
                | "project_scene_create_request"
                | "project_scene_open_request"
        )
}

/// The toast's layer, which viewport captures do not count as covering.
pub(super) fn toast_id() -> egui::Id {
    egui::Id::unique("ai_toast")
}

#[cfg(any(unix, windows))]
impl AiStatus {
    /// One line at the bottom right for four seconds.
    pub(super) fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = &self.toast else {
            return;
        };
        if since.elapsed() >= TOAST || text.is_empty() {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(TOAST.saturating_sub(since.elapsed()));
        paint_toast(ctx, text);
    }
}

#[cfg(any(unix, windows))]
pub(super) fn paint_toast(ctx: &egui::Context, text: &str) -> egui::Rect {
    use crate::ui_kit::tokens::SPACE_L;
    egui::Area::new(toast_id())
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-SPACE_L, -40.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.add(egui::Label::new(text).extend());
            });
        })
        .response
        .rect
}

#[cfg(any(unix, windows))]
impl Host {
    pub(super) fn refresh_ai_status(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.editor.ai_status.listening = self.editor.ai_listen;
        }
        let peers = self
            .bridge
            .as_ref()
            .map(crate::bridge::Bridge::approved_peers)
            .unwrap_or_default();
        self.editor.ai_status.set_connected(
            peers
                .iter()
                .map(|peer| ConnectedPeer {
                    key: peer.key.clone(),
                    name: display_peer(peer),
                    external: !peer.app.as_deref().is_some_and(crate::trust::is_panel_name),
                })
                .collect(),
        );
        self.editor.ai_status.last_edit = peers.iter().filter_map(|peer| peer.activity).max();
        self.editor.ai_status.viewport_activity = ViewportActivity::observe(&peers, Instant::now());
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
    fn review_requests_keep_pause_gating_and_use_request_feedback() {
        for operation in [
            "creation_build_request",
            "play_check_refresh_request",
            "lua_script_source_propose",
            "visual_script_source_propose",
            "project_scene_create_request",
            "project_scene_open_request",
        ] {
            assert!(!read_only(operation), "{operation}");
            assert!(!reports_edit(operation), "{operation}");
        }
        assert!(reports_edit("scene_transform"));
        assert!(!reports_edit("scene_inspect"));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn viewport_activity_prioritizes_live_work_and_expires_completed_requests() {
        let now = Instant::now();
        let mut codex = crate::bridge::PeerInfo {
            key: ("one".into(), 1),
            app: Some("codex-mcp-client".into()),
            activity: None,
            working_since: None,
            last_request: None,
        };
        assert_eq!(
            ViewportActivity::observe(std::slice::from_ref(&codex), now),
            None
        );
        codex.last_request = Some(now);
        assert_eq!(
            ViewportActivity::observe(std::slice::from_ref(&codex), now),
            Some(ViewportActivity::Finished {
                app: "Codex".into(),
                until: now + RECENT_REQUEST,
                edited: false,
            })
        );
        let claude = crate::bridge::PeerInfo {
            key: ("two".into(), 2),
            app: Some("claude-code".into()),
            working_since: Some(now),
            last_request: None,
            activity: None,
        };
        assert_eq!(
            ViewportActivity::observe(&[codex.clone(), claude], now),
            Some(ViewportActivity::Working("Claude Code".into()))
        );
        codex.activity = codex.last_request;
        assert_eq!(
            ViewportActivity::observe(std::slice::from_ref(&codex), now),
            Some(ViewportActivity::Finished {
                app: "Codex".into(),
                until: now + RECENT_REQUEST,
                edited: true,
            })
        );
        assert_eq!(
            ViewportActivity::observe(&[codex], now + RECENT_REQUEST),
            None
        );
        assert_eq!(ViewportActivity::observe(&[], now), None);
    }

    #[test]
    fn connect_and_disconnect_each_show_a_toast() {
        let mut status = AiStatus::default();
        let external = |key: &str, stream, name: &str| ConnectedPeer {
            key: (key.into(), stream),
            name: name.into(),
            external: true,
        };
        let claude = external("one", 1, "Claude Code");
        let codex = external("two", 2, "Codex");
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

    #[test]
    fn docked_turns_keep_the_connection_indicator_and_external_toasts() {
        let mut status = AiStatus::default();
        let agent = ConnectedPeer {
            key: ("one".into(), 1),
            name: "Codex in Agent".into(),
            external: false,
        };
        let external = ConnectedPeer {
            key: ("two".into(), 2),
            name: "Codex".into(),
            external: true,
        };
        status.set_connected(vec![agent.clone()]);
        assert_eq!(status.connected[0].name, "Codex in Agent");
        assert!(status.toast.is_none());
        status.set_connected(Vec::new());
        assert!(status.connected.is_empty() && status.toast.is_none());

        status.set_connected(vec![agent, external]);
        assert_eq!(status.connected.len(), 2);
        assert_eq!(status.toast.as_ref().unwrap().0, "Codex connected");
        status.set_connected(Vec::new());
        assert_eq!(status.toast.as_ref().unwrap().0, "Codex disconnected");
    }
}
