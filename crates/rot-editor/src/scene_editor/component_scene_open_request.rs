//! One creator-controlled request to open a listed scene in this editor.
use super::{scene_list::Listing, ComponentWorkspace};
use crate::bridge::{Authority, RequestLease};
use crate::scene_editor::{project_scenes::Job, project_startup::ScenePin};
use crate::strings::Text;
use eframe::egui;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

type RequestError = (String, String);

#[derive(Default)]
pub(super) struct SceneOpenReview {
    checking: Option<Checking>,
    pending: Option<Proposal>,
    notice: Option<String>,
    next_trust_check: Option<Instant>,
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
    pin: ScenePin,
}

fn error(code: &str, reason: impl Into<String>) -> RequestError {
    (code.into(), reason.into())
}

impl ComponentWorkspace {
    fn scene_open_available(&self) -> bool {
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
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(error("stale_session", "Inspect the open scene again."));
        }
        let revision = super::mcp::decimal(&args["expected_revision"]).ok_or_else(invalid)?;
        if revision != self.session.revision() {
            return Err(error("stale_revision", "Inspect the open scene again."));
        }
        if self.scene_open_review.checking.is_some() || self.scene_open_review.pending.is_some() {
            return Err(error(
                "scene_request_busy",
                "Finish the previous scene request in AI Connection.",
            ));
        }
        if !self.scene_open_available() {
            return Err(error(
                "scene_request_unavailable",
                "Finish the current editor operation or stop Play before requesting a scene.",
            ));
        }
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
        let source = Source {
            app: authority.client_name(),
            authority,
            label,
            document_epoch: self.document_epoch,
            revision,
        };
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
        self.poll_scene_open(ctx, false);
        match self.prepare_scene_open(ctx, token, args, &lease) {
            Ok((source, job)) => {
                self.scene_open_review.notice = None;
                self.scene_open_review.checking = Some(Checking {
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

    pub(in crate::scene_editor) fn poll_scene_open(
        &mut self,
        ctx: &egui::Context,
        ai_paused: bool,
    ) {
        if let Some(checking) = self
            .scene_open_review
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
                self.scene_open_review.checking = Some(checking);
            }
        }
        let Some(proposal) = &self.scene_open_review.pending else {
            return;
        };
        let now = Instant::now();
        let check_trust = self
            .scene_open_review
            .next_trust_check
            .is_none_or(|next| now >= next);
        if check_trust {
            self.scene_open_review.next_trust_check = Some(now + Duration::from_millis(500));
        }
        if let Some((_, reason)) = self.request_source_changed(&proposal.source, check_trust) {
            self.scene_open_review.pending = None;
            self.scene_open_review.notice = Some(reason);
        } else if let Some(next) = self.scene_open_review.next_trust_check {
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
            Ok(pin) => {
                let reply = self.ai_response(
                    &checking.token,
                    Ok(json!({
                        "status": "awaiting_creator",
                        "file": pin.filename(),
                        "review": "AI Connection"
                    })),
                );
                checking.lease.run_immediate(|| {
                    self.scene_open_review.pending = Some(Proposal {
                        source: checking.source,
                        pin,
                    });
                    self.scene_open_review.next_trust_check = None;
                    reply
                });
            }
            Err(failure) => {
                checking
                    .lease
                    .respond(self.ai_response(&checking.token, Err(failure)));
            }
        }
    }

    pub(in crate::scene_editor) fn clear_scene_open_request(&mut self, app: Option<&str>) {
        let review = &mut self.scene_open_review;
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
            review.pending = None;
            review.notice = Some(Text::SceneOpenRequestWithdrawn.plain().into());
        }
    }

    pub(in crate::scene_editor) fn show_scene_open_request(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(proposal) = &self.scene_open_review.pending else {
            if let Some(notice) = &self.scene_open_review.notice {
                ui.weak(notice);
            }
            return false;
        };
        ui.label(
            Text::SceneOpenRequestedBy
                .plain()
                .replace("{app}", &proposal.source.label),
        );
        ui.label(proposal.pin.filename());
        let (open, dismiss) = ui
            .horizontal_wrapped(|ui| {
                let open = ui
                    .add_enabled(
                        self.scene_open_available(),
                        egui::Button::new(Text::OpenRequestedScene.plain()),
                    )
                    .on_disabled_hover_text(Text::SceneOpenRequestBusy.plain())
                    .clicked();
                let dismiss = ui.button(Text::DismissSceneOpenRequest.plain()).clicked();
                (open, dismiss)
            })
            .inner;
        if dismiss {
            self.scene_open_review.pending = None;
        } else if open {
            return self.accept_scene_open(ui.ctx());
        }
        false
    }

    fn accept_scene_open(&mut self, ctx: &egui::Context) -> bool {
        if !self.scene_open_available() {
            return false;
        }
        let Some(Proposal { source, pin }) = self.scene_open_review.pending.take() else {
            return false;
        };
        if let Some((_, reason)) = self.request_source_changed(&source, false) {
            self.scene_open_review.notice = Some(reason);
            return false;
        }
        // Order the creator's click against an explicit disconnect. The
        // native picker owns the request after this admission.
        let Some(pin) = source.authority.admit_local_review(|| pin) else {
            self.scene_open_review.notice = Some(Text::SceneOpenRequestWithdrawn.plain().into());
            return false;
        };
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
                self.scene_open_review.notice = Some(reason);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::tests::{approved, frame, receive};
    use crate::scene_editor::{Host, SceneEditor};
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    #[test]
    fn listed_scene_open_is_passive_and_stays_with_the_origin_document() {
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
                component.ai_scene_list.is_some() || component.scene_open_review.checking.is_some()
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
            .scene_open_review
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
            .scene_open_review
            .pending
            .is_none());
        host.editor.ai_status.paused = false;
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
            component.scene_open_review.pending.is_some(),
            "normal peer exit retired local review"
        );
        component.document_epoch += 1;
        assert!(!component.accept_scene_open(&ctx));
        assert!(component.scene_open_review.pending.is_none());
        assert!(component.scene_picker.is_none());
        assert_eq!(component.path, original);
    }
}
