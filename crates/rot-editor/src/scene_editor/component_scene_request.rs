//! One creator-controlled request to open or create a scene in this project.
use super::{scene_list::Listing, ComponentWorkspace};
use crate::bridge::{Authority, RequestLease};
use crate::scene_editor::{project_scenes::Job, project_startup::ScenePin};
use crate::strings::Text;
use eframe::egui;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

type RequestError = (String, String);

#[derive(Default)]
pub(super) struct SceneRequestReview {
    checking: Option<Checking>,
    pending: Option<Proposal>,
    notice: Option<ReviewNotice>,
    next_trust_check: Option<Instant>,
}

struct ReviewNotice {
    reason: String,
    agent_epoch: Option<u64>,
}

impl SceneRequestReview {
    fn withdraw_pending(&mut self, reason: String) {
        if let Some(proposal) = self.pending.take() {
            self.notice = Some(ReviewNotice {
                reason,
                agent_epoch: proposal.agent_epoch(),
            });
        }
    }

    fn agent_notice(&self, epoch: u64) -> Option<&str> {
        self.notice
            .as_ref()
            .filter(|notice| notice.agent_epoch == Some(epoch))
            .map(|notice| notice.reason.as_str())
    }
}

struct Source {
    authority: Authority,
    app: Option<String>,
    label: String,
    document_epoch: u64,
    revision: u64,
}

impl Source {
    fn matches_app(&self, app: Option<&str>) -> bool {
        app.is_none() || self.app.as_deref() == app
    }
}

struct Checking {
    source: Source,
    token: String,
    lease: RequestLease,
    job: Job<Result<ScenePin, RequestError>>,
}

struct Proposal {
    source: Source,
    target: Target,
}

impl Proposal {
    fn opens_in_agent(&self) -> bool {
        self.source
            .app
            .as_deref()
            .is_some_and(crate::trust::is_panel_name)
    }

    fn review_location(&self) -> &'static str {
        if self.opens_in_agent() {
            "Agent"
        } else {
            "AI Connection"
        }
    }

    fn agent_epoch(&self) -> Option<u64> {
        self.opens_in_agent().then_some(self.source.document_epoch)
    }

    fn receipt(&self) -> Value {
        let mut result = json!({
            "status": "awaiting_creator",
            "file": self.target.file(),
            "review": self.review_location(),
        });
        if let Target::Create { name, .. } = &self.target {
            result["name"] = json!(name);
        }
        result
    }
}

enum Target {
    Open(ScenePin),
    Create { name: String, file: String },
}

impl Target {
    fn review_action(&self) -> Text {
        match self {
            Self::Open(_) => Text::OpenRequestedScene,
            Self::Create { .. } => Text::ReviewNewSceneRequest,
        }
    }

    fn file(&self) -> &str {
        match self {
            Self::Open(pin) => pin.filename(),
            Self::Create { file, .. } => file,
        }
    }
}

fn error(code: &str, reason: impl Into<String>) -> RequestError {
    (code.into(), reason.into())
}

impl ComponentWorkspace {
    fn scene_request_available(&self) -> bool {
        self.ai_listening_allowed()
            && !self.ai_transition_pending()
            && !self.authored_edit_pending()
            && !self.runtime.in_play_mode()
            && self.prefab_stage.is_none()
    }

    fn request_source_changed(&self, source: &Source, check_trust: bool) -> Option<RequestError> {
        if source.document_epoch != self.document_epoch || self.prefab_stage.is_some() {
            return Some(error(
                "stale_session",
                "The open document changed. Inspect it again.",
            ));
        }
        if source.revision != self.session.revision() {
            return Some(error(
                "stale_revision",
                "The open scene changed. Ask for a fresh scene request.",
            ));
        }
        if !self.ai_listening_allowed()
            || source.authority.explicitly_disconnected()
            || check_trust && !source.authority.review_origin_valid()
        {
            return Some(error(
                "authority_revoked",
                "The app's scene request was withdrawn.",
            ));
        }
        None
    }

    fn scene_review_available(&self, target: &Target) -> bool {
        self.scene_request_available()
            && match target {
                Target::Open(_) => true,
                Target::Create { .. } => self.can_begin_scene_sibling(),
            }
    }

    fn scene_request_source(
        &self,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<Source, RequestError> {
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(error("stale_session", "Inspect the open scene again."));
        }
        let revision = super::mcp::decimal(&args["expected_revision"])
            .ok_or_else(|| error("invalid_arguments", "Supply the current scene revision."))?;
        if revision != self.session.revision() {
            return Err(error("stale_revision", "Inspect the open scene again."));
        }
        let review = &self.scene_request_review;
        if review.checking.is_some() || review.pending.is_some() {
            let location = review
                .pending
                .as_ref()
                .map_or("AI Connection", Proposal::review_location);
            return Err(error(
                "scene_request_busy",
                format!("Finish the previous scene request in {location}."),
            ));
        }
        if !self.scene_request_available() {
            return Err(error(
                "scene_request_unavailable",
                "Finish the current editor operation or stop Play before requesting a scene.",
            ));
        }
        if let Err(reason) = &self.startup_project {
            return Err(error("project_unavailable", reason.clone()));
        }
        let authority = lease
            .authority()
            .ok_or_else(|| error("authority_required", "Approve the app in AI Connection."))?;
        let label = lease
            .client_display_name()
            .or_else(|| {
                authority
                    .key()
                    .map(|(_, pid)| format!("AI app (process {pid})"))
            })
            .ok_or_else(|| error("authority_required", "Approve the app in AI Connection."))?;
        Ok(Source {
            app: authority.client_name(),
            authority,
            label,
            document_epoch: self.document_epoch,
            revision,
        })
    }

    fn prepare_scene_open(
        &self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: &RequestLease,
    ) -> Result<(Source, Job<Result<ScenePin, RequestError>>), RequestError> {
        let invalid = || {
            error(
                "invalid_arguments",
                "Supply the exact listed filename, listing ID and current scene guards.",
            )
        };
        if !args.as_object().is_some_and(|fields| fields.len() == 4) {
            return Err(invalid());
        }
        let file = args["file"].as_str().ok_or_else(invalid)?;
        rot_scene::validate_scene_file(file).map_err(|_| invalid())?;
        let listing = args["expected_listing"]
            .as_str()
            .filter(|id| id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or_else(invalid)?;
        let source = self.scene_request_source(token, args, lease)?;
        let project = self
            .startup_project
            .clone()
            .map_err(|reason| error("project_unavailable", reason))?;
        let active = self
            .path
            .file_name()
            .and_then(|file| file.to_str())
            .unwrap_or_default()
            .to_owned();
        let (file, listing, scope) = (file.to_owned(), listing.to_owned(), token.to_owned());
        let job = Job::start(ctx, move |cancel| {
            let result = (|| {
                let rows = project
                    .scene_rows(&active, cancel)
                    .map_err(|reason| error("scene_list_failed", reason))?;
                let current = Listing::new(&scope, rows);
                if !current.id.eq_ignore_ascii_case(&listing) {
                    return Err(error(
                        "listing_changed",
                        "The project scene list changed. List the saved scenes again.",
                    ));
                }
                let row = current
                    .rows
                    .iter()
                    .find(|row| row.filename == file)
                    .ok_or_else(|| {
                        error(
                            "scene_not_listed",
                            "Choose a file from the saved scene list.",
                        )
                    })?;
                if row.open {
                    return Err(error("scene_already_open", "That scene is already open."));
                }
                Ok(project.pin_scene(row))
            })();
            Ok(result)
        })
        .map_err(|reason| error("scene_list_failed", reason))?;
        Ok((source, job))
    }

    pub(in crate::scene_editor) fn dispatch_scene_open(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if lease.is_expired() {
            return;
        }
        self.poll_scene_requests(ctx, false);
        match self.prepare_scene_open(ctx, token, args, &lease) {
            Ok((source, job)) => {
                self.scene_request_review.notice = None;
                self.scene_request_review.checking = Some(Checking {
                    source,
                    token: token.to_owned(),
                    lease,
                    job,
                });
            }
            Err(failure) => {
                lease.respond(self.ai_response(token, Err(failure)));
            }
        }
    }

    pub(in crate::scene_editor) fn dispatch_scene_create(
        &mut self,
        ctx: &egui::Context,
        token: &str,
        args: &Value,
        lease: RequestLease,
    ) {
        if lease.is_expired() {
            return;
        }
        self.poll_scene_requests(ctx, false);
        let proposal = (|| {
            let invalid = || {
                error(
                    "invalid_arguments",
                    "Supply a scene name and the current scene guards.",
                )
            };
            if !args.as_object().is_some_and(|fields| fields.len() == 3) {
                return Err(invalid());
            }
            let name = args["name"].as_str().ok_or_else(invalid)?.trim();
            let file = super::component_new_scene::filename(name)
                .map_err(|reason| error("invalid_arguments", reason))?;
            let source = self.scene_request_source(token, args, &lease)?;
            Ok(Proposal {
                source,
                target: Target::Create {
                    name: name.to_owned(),
                    file,
                },
            })
        })();
        match proposal {
            Ok(proposal) => self.publish_scene_request(token, lease, proposal),
            Err(failure) => {
                lease.respond(self.ai_response(token, Err(failure)));
            }
        }
    }

    fn publish_scene_request(&mut self, token: &str, lease: RequestLease, proposal: Proposal) {
        let reply = self.ai_response(token, Ok(proposal.receipt()));
        lease.run_immediate(|| {
            self.scene_request_review.pending = Some(proposal);
            self.scene_request_review.notice = None;
            self.scene_request_review.next_trust_check = None;
            reply
        });
    }

    pub(in crate::scene_editor) fn poll_scene_requests(
        &mut self,
        ctx: &egui::Context,
        ai_paused: bool,
    ) {
        if let Some(checking) = self
            .scene_request_review
            .checking
            .take()
            .filter(|item| !item.lease.is_expired())
        {
            if ai_paused {
                checking.lease.respond(self.ai_response(
                    &checking.token,
                    Err(error("ai_paused", "The creator paused AI edits.")),
                ));
            } else if let Some(failure) = self.request_source_changed(&checking.source, false) {
                checking
                    .lease
                    .respond(self.ai_response(&checking.token, Err(failure)));
            } else if let Some(result) = checking.job.poll() {
                self.complete_scene_open(checking, result);
            } else {
                self.scene_request_review.checking = Some(checking);
            }
        }
        let Some(proposal) = &self.scene_request_review.pending else {
            return;
        };
        let now = Instant::now();
        let check_trust = self
            .scene_request_review
            .next_trust_check
            .is_none_or(|next| now >= next);
        if check_trust {
            self.scene_request_review.next_trust_check = Some(now + Duration::from_millis(500));
        }
        if let Some((_, reason)) = self.request_source_changed(&proposal.source, check_trust) {
            self.scene_request_review.withdraw_pending(reason);
        } else if let Some(next) = self.scene_request_review.next_trust_check {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
    }

    fn complete_scene_open(
        &mut self,
        checking: Checking,
        result: Result<Result<ScenePin, RequestError>, String>,
    ) {
        if let Some(failure) = self.request_source_changed(&checking.source, true) {
            checking
                .lease
                .respond(self.ai_response(&checking.token, Err(failure)));
            return;
        }
        let result = result
            .map_err(|reason| error("scene_list_failed", reason))
            .and_then(|result| result);
        match result {
            Ok(pin) => self.publish_scene_request(
                &checking.token,
                checking.lease,
                Proposal {
                    source: checking.source,
                    target: Target::Open(pin),
                },
            ),
            Err(failure) => {
                checking
                    .lease
                    .respond(self.ai_response(&checking.token, Err(failure)));
            }
        }
    }

    pub(in crate::scene_editor) fn clear_scene_requests(&mut self, app: Option<&str>) {
        let review = &mut self.scene_request_review;
        if review
            .checking
            .as_ref()
            .is_some_and(|item| item.source.matches_app(app))
        {
            review.checking = None;
        }
        if review
            .pending
            .as_ref()
            .is_some_and(|item| item.source.matches_app(app))
        {
            review.withdraw_pending(Text::SceneOpenRequestWithdrawn.plain().into());
        }
    }

    pub(in crate::scene_editor) fn show_scene_request(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(proposal) = &self.scene_request_review.pending else {
            if let Some(notice) = &self.scene_request_review.notice {
                ui.weak(&notice.reason);
            }
            return false;
        };
        let label = match &proposal.target {
            Target::Open(_) => Text::SceneOpenRequestedBy,
            Target::Create { .. } => Text::NewSceneRequestedBy,
        };
        ui.label(label.plain().replace("{app}", &proposal.source.label));
        ui.label(proposal.target.file());
        let (review, dismiss) = ui
            .horizontal_wrapped(|ui| {
                let review = ui
                    .add_enabled(
                        self.scene_review_available(&proposal.target),
                        egui::Button::new(proposal.target.review_action().plain()),
                    )
                    .on_disabled_hover_text(Text::SceneOpenRequestBusy.plain())
                    .clicked();
                let dismiss = ui.button(Text::DismissSceneOpenRequest.plain()).clicked();
                (review, dismiss)
            })
            .inner;
        if dismiss {
            self.scene_request_review.pending = None;
        } else if review {
            return self.accept_scene_request(ui.ctx());
        }
        false
    }

    pub(super) fn show_agent_scene_request(&mut self, ui: &mut egui::Ui) -> bool {
        if !self.ai_listening_allowed() {
            return false;
        }
        let Some(proposal) = self
            .scene_request_review
            .pending
            .as_ref()
            .filter(|proposal| proposal.agent_epoch() == Some(self.document_epoch))
        else {
            if let Some(reason) = self.scene_request_review.agent_notice(self.document_epoch) {
                ui.weak(reason);
            }
            return false;
        };
        let action = proposal.target.review_action().plain();
        let label = match &proposal.target {
            Target::Open(pin) => format!("{action} · {}", pin.filename()),
            Target::Create { .. } => action.to_owned(),
        };
        let entry = ui
            .add_enabled_ui(self.scene_review_available(&proposal.target), |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                crate::ui_kit::button(ui, &label)
            })
            .inner
            .on_disabled_hover_text(Text::SceneOpenRequestBusy.plain());
        crate::editor_theme::paint_focus_ring(ui, &entry);
        let clicked = entry.clicked();
        if let Target::Open(pin) = &proposal.target {
            if entry
                .intrinsic_size()
                .is_some_and(|size| size.x > entry.rect.width())
            {
                if !clicked
                    && entry.has_focus()
                    && entry.interact_rect.is_positive()
                    && !egui::Popup::is_any_open(ui.ctx())
                {
                    egui::Tooltip::for_widget(&entry).show(|ui| {
                        ui.set_max_width(ui.spacing().tooltip_width);
                        ui.add(egui::Label::new(pin.filename()).wrap());
                    });
                } else {
                    entry.on_hover_text(pin.filename());
                }
            }
        }
        clicked && self.accept_scene_request(ui.ctx())
    }

    fn accept_scene_request(&mut self, ctx: &egui::Context) -> bool {
        if !self
            .scene_request_review
            .pending
            .as_ref()
            .is_some_and(|proposal| self.scene_review_available(&proposal.target))
        {
            return false;
        }
        let Some(proposal) = self.scene_request_review.pending.take() else {
            return false;
        };
        let agent_epoch = proposal.agent_epoch();
        let Proposal { source, target } = proposal;
        if let Some((_, reason)) = self.request_source_changed(&source, false) {
            self.scene_request_review.notice = Some(ReviewNotice {
                reason,
                agent_epoch,
            });
            return false;
        }
        // Order the creator's click against an explicit disconnect. The
        // native dialog owns the request after this admission.
        let Some(target) = source.authority.admit_local_review(|| target) else {
            self.scene_request_review.notice = Some(ReviewNotice {
                reason: Text::SceneOpenRequestWithdrawn.plain().into(),
                agent_epoch,
            });
            return false;
        };
        match target {
            Target::Open(pin) => self.open_requested_scene(ctx, pin, agent_epoch),
            Target::Create { name, .. } => self.begin_requested_new_scene(name),
        }
    }

    fn open_requested_scene(
        &mut self,
        ctx: &egui::Context,
        pin: ScenePin,
        agent_epoch: Option<u64>,
    ) -> bool {
        match self.startup_project.clone().and_then(|project| {
            crate::scene_editor::project_scenes::Picker::open_requested(
                ctx, project, &self.path, pin,
            )
        }) {
            Ok(picker) => {
                self.scene_picker = Some(picker);
                true
            }
            Err(reason) => {
                self.scene_request_review.notice = Some(ReviewNotice {
                    reason,
                    agent_epoch,
                });
                false
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::bridge::tests::{approved, frame, receive};
    use crate::scene_editor::{Host, SceneEditor};
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    #[test]
    fn stale_creation_notice_in_agent_belongs_to_the_origin_document() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("current")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut workspace =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let revision = workspace.session.revision();
        workspace.create(super::super::Action::CreateCube, None);
        assert_ne!(workspace.session.revision(), revision);
        let epoch = workspace.document_epoch;
        let stale = "The open scene changed. Ask for a fresh scene request.";

        for (app, expected) in [
            ("External Assistant", None),
            ("rot-panel-codex-000000000000000000000001", Some(stale)),
        ] {
            workspace.scene_request_review.pending = Some(Proposal {
                source: Source {
                    authority: Authority::test_approved(),
                    app: Some(app.into()),
                    label: app.into(),
                    document_epoch: epoch,
                    revision,
                },
                target: Target::Create {
                    name: "Landing".into(),
                    file: "Landing.scene.json".into(),
                },
            });
            workspace.poll_scene_requests(&egui::Context::default(), false);
            let review = &workspace.scene_request_review;
            assert!(review.pending.is_none());
            assert_eq!(review.agent_notice(epoch), expected);
            assert_eq!(review.agent_notice(epoch + 1), None);
            assert_eq!(review.notice.as_ref().unwrap().reason, stale);
        }
    }

    #[test]
    fn scene_requests_are_passive_and_stay_with_the_origin_document() {
        let project = tempfile::tempdir().unwrap();
        let original = project.path().join("scene.json");
        let next = project.path().join("Second Room.scene.json");
        for (path, id) in [(&original, "original"), (&next, "second-room")] {
            ComponentScene::from_legacy(&Session::new(Scene::empty(id)).unwrap())
                .unwrap()
                .save_new(path)
                .unwrap();
        }
        let before = [
            std::fs::read(&original).unwrap(),
            std::fs::read(&next).unwrap(),
        ];
        let ctx = egui::Context::default();
        let mut host = Host {
            editor: SceneEditor::with_component_for_test(
                original.clone(),
                ComponentSession::open(&original).unwrap(),
            ),
            input: Default::default(),
            bridge: None,
        };
        host.connect_adapter(&ctx).unwrap();
        let (mut client, binding) = approved(host.bridge.as_ref().unwrap());
        let begin_call = |host: &mut Host, client: &mut _, op, args| {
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
            deadline
        };
        let call = |host: &mut Host, client: &mut _, op, args| {
            let deadline = begin_call(host, client, op, args);
            while host.editor.component.as_ref().is_some_and(|component| {
                component.ai_scene_list.is_some()
                    || component.scene_request_review.checking.is_some()
            }) {
                assert!(
                    Instant::now() < deadline,
                    "scene request worker did not finish"
                );
                host.logic_tick(&ctx);
                std::thread::sleep(Duration::from_millis(2));
            }
            receive(client)
        };
        let list = call(&mut host, &mut client, "project_scene_list", json!({}));
        let pins = json!({
            "file": "Second Room.scene.json",
            "expected_listing": list["result"]["listing"],
            "expected_session_token": list["result"]["session_token"],
            "expected_revision": list["result"]["revision"],
        });
        let mut stale = pins.clone();
        stale["expected_listing"] = json!("0".repeat(64));
        assert_eq!(
            call(&mut host, &mut client, "project_scene_open_request", stale)["error"]["code"],
            "listing_changed"
        );
        let mut unlisted = pins.clone();
        unlisted["file"] = json!("Unlisted Room.scene.json");
        assert_eq!(
            call(
                &mut host,
                &mut client,
                "project_scene_open_request",
                unlisted
            )["error"]["code"],
            "scene_not_listed"
        );
        begin_call(
            &mut host,
            &mut client,
            "project_scene_open_request",
            pins.clone(),
        );
        assert!(host
            .editor
            .component
            .as_ref()
            .unwrap()
            .scene_request_review
            .checking
            .is_some());
        host.editor.ai_status.paused = true;
        host.logic_tick(&ctx);
        assert_eq!(receive(&mut client)["error"]["code"], "ai_paused");
        assert!(host
            .editor
            .component
            .as_ref()
            .unwrap()
            .scene_request_review
            .pending
            .is_none());
        host.editor.ai_status.paused = false;
        let create = call(
            &mut host,
            &mut client,
            "project_scene_create_request",
            json!({
                "name": " Landing.scene.json.scene.json ",
                "expected_session_token": pins["expected_session_token"],
                "expected_revision": pins["expected_revision"],
            }),
        );
        assert_eq!(create["result"]["status"], "awaiting_creator", "{create}");
        let name = create["result"]["name"].as_str().unwrap();
        let file = create["result"]["file"].as_str().unwrap();
        assert_eq!(name, "Landing.scene.json.scene.json");
        assert_eq!(
            file,
            super::super::component_new_scene::filename(name).unwrap()
        );
        assert!(!project.path().join(file).exists());
        assert_eq!(
            call(
                &mut host,
                &mut client,
                "project_scene_open_request",
                pins.clone()
            )["error"]["code"],
            "scene_request_busy"
        );
        let component = host.editor.component.as_mut().unwrap();
        assert!(
            component.new_scene.is_none(),
            "the proposal opened the dialog"
        );
        let grant =
            crate::scene_editor::persistence_commands::SaveGrant::new(project.path()).unwrap();
        let token = pins["expected_session_token"].as_str().unwrap();
        let persistence = component.inspect_persistence(token, &json!({}), Some(&grant));
        let (lease, mut saved) =
            crate::bridge::preparing_test_lease(Instant::now() + Duration::from_secs(5));
        component.dispatch_save(
            &ctx,
            token,
            json!({
                "expected_session_token": token,
                "expected_revision": pins["expected_revision"],
                "expected_persistence_token": persistence["result"]["persistence_token"],
            }),
            Some(&grant),
            lease,
        );
        assert!(component.pending_save.is_some());
        assert!(!component.accept_scene_request(&ctx));
        assert!(
            component.scene_request_review.pending.is_some(),
            "save discarded the proposal"
        );
        let save_deadline = Instant::now() + Duration::from_secs(5);
        while component.pending_save.is_some() {
            assert!(Instant::now() < save_deadline);
            component.poll_save(Some(&grant), true);
            std::thread::yield_now();
        }
        assert_eq!(saved().unwrap()["error"]["code"], "ai_paused");
        assert!(component.accept_scene_request(&ctx));
        assert!(component.new_scene.take().is_some());
        assert!(!project.path().join(file).exists());
        let reply = call(
            &mut host,
            &mut client,
            "project_scene_open_request",
            pins.clone(),
        );
        assert_eq!(reply["result"]["status"], "awaiting_creator", "{reply}");
        assert_eq!(reply["result"]["file"], "Second Room.scene.json");
        assert_eq!(
            call(&mut host, &mut client, "project_scene_open_request", pins)["error"]["code"],
            "scene_request_busy"
        );
        let component = host.editor.component.as_ref().unwrap();
        assert_eq!(component.path, original);
        assert!(component.scene_picker.is_none());
        assert_eq!(
            [
                std::fs::read(&original).unwrap(),
                std::fs::read(&next).unwrap()
            ],
            before
        );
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
        let component = host.editor.component.as_mut().unwrap();
        assert!(
            component.scene_request_review.pending.is_some(),
            "normal peer exit retired local review"
        );
        component.document_epoch += 1;
        assert!(!component.accept_scene_request(&ctx));
        assert!(component.scene_request_review.pending.is_none());
        assert!(component.scene_picker.is_none());
        assert_eq!(component.path, original);
    }
}
