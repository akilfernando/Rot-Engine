//! A build request offers the existing Build card to the creator.
use super::{Action, ComponentWorkspace};
use crate::bridge::RequestLease;
use crate::scene_editor::asset_commands::decimal;
use crate::scene_editor::component_build::RequestedBuild;
use crate::strings::Text;
use eframe::egui;
use rot_assets::AssetStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

type RequestError = (String, String);

#[derive(Default)]
pub(super) struct BuildReview {
    sequence: u64,
    pending: Option<Proposal>,
    attached: Option<RequestScope>,
    cancelled: Option<(RequestScope, &'static str)>,
    next_trust_check: Option<Instant>,
}

struct Proposal {
    build: RequestedBuild,
    document_epoch: u64,
    app_label: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RequestScope {
    id: u64,
    document_epoch: u64,
}

impl Proposal {
    fn is_docked(&self) -> bool {
        self.build
            .app
            .as_deref()
            .is_some_and(crate::trust::is_panel_name)
    }

    fn review_location(&self) -> &'static str {
        if self.is_docked() {
            "Agent"
        } else {
            "AI Connection"
        }
    }

    fn scope(&self) -> RequestScope {
        RequestScope {
            id: self.build.id,
            document_epoch: self.document_epoch,
        }
    }
}

fn error(code: &str, message: impl Into<String>) -> RequestError {
    (code.into(), message.into())
}

fn request_id(token: &str, sequence: u64) -> u64 {
    let mut digest = Sha256::new();
    digest.update(token.as_bytes());
    digest.update(sequence.to_le_bytes());
    let bytes: [u8; 8] = digest.finalize()[..8].try_into().expect("SHA-256 prefix");
    // Keep IDs safe to round trip in JSON clients that represent numbers as f64.
    (u64::from_le_bytes(bytes) & ((1 << 53) - 1)).max(1)
}

impl BuildReview {
    fn cancel_pending(&mut self, reason: &'static str) {
        if let Some(proposal) = self.pending.take() {
            self.cancelled = Some((proposal.scope(), reason));
        }
    }
}

impl ComponentWorkspace {
    #[cfg(test)]
    pub(in crate::scene_editor) fn build_ui_for_test(
        &mut self,
    ) -> &mut crate::scene_editor::component_build::BuildUi {
        &mut self.build
    }

    fn build_request_eligible(&self) -> Result<(), RequestError> {
        if self.ai_transition_pending()
            || self.authored_edit_pending()
            || self.prefab_stage.is_some()
            || self.build.progress().is_some()
        {
            return Err(error(
                "build_busy",
                "Finish the current editor operation before requesting a build.",
            ));
        }
        if self.session.path().is_none() || self.session.is_dirty() {
            return Err(error(
                "scene_unsaved",
                "Save the open scene before requesting a build.",
            ));
        }
        if self.any_unsaved_scene() {
            return Err(error(
                "scene_unsaved",
                "Another open scene is unsaved. Ask the creator to choose Save All Scenes.",
            ));
        }
        if self.assets_loading() {
            return Err(error(
                "assets_loading",
                "Wait for Assets to finish importing.",
            ));
        }
        if let Err(reason) = &self.startup_project {
            return Err(error("project_unavailable", reason.clone()));
        }
        Ok(())
    }

    fn check_build_request_readiness(&self) -> Result<(), RequestError> {
        if let Some(proposal) = &self.build_review.pending {
            return Err(error(
                "build_request_busy",
                format!(
                    "Finish the current build request in {}.",
                    proposal.review_location()
                ),
            ));
        }
        self.build_request_eligible()
    }

    pub(super) fn build_request_readiness(&self) -> Value {
        match self.check_build_request_readiness() {
            Ok(()) => json!({"state": "available"}),
            Err((code, message)) => {
                json!({"state": "blocked", "reason": {"code": code, "message": message}})
            }
        }
    }

    fn prepare_build_proposal(
        &self,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<(u64, Proposal), RequestError> {
        if !args.as_object().is_some_and(|args| args.len() == 3) {
            return Err(error(
                "invalid_arguments",
                "Supply the session, scene and asset guards.",
            ));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(error("stale_session", "Inspect the open scene again."));
        }
        let scene_revision = decimal(&args["expected_revision"], "expected_revision")?;
        if scene_revision != self.session.revision() {
            return Err(error("stale_revision", "Inspect the open scene again."));
        }
        let asset_revision = decimal(&args["expected_asset_revision"], "expected_asset_revision")?;
        if asset_revision != self.assets.as_ref().map_or(0, AssetStore::revision) {
            return Err(error(
                "stale_asset_revision",
                "Inspect the project assets again.",
            ));
        }
        self.check_build_request_readiness()?;
        let origin = lease
            .authority()
            .ok_or_else(|| error("authority_required", "Approve this app in AI Connection."))?;
        let app_label = lease
            .client_display_name()
            .or_else(|| {
                origin
                    .key()
                    .map(|(_, pid)| format!("AI app (process {pid})"))
            })
            .ok_or_else(|| error("authority_required", "Approve this app in AI Connection."))?;
        let sequence = self.build_review.sequence.checked_add(1).ok_or_else(|| {
            error(
                "build_request_unavailable",
                "Reopen the scene to request another build.",
            )
        })?;
        Ok((
            sequence,
            Proposal {
                build: RequestedBuild {
                    id: request_id(token, sequence),
                    app: origin.client_name(),
                    origin,
                    scene_revision,
                    asset_revision,
                    asset_identity: self.assets.as_ref().map(AssetStore::state_identity),
                },
                document_epoch: self.document_epoch,
                app_label,
            },
        ))
    }

    pub(in crate::scene_editor) fn dispatch_build_request(
        &mut self,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        self.poll_build_review();
        match self.prepare_build_proposal(token, args, &lease) {
            Ok((sequence, proposal)) => {
                let response = self.ai_response(
                    token,
                    Ok(json!({
                        "request_id": proposal.build.id,
                        "state": "awaiting_review",
                        "review": format!("{} → Review Build Request", proposal.review_location()),
                    })),
                );
                lease.run_immediate(|| {
                    self.build_review.sequence = sequence;
                    self.build_review.pending = Some(proposal);
                    self.build_review.next_trust_check = None;
                    response
                });
            }
            Err(reason) => {
                lease.respond(self.ai_response(token, Err(reason)));
            }
        }
    }

    pub(in crate::scene_editor) fn inspect_build_request(
        &self,
        token: &str,
        args: &Value,
    ) -> Value {
        let id = args["request_id"].as_u64().filter(|id| *id != 0);
        let result = match id.filter(|_| args.as_object().is_some_and(|map| map.len() == 1)) {
            Some(id) => self.build_request_status(id).ok_or_else(|| {
                error(
                    "unknown_build_request",
                    "No build request with that ID is available in this scene.",
                )
            }),
            None => Err(error(
                "invalid_arguments",
                "Supply a positive integer request_id.",
            )),
        };
        self.ai_response(token, result)
    }

    fn build_request_status(&self, id: u64) -> Option<Value> {
        let scope = RequestScope {
            id,
            document_epoch: self.document_epoch,
        };
        if self.build_review.attached == Some(scope) {
            return self.build.requested_build_status(id);
        }
        if self
            .build_review
            .pending
            .as_ref()
            .is_some_and(|proposal| proposal.scope() == scope)
        {
            return Some(json!({"request_id": id, "state": "awaiting_review", "published": false}));
        }
        self.build_review.cancelled
            .filter(|(cancelled, _)| *cancelled == scope)
            .map(|(_, reason)| json!({"request_id": id, "state": "cancelled", "published": false, "reason": reason}))
    }

    pub(in crate::scene_editor) fn cancel_build_for_retirement(&self) {
        self.build.cancel_requested_worker();
    }

    pub(in crate::scene_editor) fn requested_build_draining(&self) -> bool {
        self.build.has_requested_worker()
    }

    pub(super) fn poll_build_review(&mut self) {
        if self
            .build_review
            .attached
            .is_some_and(|scope| scope.document_epoch != self.document_epoch)
        {
            self.build.cancel_unstarted_requested_build(None);
            self.build_review.attached = None;
        }
        let Some(proposal) = &self.build_review.pending else {
            return;
        };
        let now = Instant::now();
        let check_trust = self
            .build_review
            .next_trust_check
            .is_none_or(|next| now >= next);
        if check_trust {
            self.build_review.next_trust_check = Some(now + Duration::from_millis(500));
        }
        let reason = if !self.ai_listening_allowed()
            || proposal.build.origin.explicitly_disconnected()
            || proposal.document_epoch != self.document_epoch
            || check_trust && !proposal.build.origin.review_origin_valid()
        {
            "The build request's connection or document changed."
        } else if self.any_unsaved_scene()
            || proposal.build.scene_revision != self.session.revision()
            || proposal.build.asset_identity != self.assets.as_ref().map(AssetStore::state_identity)
        {
            "The saved scene or assets changed. Ask for a fresh build request."
        } else {
            return;
        };
        self.build_review.cancel_pending(reason);
    }

    pub(in crate::scene_editor) fn clear_build_request(&mut self, app: Option<&str>) {
        if self
            .build_review
            .pending
            .as_ref()
            .is_some_and(|proposal| app.is_none() || proposal.build.app.as_deref() == app)
        {
            self.build_review
                .cancel_pending("The app's build request was withdrawn.");
        }
        self.build.cancel_unstarted_requested_build(app);
    }

    pub(in crate::scene_editor) fn show_build_review_entry(&mut self, ui: &mut egui::Ui) {
        let Some(proposal) = &self.build_review.pending else {
            return;
        };
        ui.label(
            Text::BuildRequestedBy
                .plain()
                .replace("{app}", &proposal.app_label),
        );
        let (review, discard) = ui
            .horizontal_wrapped(|ui| {
                let review = self.build_review_button(ui, false);
                (
                    review.clicked(),
                    ui.button(Text::DismissBuildRequest.plain()).clicked(),
                )
            })
            .inner;
        if discard {
            self.build_review
                .cancel_pending("The creator dismissed the build request.");
        } else if review {
            self.open_pending_build_review();
        }
    }

    pub(super) fn show_agent_build_review_entry(&mut self, ui: &mut egui::Ui) {
        let available = self.build_review.pending.as_ref().is_some_and(|proposal| {
            proposal.is_docked()
                && proposal.document_epoch == self.document_epoch
                && self.ai_listening_allowed()
        });
        if available && self.build_review_button(ui, true).clicked() {
            self.open_pending_build_review();
        }
    }

    fn build_review_button(&self, ui: &mut egui::Ui, in_agent: bool) -> egui::Response {
        let blocked = self.build_request_eligible().err();
        let label = Text::ReviewBuildRequest.plain();
        let response = if in_agent {
            ui.add_enabled_ui(blocked.is_none(), |ui| crate::ui_kit::button(ui, label))
                .inner
        } else {
            ui.add_enabled(blocked.is_none(), egui::Button::new(label))
        };
        crate::editor_theme::paint_focus_ring(ui, &response);
        match blocked {
            Some((_, reason)) => response.on_disabled_hover_text(reason),
            None => response,
        }
    }

    fn open_pending_build_review(&mut self) {
        self.poll_build_review();
        if self.build_request_eligible().is_err() {
            return;
        }
        if self
            .build_review
            .pending
            .as_ref()
            .is_some_and(|proposal| !proposal.build.origin.review_origin_valid())
        {
            self.build_review
                .cancel_pending("The app no longer has access to the build request.");
        }
        let Some(proposal) = self.build_review.pending.take() else {
            return;
        };
        let scope = proposal.scope();
        self.command(Action::Export);
        if self.build.attach_requested_build(proposal.build) {
            self.build_review.attached = Some(scope);
        } else {
            self.build_review.cancelled = Some((scope, "The requested Build card could not open."));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::bridge::tests::{approved, frame, receive};
    use crate::bridge::Authority;
    use crate::scene_editor::play_checks::suite::tests::Project;
    use crate::scene_editor::{Host, OpenedScene, SceneEditor};
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use std::time::{Duration, Instant};

    #[test]
    fn build_receipt_never_reappears_across_prefab_mode() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("host")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut workspace =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        workspace.create(Action::CreateCube, None);
        let object = workspace.selection_anchor.clone().unwrap();
        let asset = workspace.save_prefab(&object, None).unwrap();
        workspace.session.save_recorded(&path).unwrap();

        let id = 123;
        workspace.command(Action::Export);
        assert!(workspace.build.attach_requested_build(RequestedBuild {
            id,
            origin: Authority::test_approved(),
            app: None,
            scene_revision: workspace.session.revision(),
            asset_revision: workspace.assets.as_ref().map_or(0, AssetStore::revision),
            asset_identity: workspace.assets.as_ref().map(AssetStore::state_identity),
        }));
        workspace.build_review.attached = Some(RequestScope {
            id,
            document_epoch: workspace.document_epoch,
        });
        workspace.build.cancel_unstarted_requested_build(None);
        assert_eq!(
            workspace.build_request_status(id).unwrap()["state"],
            "cancelled"
        );
        workspace.open_prefab_stage(&asset).unwrap();
        assert!(workspace.build_request_status(id).is_none());
        workspace.leave_prefab_stage().unwrap();
        assert!(workspace.build_request_status(id).is_none());
    }

    #[test]
    fn build_request_readiness_matches_the_live_gate_without_changing_state() {
        let project = Project::new();
        project.scene("room", None);
        let path = project.root.join("room.scene.json");
        let mut workspace =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let guards = |workspace: &ComponentWorkspace| {
            json!({
                "expected_session_token":"test-token",
                "expected_revision":workspace.session.revision().to_string(),
                "expected_asset_revision":workspace.assets.as_ref().map_or(0, AssetStore::revision).to_string(),
            })
        };
        let submit = |workspace: &mut ComponentWorkspace, args: &Value| {
            let (lease, mut reply, _origin) = crate::bridge::owned_test_lease_from_app(
                Instant::now() + Duration::from_secs(5),
                Some("claude-code"),
            );
            workspace.dispatch_build_request("test-token", args, lease);
            reply().expect("request dispatch responds immediately")
        };
        let review_state = |workspace: &ComponentWorkspace| {
            let review = &workspace.build_review;
            (
                review.pending.as_ref().map(|proposal| proposal.build.id),
                review.sequence,
                review.next_trust_check,
            )
        };
        let inspect = |workspace: &mut ComponentWorkspace| {
            let build = workspace.build.inspect();
            let card_open = workspace.build.is_open();
            let review = review_state(workspace);
            let files = project.files();
            let result = workspace.ai_command("test-token", "creation_export_inspect", &json!({}));
            assert_eq!(result["ok"], true, "{result}");
            assert_eq!(result["result"]["build"], build);
            assert_eq!(workspace.build.inspect(), build);
            assert_eq!(workspace.build.is_open(), card_open);
            assert_eq!(review_state(workspace), review);
            assert_eq!(project.files(), files);
            result["result"]["request_readiness"].clone()
        };
        let assert_blocked = |workspace: &mut ComponentWorkspace, code: &str| {
            let readiness = inspect(workspace);
            let args = guards(workspace);
            let refused = submit(workspace, &args);
            assert_eq!(refused["error"]["code"], code, "{refused}");
            assert_eq!(
                readiness,
                json!({"state":"blocked","reason":{
                    "code":code, "message":refused["error"]["message"],
                }})
            );
        };
        assert!(workspace.assets_loading());
        assert_blocked(&mut workspace, "assets_loading");
        let (assets, _) = AssetStore::open_project(&project.root).unwrap();
        workspace.assets = Some(assets);
        assert_eq!(inspect(&mut workspace), json!({"state":"available"}));

        workspace.create(Action::CreateCube, None);
        assert!(workspace.session.is_dirty());
        assert_blocked(&mut workspace, "scene_unsaved");
        workspace.session.save_recorded(&path).unwrap();
        assert_eq!(inspect(&mut workspace), json!({"state":"available"}));

        let args = guards(&workspace);
        let started = submit(&mut workspace, &args);
        assert_eq!(started["result"]["state"], "awaiting_review", "{started}");
        assert_blocked(&mut workspace, "build_request_busy");
        assert!(workspace.build_request_eligible().is_ok());
        for (key, rejected, code) in [
            ("expected_session_token", "previous", "stale_session"),
            ("expected_revision", "99", "stale_revision"),
            ("expected_asset_revision", "99", "stale_asset_revision"),
        ] {
            let mut stale = args.clone();
            stale[key] = json!(rejected);
            assert_eq!(submit(&mut workspace, &stale)["error"]["code"], code);
        }
        assert_eq!(
            review_state(&workspace).0,
            started["result"]["request_id"].as_u64()
        );
        assert!(!workspace.build.is_open());
        assert!(workspace.build.progress().is_none());

        workspace.clear_build_request(None);
        workspace.command(Action::Export);
        assert!(workspace.build.is_open());
        assert_blocked(&mut workspace, "build_busy");
    }

    #[test]
    fn requested_build_is_passive_and_retires_with_its_document() {
        let project = tempfile::tempdir().unwrap();
        let original = project.path().join("scene.json");
        let next = project.path().join("next.scene.json");
        for (path, id) in [(&original, "original"), (&next, "next")] {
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
        let component = host.editor.component.as_mut().unwrap();
        component.asset_watcher = None;
        component.asset_error = Some("No catalog in fixture".into());
        host.connect_adapter(&ctx).unwrap();
        let (mut client, binding) = approved(host.bridge.as_ref().unwrap());
        let call = |host: &mut Host, client: &mut _, op, args| {
            host.input.observe(&egui::RawInput::default(), &ctx);
            crate::connection::send(client, &frame(&binding, op, args)).unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            assert_eq!(
                host.bridge
                    .as_mut()
                    .unwrap()
                    .wait_for_request(deadline)
                    .as_deref(),
                Some(op)
            );
            host.service_bridge(&ctx);
            receive(client)
        };
        let scene = call(&mut host, &mut client, "scene_inspect", json!({}));
        let token = scene["result"]["session_token"].as_str().unwrap();
        let pins = json!({
            "expected_session_token": token,
            "expected_revision": scene["result"]["revision"],
            "expected_asset_revision": "0",
        });
        let mut bad = pins.clone();
        bad["destination"] = json!("earlier-build");
        assert_eq!(
            call(&mut host, &mut client, "creation_build_request", bad)["error"]["code"],
            "invalid_arguments"
        );
        let proposal = call(
            &mut host,
            &mut client,
            "creation_build_request",
            pins.clone(),
        );
        assert_eq!(proposal["result"]["state"], "awaiting_review", "{proposal}");
        let id = proposal["result"]["request_id"].as_u64().unwrap();
        let component = host.editor.component.as_ref().unwrap();
        assert!(!component.build.is_open());
        assert!(component.build.progress().is_none());
        let second = call(&mut host, &mut client, "creation_build_request", pins);
        assert_eq!(second["error"]["code"], "build_request_busy");
        let pending = call(
            &mut host,
            &mut client,
            "creation_build_request_inspect",
            json!({"request_id": id}),
        );
        assert_eq!(pending["result"]["state"], "awaiting_review");
        drop(client);
        let deadline = Instant::now() + Duration::from_secs(5);
        while host
            .bridge
            .as_ref()
            .is_some_and(|bridge| bridge.has_peers())
        {
            assert!(Instant::now() < deadline, "peer did not finish");
            host.logic_tick(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(host
            .editor
            .component
            .as_ref()
            .unwrap()
            .build_review
            .pending
            .is_some());
        host.editor.open_document(OpenedScene::open(&next).unwrap());
        while host.component_replacement_pending() {
            assert!(
                Instant::now() < deadline,
                "the unstarted request held the old document"
            );
            host.logic_tick(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        let component = host.editor.component.as_ref().unwrap();
        assert_eq!(component.path, next);
        assert!(component.build_review.pending.is_none());
        assert_eq!(
            component.inspect_build_request("next", &json!({"request_id": id}))["error"]["code"],
            "unknown_build_request"
        );
    }
}
