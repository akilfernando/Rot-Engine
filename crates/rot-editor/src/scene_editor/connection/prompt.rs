//! The one question asked of a creator when a new AI app connects:
//! Allow Always, Allow Once or Deny. It floats over the editor and blocks
//! nothing else.
use super::*;
use crate::bridge::PeerKey;
use crate::strings::Text;
#[cfg(all(test, unix))]
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// Clicks on a new prompt are ignored this long, so a click meant for the
/// editor cannot answer a prompt that just appeared under the pointer.
const SETTLE: Duration = Duration::from_millis(500);

#[cfg(any(target_os = "linux", windows))]
mod session;

/// Editor-side state of AI app trust.
pub(in crate::scene_editor) struct TrustUi {
    /// The trusted-apps file; tests point it at a temporary folder.
    pub(in crate::scene_editor) store: PathBuf,
    cache: Option<(Option<SystemTime>, crate::trust::Store)>,
    pub(in crate::scene_editor) consent: Arc<crate::bridge::ConsentRules>,
    /// The connection the prompt is showing for, and since when.
    shown: Option<(PeerKey, Instant)>,
    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) sessions: Vec<session::Grant>,
    /// Each approved named stream gets a grant pinned to the saved project.
    #[cfg(unix)]
    grants: std::collections::HashMap<PeerKey, Option<persistence_commands::SaveGrant>>,
    /// One line for the Rot connection panel, such as a failed write.
    pub(in crate::scene_editor) notice: String,
}
impl Default for TrustUi {
    fn default() -> Self {
        Self {
            store: if cfg!(test) {
                PathBuf::from("/nonexistent/rot/ai-apps.json")
            } else {
                crate::trust::path()
            },
            cache: None,
            consent: Arc::default(),
            shown: None,
            #[cfg(any(target_os = "linux", windows))]
            sessions: Vec::new(),
            #[cfg(unix)]
            grants: Default::default(),
            notice: String::new(),
        }
    }
}
impl TrustUi {
    /// The store, read again only when the file changed.
    fn current(&mut self) -> &crate::trust::Store {
        let modified = crate::trust::Store::modified(&self.store);
        if self
            .cache
            .as_ref()
            .is_none_or(|(seen, _)| *seen != modified)
        {
            self.cache = Some((modified, crate::trust::Store::load(&self.store)));
        }
        &self.cache.as_ref().unwrap().1
    }
}

#[cfg(unix)]
impl TrustUi {
    pub(in crate::scene_editor) fn save_grant(
        &self,
        key: &PeerKey,
    ) -> Option<&persistence_commands::SaveGrant> {
        self.grants.get(key)?.as_ref()
    }

    pub(in crate::scene_editor) fn clear_save_grants(&mut self) {
        self.grants.clear();
    }
}

impl Host {
    fn waiting_app(&self) -> Option<(String, String, PeerKey)> {
        let (peer, token) = self.bridge.as_ref()?.pending_peer(true)?;
        Some((peer.app?, token?, peer.key))
    }

    pub(in crate::scene_editor) fn ai_prompt_ui(&mut self, ctx: &egui::Context) {
        #[cfg(any(target_os = "linux", windows))]
        self.fence_panel_document();
        let Some((name, token, owner)) = self.waiting_app() else {
            self.editor.ai_trust.shown = None;
            return;
        };
        #[cfg(any(target_os = "linux", windows))]
        let scope = self.panel_scope(&name);
        #[cfg(any(target_os = "linux", windows))]
        if scope
            .as_ref()
            .is_some_and(|scope| self.editor.ai_trust.sessions.contains(scope))
            && self.admit_session_peer(&owner, &name, false)
        {
            self.editor.ai_trust.shown = None;
            return;
        }
        let since = match &self.editor.ai_trust.shown {
            Some((shown, since)) if *shown == owner => *since,
            _ => {
                let now = Instant::now();
                self.editor.ai_trust.shown = Some((owner.clone(), now));
                now
            }
        };
        let settled = since.elapsed() >= SETTLE;
        if !settled {
            ctx.request_repaint_after(SETTLE - since.elapsed());
        }
        let panel = crate::trust::is_panel_name(&name);
        let new_key = !panel && {
            let store = self.editor.ai_trust.current();
            store.known(&name) && !store.allowed(&name, &token)
        };
        let app = crate::trust::display_name(&name);
        let mut answer = None;
        egui::Window::new(Text::AiPrompt.plain())
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 96.0))
            .fixed_size(egui::vec2(340.0, 0.0))
            .show(ctx, |ui| {
                if new_key {
                    ui.strong(Text::AiPromptNewKey.plain().replace("{app}", &app));
                    ui.label(Text::AiConnectionKeyChanged.plain());
                } else {
                    ui.strong(Text::AiPromptAsk.plain().replace("{app}", &app));
                    let prefab = self
                        .editor
                        .component
                        .as_ref()
                        .filter(|_| panel)
                        .and_then(|component| component.agent_prefab_name());
                    let scope = if let Some(prefab) = prefab {
                        Text::AiPromptPrefab
                            .plain()
                            .replace("{app}", &app)
                            .replace("{prefab}", prefab)
                    } else {
                        Text::AiPromptProject
                            .plain()
                            .replace("{app}", &app)
                            .replace("{project}", &self.editor.document_label())
                    };
                    ui.label(scope);
                }
                #[cfg(any(target_os = "linux", windows))]
                if let Some(scope) = &scope {
                    ui.small(
                        Text::AiSessionScope
                            .plain()
                            .replace("{provider}", scope.provider.label()),
                    );
                }
                if let Some(component) = &self.editor.component {
                    ui.small(
                        if component.workspace().prefs.review_each_lua_edit {
                            Text::LuaReviewOn
                        } else {
                            Text::LuaAppliesDirectly
                        }
                        .plain(),
                    );
                }
                if !panel && app != name {
                    ui.weak(Text::AiReportedName.plain().replace("{name}", &name));
                }
                ui.add_space(8.0);
                ui.add_enabled_ui(settled, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !panel
                            && crate::editor_theme::primary_button(ui, Text::AiAllowAlways.plain())
                                .on_hover_text(Text::PromptTrustThisAppFrom.plain())
                                .clicked()
                        {
                            answer = Some(Answer::Always);
                        }
                        #[cfg(any(target_os = "linux", windows))]
                        if scope.is_some() && ui.button(Text::AiAllowSession.plain()).clicked() {
                            answer = Some(Answer::Session);
                        }
                        let once = if panel {
                            crate::editor_theme::primary_button(ui, Text::AllowOnce.plain())
                        } else {
                            ui.button(Text::AllowOnce.plain())
                        };
                        if once
                            .on_hover_text(Text::TrustItUntilItDisconnects.plain())
                            .clicked()
                        {
                            answer = Some(Answer::Once);
                        }
                        if ui.button(Text::Deny.plain()).clicked() {
                            answer = Some(Answer::Deny);
                        }
                    });
                });
            });
        if let Some(answer) = answer {
            self.answer_ai_prompt_for(&owner, answer);
        }
    }

    #[cfg(all(test, unix))]
    fn answer_ai_prompt(&mut self, answer: Answer) {
        if let Some((_, _, key)) = self.waiting_app() {
            self.answer_ai_prompt_for(&key, answer);
        }
    }

    /// Apply an answer to the exact connection the window presented.
    pub(in crate::scene_editor) fn answer_ai_prompt_for(&mut self, key: &PeerKey, answer: Answer) {
        let Some(bridge) = &self.bridge else { return };
        match answer {
            #[cfg(any(target_os = "linux", windows))]
            Answer::Session => {
                if let Some((app, _, presented)) =
                    self.waiting_app().filter(|(_, _, shown)| shown == key)
                {
                    self.admit_session_peer(&presented, &app, true);
                }
            }
            Answer::Always | Answer::Once => {
                if let Some(Err(error)) = bridge.approve_named(key, answer == Answer::Always) {
                    self.editor.ai_trust.notice =
                        format!("{}\n{error}", Text::AiAllowOnceFallback.plain());
                }
            }
            Answer::Deny => {
                bridge.deny_peer(key);
            }
        }
    }

    #[cfg(unix)]
    pub(in crate::scene_editor) fn grant_trusted_app(&mut self) {
        let active = self
            .bridge
            .as_ref()
            .map(crate::bridge::Bridge::approved_peers)
            .unwrap_or_default();
        let grants = &mut self.editor.ai_trust.grants;
        grants.retain(|key, _| active.iter().any(|peer| &peer.key == key));
        let Some(project) = self
            .editor
            .component
            .as_ref()
            .and_then(|component| component.saved_association())
            .and_then(std::path::Path::parent)
        else {
            return;
        };
        for peer in active.into_iter().filter(|peer| peer.app.is_some()) {
            if grants.contains_key(&peer.key) {
                continue;
            }
            let grant = match persistence_commands::SaveGrant::new(project) {
                Ok(grant) => Some(grant),
                Err(error) => {
                    self.editor.ai_trust.notice = format!("AI saving is unavailable: {error}");
                    None
                }
            };
            grants.insert(peer.key, grant);
        }
    }

    /// Trusted apps with a Revoke button each, for the Rot connection panel.
    pub(super) fn trusted_apps_ui(&mut self, ui: &mut egui::Ui) {
        if !self.editor.ai_trust.notice.is_empty() {
            ui.add_space(4.0);
            let notice = &self.editor.ai_trust.notice;
            ui.colored_label(
                ui.visuals().warn_fg_color,
                notice.lines().next().unwrap_or(notice),
            )
            .on_hover_text(notice);
        }
        let trusted: Vec<_> = self
            .editor
            .ai_trust
            .current()
            .apps
            .iter()
            .filter(|app| app.allowed)
            .map(|app| app.name.clone())
            .collect();
        if trusted.is_empty() {
            return;
        }
        ui.add_space(8.0);
        ui.strong(Text::TrustedAiApps.plain());
        for name in trusted {
            ui.horizontal(|ui| {
                ui.label(crate::trust::display_name(&name))
                    .on_hover_text(Text::AiReportedName.plain().replace("{name}", &name));
                if ui
                    .button(Text::Revoke.plain())
                    .on_hover_text(Text::PromptAskAgainTheNext.plain())
                    .clicked()
                {
                    self.revoke_app(&name);
                }
            });
        }
    }

    /// Forget an app and disconnect it if it is connected here.
    pub(in crate::scene_editor) fn revoke_app(&mut self, name: &str) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(component) = &mut self.editor.component {
            component.clear_script_review_from_app(name);
            component.clear_build_request(Some(name));
            component.clear_play_check_refresh_request(Some(name));
            component.clear_scene_requests(Some(name));
            component.clear_handoff(Some(name));
        }
        let store = &self.editor.ai_trust.store;
        let removed = self.bridge.as_ref().map_or_else(
            || crate::trust::Store::revoke(store, name),
            |bridge| bridge.revoke_app(store, name),
        );
        if let Err(error) = removed {
            self.editor.ai_trust.notice = format!(
                "Could not revoke {} ({error}). It may still connect without asking.",
                crate::trust::display_name(name)
            );
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A host listening like the running editor, with a private trust store.
    fn listening(root: &Path, scene: &Path) -> super::super::tests::TestHost {
        let mut host = super::super::tests::host_at(scene);
        host.editor.ai_trust.store = root.join("config/rot/ai-apps.json");
        host.bridge = Some(
            crate::bridge::Bridge::start_discoverable_with_consent(
                egui::Context::default(),
                host.editor.connection_incarnation.clone(),
                host.editor.connection_generation.clone(),
                &root.join("run"),
                Some(scene),
                Some(host.editor.ai_trust.store.clone()),
                host.editor.ai_trust.consent.clone(),
            )
            .unwrap(),
        );
        host
    }

    /// Connect as an AI app and make one call, serving the editor meanwhile.
    /// Returns the client too: dropping it disconnects the app.
    fn call(
        host: &mut Host,
        token: &str,
        operation: &str,
        arguments: Value,
    ) -> (crate::connection::Client, Value) {
        let mut client =
            crate::connection::Client::open(host.bridge.as_ref().unwrap().locator_path()).unwrap();
        client.identify(json!({"name":"claude-code","token":token}));
        let operation = operation.to_owned();
        let worker = std::thread::spawn(move || {
            let reply = client.call(&operation, &arguments);
            (client, reply)
        });
        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !worker.is_finished() {
            host.service_bridge(&ctx);
            host.input = Default::default();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        worker.join().unwrap()
    }

    fn token(host: &Host) -> String {
        crate::trust::Store::token_for(&host.editor.ai_trust.store, "claude-code").unwrap()
    }

    #[test]
    fn allow_always_remembers_and_saves_without_environment_variables() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("Project").join("scene.json");
        std::fs::create_dir_all(scene.parent().unwrap()).unwrap();
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        let (_app, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(reply["error"]["code"], "approval_required");
        host.answer_ai_prompt(Answer::Always);
        assert!(host.bridge.as_ref().unwrap().approved());
        assert!(
            crate::trust::Store::load(&host.editor.ai_trust.store).allowed("claude-code", &token)
        );

        host.grant_trusted_app();
        assert!(
            host.editor
                .ai_trust
                .grants
                .iter()
                .any(|(_, grant)| grant.is_some()),
            "save with no ROT_MCP_SAVE_DIR"
        );
        let guard = host
            .editor
            .scene_guard_token(&host.editor.connection_incarnation);
        let grant = host
            .editor
            .ai_trust
            .grants
            .values()
            .next()
            .and_then(Option::as_ref);
        let state =
            host.editor
                .component
                .as_ref()
                .unwrap()
                .inspect_persistence(&guard, &json!({}), grant);
        assert_eq!(state["ok"], true, "{state}");
    }

    #[test]
    fn allow_once_is_not_remembered_and_deny_is_not_asked_again() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("Loose").join("level.scene.json");
        std::fs::create_dir_all(scene.parent().unwrap()).unwrap();
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        let (app, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(reply["error"]["code"], "approval_required");
        host.answer_ai_prompt(Answer::Once);
        assert!(host.bridge.as_ref().unwrap().approved());
        assert!(
            !crate::trust::Store::load(&host.editor.ai_trust.store).allowed("claude-code", &token)
        );
        host.grant_trusted_app();
        assert!(host
            .editor
            .ai_trust
            .grants
            .iter()
            .any(|(_, grant)| grant.is_some()));

        host.disconnect_adapter();
        host.answer_ai_prompt(Answer::Deny); // nothing waiting: no effect
        drop(app);
        // A replacement uses the same discoverable files. Wait for the
        // previous listener and its endpoint cleanup before reusing them.
        let deadline = Instant::now() + Duration::from_secs(5);
        while !host.bridge.as_mut().unwrap().poll_retired() {
            assert!(Instant::now() < deadline, "listener did not retire");
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(host);
        let mut host = listening(root.path(), &scene.with_file_name("other.scene.json"));
        let (_app, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(reply["error"]["code"], "approval_required");
        host.answer_ai_prompt(Answer::Deny);
        assert!(host.bridge.as_ref().unwrap().authority().live());
        let (_, denied) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_ne!(denied["ok"], true);
        assert!(host.waiting_app().is_none());
    }

    #[test]
    fn revoke_disconnects_and_a_failed_revoke_is_shown() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("Project").join("scene.json");
        std::fs::create_dir_all(scene.parent().unwrap()).unwrap();
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        let _app = call(&mut host, &token, "scene_inspect", json!({}));
        host.answer_ai_prompt(Answer::Always);
        host.revoke_app("claude-code");
        assert!(host.bridge.as_ref().unwrap().authority().live());
        assert!(!host.bridge.as_ref().unwrap().approved());
        assert!(!crate::trust::Store::load(&host.editor.ai_trust.store).known("claude-code"));
        assert!(host.editor.ai_trust.notice.is_empty());

        let store = host.editor.ai_trust.store.clone();
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o644)).unwrap();
        host.revoke_app("claude-code");
        assert!(host.editor.ai_trust.notice.starts_with("Could not revoke"));
    }

    #[test]
    fn denying_a_reported_name_blocks_remembered_admission_without_evicting_an_active_peer() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("scene.json");
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        let store = host.editor.ai_trust.store.clone();
        crate::trust::Store::allow(&store, "claude-code", &token).unwrap();
        let (_first, first_reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(first_reply["ok"], true);
        let first_key = host.bridge.as_ref().unwrap().approved_peers()[0]
            .key
            .clone();
        let (_unproved, pending) = call(&mut host, &"0".repeat(64), "scene_inspect", json!({}));
        assert_eq!(pending["error"]["code"], "approval_required");
        host.answer_ai_prompt(Answer::Deny);
        let (_blocked, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_ne!(reply["ok"], true);
        assert!(host.waiting_app().is_none());
        let bridge = host.bridge.as_ref().unwrap();
        assert!(bridge.peer_for(&first_key).unwrap().authorized());
        assert!(crate::trust::Store::load(&store).allowed("claude-code", &token));
    }

    #[test]
    fn stale_named_prompt_cannot_update_trust_for_the_next_peer() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("scene.json");
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        let (first, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(reply["error"]["code"], "approval_required");
        let (_, _, first_key) = host.waiting_app().unwrap();
        drop(first);
        let deadline = Instant::now() + Duration::from_secs(3);
        while host.waiting_app().is_some() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let (_second, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(reply["error"]["code"], "approval_required");
        let (_, _, second_key) = host.waiting_app().unwrap();
        assert_ne!(first_key, second_key);
        host.answer_ai_prompt_for(&first_key, Answer::Always);
        assert!(
            !crate::trust::Store::load(&host.editor.ai_trust.store).allowed("claude-code", &token)
        );
        assert!(!host.bridge.as_ref().unwrap().approved());
        assert_eq!(host.waiting_app().unwrap().2, second_key);
    }

    #[test]
    fn failed_persistence_only_changes_the_targeted_live_permissions() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("scene.json");
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        let (_first, _) = call(&mut host, &token, "scene_inspect", json!({}));
        let (_, _, first_key) = host.waiting_app().unwrap();
        let store = host.editor.ai_trust.store.clone();
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o644)).unwrap();
        host.answer_ai_prompt_for(&first_key, Answer::Always);
        let bridge = host.bridge.as_ref().unwrap();
        assert!(bridge.peer_for(&first_key).unwrap().authorized());
        assert!(host
            .editor
            .ai_trust
            .notice
            .starts_with(Text::AiAllowOnceFallback.plain()));
        let (_second, reply) = call(&mut host, &token, "scene_inspect", json!({}));
        assert_eq!(reply["error"]["code"], "approval_required");
        host.revoke_app("claude-code");
        assert!(!host.bridge.as_ref().unwrap().approved());
        assert!(host.bridge.as_ref().unwrap().authority().live());
        assert!(host.editor.ai_trust.notice.starts_with("Could not revoke"));
    }

    // A revoke written by another editor ends an Allow Always connection here.
    #[test]
    fn revoke_from_elsewhere_ends_a_remembered_connection() {
        let root = tempfile::tempdir().unwrap();
        let scene = root.path().join("Project").join("scene.json");
        std::fs::create_dir_all(scene.parent().unwrap()).unwrap();
        let mut host = listening(root.path(), &scene);
        let token = token(&host);
        crate::trust::Store::allow(&host.editor.ai_trust.store, "claude-code", &token).unwrap();
        let mut client =
            crate::connection::Client::open(host.bridge.as_ref().unwrap().locator_path()).unwrap();
        client.identify(json!({"name":"claude-code","token":token}));
        let ctx = egui::Context::default();
        let serve = |host: &mut Host, client: crate::connection::Client| {
            let worker = std::thread::spawn(move || {
                let mut client = client;
                let reply = client.call("scene_inspect", &json!({}));
                (client, reply)
            });
            let deadline = Instant::now() + Duration::from_secs(5);
            while !worker.is_finished() {
                host.service_bridge(&ctx);
                host.input = Default::default();
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            worker.join().unwrap()
        };
        let (client, reply) = serve(&mut host, client);
        assert_eq!(reply["ok"], true, "{reply}");
        std::thread::sleep(Duration::from_millis(20));
        // Hold this connection's authority: once revoked it drains, and the
        // host may retire and drop the bridge in the same service loop.
        let bridge = host.bridge.as_ref().unwrap();
        let authority = bridge.peer_for(&bridge.approved_peers()[0].key).unwrap();
        crate::trust::Store::revoke(&host.editor.ai_trust.store, "claude-code").unwrap();
        assert!(!authority.authorized());
        let (_, reply) = serve(&mut host, client);
        assert_eq!(reply["error"]["code"], "trust_revoked", "{reply}");

        // The peer sends the refusal before its transport worker clears live.
        let deadline = Instant::now() + Duration::from_secs(5);
        while authority.live() {
            assert!(Instant::now() < deadline, "revoked peer did not close");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
