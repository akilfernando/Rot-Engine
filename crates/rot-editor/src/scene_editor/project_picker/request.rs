//! One creator-confirmed request, owned and reported by the Hub.
use super::{egui, OpenedScene, ProjectForm, ProjectPicker, Workspace};
use std::{io::Write, path::PathBuf};

#[cfg(windows)]
use super::request_lock::Claim as RequestLock;
#[cfg(target_os = "linux")]
use rustix::fd::OwnedFd as RequestLock;

pub(super) struct NewProjectRequest {
    // Only this form can produce a creation event for the request.
    form: Option<ProjectForm>,
    output: Box<dyn Write>,
    #[cfg(any(target_os = "linux", windows))]
    lock: Option<RequestLock>,
}

#[derive(serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum Event {
    AwaitingCreator,
    Created {
        scene: PathBuf,
    },
    Cancelled,
    ConnectionsDisabled,
    #[cfg(any(target_os = "linux", windows))]
    Busy,
    #[cfg(any(target_os = "linux", windows))]
    LockFailed,
    Unconfirmed,
}

impl Event {
    pub(super) fn report(self, output: &mut dyn Write) {
        let mut line =
            serde_json::to_vec(&self).unwrap_or_else(|_| br#"{"state":"unconfirmed"}"#.to_vec());
        line.push(b'\n');
        // The creator can finish their work if the adapter has gone away.
        let _ = output.write_all(&line).and_then(|()| output.flush());
    }
}

pub(in crate::scene_editor) fn refuse_new_project_startup() {
    Event::ConnectionsDisabled.report(&mut std::io::stdout());
}

impl ProjectPicker {
    pub(in crate::scene_editor) fn startup(request_new_project: bool) -> Option<Self> {
        if !request_new_project {
            return Some(Self::default());
        }
        let output = Box::new(std::io::stdout());
        #[cfg(any(target_os = "linux", windows))]
        let request = NewProjectRequest::claim(output)?;
        #[cfg(not(any(target_os = "linux", windows)))]
        let request = NewProjectRequest { form: None, output };
        Some(Self {
            request: Some(request),
            ..Self::default()
        })
    }

    pub(in crate::scene_editor) fn show_startup(
        &mut self,
        ui: &mut egui::Ui,
        workspace: &Workspace,
        other_modal_open: bool,
    ) -> Option<OpenedScene> {
        if !workspace.prefs.allow_ai_connections {
            self.finish_request(Event::ConnectionsDisabled);
        }
        let manual_form_was_open = self.form.is_some();
        let (manual_document, _) = self.show(ui, workspace);
        let choosing_style = workspace.first_launch && workspace.prefs.style.is_none();
        let manual_controls_own_frame = other_modal_open
            || choosing_style
            || manual_form_was_open
            || self.form.is_some()
            || self.connect_ai;
        #[cfg(target_os = "linux")]
        self.service_hub_endpoint(
            ui.ctx(),
            workspace,
            !manual_controls_own_frame && manual_document.is_none(),
        );
        if manual_document.is_some() {
            self.abandon_request();
            return manual_document;
        }
        if manual_controls_own_frame {
            return None;
        }
        let request = self.request.as_mut()?;
        let first_frame = request.form.is_none();
        let form = request.form.get_or_insert_with(ProjectForm::new_project);
        let mut connections_disabled = false;
        let (document, close) = form.show_with_commit_check(ui.ctx(), || {
            connections_disabled = !workspace.saved_ai_connections_enabled();
            !connections_disabled
        });
        if first_frame {
            Event::AwaitingCreator.report(&mut request.output);
        }
        if close {
            // Discovery advertises the canonical scene path for this editor.
            let event = match &document {
                Some(OpenedScene::Components(path, _)) => path
                    .canonicalize()
                    .map_or(Event::Unconfirmed, |scene| Event::Created { scene }),
                _ if connections_disabled => Event::ConnectionsDisabled,
                _ => Event::Cancelled,
            };
            let tutorial = form.tutorial_scene(document.as_ref());
            self.tutorial = tutorial;
            self.finish_request(event);
            ui.ctx().request_repaint();
        }
        document
    }

    pub(in crate::scene_editor) fn abandon_request(&mut self) {
        self.finish_request(Event::Cancelled);
        #[cfg(target_os = "linux")]
        {
            self.hub_endpoint = None;
        }
    }

    #[cfg(target_os = "linux")]
    fn service_hub_endpoint(
        &mut self,
        ctx: &egui::Context,
        workspace: &Workspace,
        frame_available: bool,
    ) {
        use super::hub_endpoint::HubEndpoint;

        if let Some(mut stream) = self.hub_endpoint.as_ref().and_then(HubEndpoint::take) {
            if !workspace.prefs.allow_ai_connections || !workspace.saved_ai_connections_enabled() {
                Event::ConnectionsDisabled.report(&mut stream);
            } else if frame_available && self.request.is_none() {
                self.request = NewProjectRequest::claim(Box::new(stream));
            } else {
                Event::Busy.report(&mut stream);
            }
        }
        let can_advertise = frame_available
            && workspace.state_path().is_some()
            && workspace.prefs.allow_ai_connections;
        if !can_advertise {
            self.hub_endpoint = None;
            self.hub_endpoint_attempted = false;
        } else if self.request.is_none() && !self.hub_endpoint_attempted {
            self.hub_endpoint_attempted = true;
            match HubEndpoint::start(ctx.clone()) {
                Ok(endpoint) => self.hub_endpoint = endpoint,
                Err(error) => log::warn!("Could not publish the idle Project Hub. {error}"),
            }
        }
    }

    fn finish_request(&mut self, event: Event) {
        if let Some(NewProjectRequest {
            form,
            mut output,
            #[cfg(any(target_os = "linux", windows))]
            lock,
        }) = self.request.take()
        {
            drop(form);
            #[cfg(any(target_os = "linux", windows))]
            drop(lock);
            event.report(&mut output);
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
impl NewProjectRequest {
    fn claim(output: Box<dyn Write>) -> Option<Self> {
        #[cfg(target_os = "linux")]
        let lock = super::request_lock::acquire(&rot_support::discovery::directory());
        #[cfg(windows)]
        let lock = super::request_lock::acquire();
        Self::with_claim(output, lock)
    }

    fn with_claim(
        mut output: Box<dyn Write>,
        lock: std::io::Result<Option<RequestLock>>,
    ) -> Option<Self> {
        let lock = match lock {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                Event::Busy.report(&mut output);
                return None;
            }
            Err(error) => {
                eprintln!("Could not prepare the New Project request lock. {error}");
                Event::LockFailed.report(&mut output);
                return None;
            }
        };
        Some(Self {
            form: None,
            output,
            lock: Some(lock),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    #[derive(Clone, Default)]
    struct Reports(Rc<RefCell<Vec<u8>>>);

    impl Reports {
        fn picker(&self) -> ProjectPicker {
            ProjectPicker {
                request: Some(NewProjectRequest {
                    form: None,
                    output: Box::new(self.clone()),
                    #[cfg(any(target_os = "linux", windows))]
                    lock: None,
                }),
                ..ProjectPicker::default()
            }
        }

        fn observed(&self) -> Vec<serde_json::Value> {
            let bytes = self.0.borrow();
            let lines = std::str::from_utf8(&bytes).unwrap();
            assert!(lines.is_empty() || lines.ends_with('\n'));
            lines
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        }
    }

    impl Write for Reports {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.borrow_mut().extend(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn frame(
        ctx: &egui::Context,
        picker: &mut ProjectPicker,
        workspace: &Workspace,
        recovery_open: bool,
        key: Option<egui::Key>,
    ) -> Option<OpenedScene> {
        let events = key
            .into_iter()
            .flat_map(|key| {
                [true, false].map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
            })
            .collect();
        let mut document = None;
        ctx.run_ui(
            egui::RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                document = picker
                    .show_startup(ui, workspace, recovery_open)
                    .or(document.take())
            },
        )
        .textures_delta
        .clear();
        document
    }

    #[cfg(target_os = "linux")]
    fn queued_hub_request(
        picker: &mut ProjectPicker,
        path: &std::path::Path,
        ctx: &egui::Context,
    ) -> std::os::unix::net::UnixStream {
        let endpoint = super::super::hub_endpoint::HubEndpoint::at(path, ctx.clone()).unwrap();
        let connect = || {
            let mut stream = rot_support::connection::connect_socket(path).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(2)))
                .unwrap();
            stream
                .write_all(&[rot_support::project_hub::OPEN_REQUEST])
                .unwrap();
            stream
        };
        let owner = connect();
        // A second Busy receipt confirms the owner reached the queue before the frame.
        assert_eq!(hub_event(connect()), "busy");
        picker.hub_endpoint = Some(endpoint);
        picker.hub_endpoint_attempted = true;
        owner
    }

    #[cfg(target_os = "linux")]
    fn hub_event(stream: std::os::unix::net::UnixStream) -> String {
        use std::io::{BufRead, BufReader};
        let mut response = String::new();
        BufReader::new(stream).read_line(&mut response).unwrap();
        serde_json::from_str::<serde_json::Value>(&response).unwrap()["state"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn forwarded_request_yields_to_an_open_manual_form() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let mut workspace = Workspace::at_for_test(temp.path().join("editor.json"));
        workspace.prefs.style = Some(crate::editor_theme::Style::Rot);
        workspace.persist().unwrap();
        let mut picker = ProjectPicker::default();
        let mut form = ProjectForm::new_project();
        form.name = Some("Creator draft".into());
        picker.form = Some(form);
        let owner = queued_hub_request(&mut picker, &temp.path().join("hub.sock"), &ctx);

        assert!(frame(&ctx, &mut picker, &workspace, false, None).is_none());
        assert_eq!(hub_event(owner), "busy");
        assert_eq!(picker.form.unwrap().name.as_deref(), Some("Creator draft"));
        assert!(picker.request.is_none());
        assert!(picker.hub_endpoint.is_none());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn forwarded_request_respects_saved_preference_changes() {
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("editor.json");
        let mut writer = Workspace::at_for_test(path.clone());
        writer.prefs.style = Some(crate::editor_theme::Style::Rot);
        writer.persist().unwrap();
        let workspace = Workspace::at_for_test(path);
        writer.prefs.allow_ai_connections = false;
        writer.persist().unwrap();
        assert!(workspace.prefs.allow_ai_connections);
        let mut picker = ProjectPicker::default();
        let owner = queued_hub_request(&mut picker, &temp.path().join("hub.sock"), &ctx);

        assert!(frame(&ctx, &mut picker, &workspace, false, None).is_none());
        assert_eq!(hub_event(owner), "connections_disabled");
        assert!(picker.request.is_none());
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn request_disabling_ai_while_the_form_is_open_prevents_creation() {
        use serde_json::json;
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().join("editor.json");
        let mut writer = Workspace::at_for_test(profile.clone());
        writer.prefs.style = Some(crate::editor_theme::Style::Rot);
        writer.persist().unwrap();
        let workspace = Workspace::at_for_test(profile);
        let reports = Reports::default();
        let mut picker = reports.picker();

        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        assert_eq!(reports.observed(), [json!({"state":"awaiting_creator"})]);
        let form = picker.request.as_mut().unwrap().form.as_mut().unwrap();
        form.name = Some("Revoked Project".into());
        form.path = temp.path().to_str().unwrap().into();
        writer.prefs.allow_ai_connections = false;
        writer.persist().unwrap();

        assert!(frame(&ctx, &mut picker, &workspace, false, Some(egui::Key::Enter)).is_none());
        assert!(!temp.path().join("Revoked Project").exists());
        assert!(picker.request.is_none());
        assert_eq!(
            reports.observed(),
            [
                json!({"state":"awaiting_creator"}),
                json!({"state":"connections_disabled"})
            ],
        );
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn request_lock_failure_reports_only_its_state() {
        let reports = Reports::default();
        let failure = Err(std::io::Error::other("invalid discovery directory"));
        assert!(NewProjectRequest::with_claim(Box::new(reports.clone()), failure).is_none());
        assert_eq!(
            reports.observed(),
            [serde_json::json!({"state":"lock_failed"})]
        );
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn request_claim_survives_waits_and_releases_before_its_terminal_event() {
        use std::io;

        struct ClosedAdapter {
            acquire: Box<dyn Fn() -> io::Result<Option<RequestLock>>>,
            events: Rc<RefCell<Vec<(String, bool)>>>,
        }

        impl Write for ClosedAdapter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let event: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                let state = event["state"].as_str().unwrap().to_owned();
                let held = (self.acquire)().unwrap().is_none();
                self.events.borrow_mut().push((state, held));
                Err(io::Error::from(io::ErrorKind::BrokenPipe))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut workspace = Workspace::detached();
        workspace.first_launch = true;
        #[cfg(target_os = "linux")]
        let parent = tempfile::tempdir().unwrap();
        #[cfg(target_os = "linux")]
        let acquire = {
            let directory = parent.path().join("rot");
            move || super::super::request_lock::acquire(&directory)
        };
        #[cfg(windows)]
        let directory = tempfile::Builder::new()
            .prefix("rot-request-lock-test-")
            .tempdir_in(std::env::var_os("LOCALAPPDATA").unwrap())
            .unwrap();
        #[cfg(windows)]
        let acquire = {
            let name = directory
                .path()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            std::fs::remove_dir(directory.path()).unwrap();
            move || super::super::request_lock::acquire_in(&name)
        };
        let events = Rc::new(RefCell::new(Vec::new()));
        let request = NewProjectRequest::with_claim(
            Box::new(ClosedAdapter {
                acquire: Box::new(acquire.clone()),
                events: events.clone(),
            }),
            acquire(),
        );
        assert!(request.is_some());
        let mut picker = ProjectPicker {
            request,
            ..ProjectPicker::default()
        };
        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        workspace.prefs.style = Some(crate::editor_theme::Style::Rot);
        let _ = frame(&ctx, &mut picker, &workspace, true, None);
        assert!(events.borrow().is_empty());
        let contender = Reports::default();
        assert!(NewProjectRequest::with_claim(Box::new(contender.clone()), acquire()).is_none());
        assert_eq!(contender.observed(), [serde_json::json!({"state":"busy"})]);

        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        assert!(picker.request.is_some());
        let _ = frame(
            &ctx,
            &mut picker,
            &workspace,
            false,
            Some(egui::Key::Escape),
        );
        assert!(picker.request.is_none());
        assert_eq!(
            *events.borrow(),
            [
                ("awaiting_creator".to_owned(), true),
                ("cancelled".to_owned(), false)
            ]
        );
        assert!(acquire().unwrap().is_some());
    }

    #[test]
    fn request_new_project_waits_and_reports_only_successful_creation() {
        use serde_json::json;
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let mut workspace = Workspace::detached();
        workspace.first_launch = true;
        let reports = Reports::default();
        let mut picker = reports.picker();

        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        workspace.prefs.style = Some(crate::editor_theme::Style::Rot);
        let _ = frame(&ctx, &mut picker, &workspace, true, None);
        assert!(reports.observed().is_empty());
        assert!(picker.request.as_ref().unwrap().form.is_none());

        let parent = tempfile::tempdir().unwrap();
        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        let form = picker.request.as_mut().unwrap().form.as_mut().unwrap();
        form.path = parent.path().to_str().unwrap().into();
        assert!(frame(&ctx, &mut picker, &workspace, false, Some(egui::Key::Enter)).is_none());
        assert!(parent.path().read_dir().unwrap().next().is_none());
        assert_eq!(reports.observed(), [json!({"state":"awaiting_creator"})]);
        let form = picker.request.as_mut().unwrap().form.as_mut().unwrap();
        assert!(!form.error.is_empty());
        let spare = parent.path().join("Existing");
        std::fs::create_dir(&spare).unwrap();
        form.path = spare.join("..").to_str().unwrap().into();
        form.name = Some("Creator's Project 夜".into());
        form.template = super::super::Template::Basic3d;
        form.focus = true;
        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        let Some(OpenedScene::Components(path, session)) =
            frame(&ctx, &mut picker, &workspace, false, Some(egui::Key::Enter))
        else {
            panic!("native creation should open its new scene");
        };
        let exact = parent
            .path()
            .canonicalize()
            .unwrap()
            .join("Creator's Project 夜/scene.json");
        assert_eq!(path.canonicalize().unwrap(), exact);
        assert_ne!(path, exact);
        assert!(path.is_file());
        assert!(session.scene().designated_camera().is_some());
        assert!(picker.request.is_none());
        assert_eq!(
            reports.observed(),
            [
                json!({"state":"awaiting_creator"}),
                json!({"state":"created", "scene":exact})
            ]
        );
    }

    #[test]
    fn request_new_project_cancel_is_final_even_if_the_hub_opens_another_project() {
        use serde_json::json;
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let workspace = Workspace::detached();
        let reports = Reports::default();
        let mut picker = reports.picker();

        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        assert!(frame(
            &ctx,
            &mut picker,
            &workspace,
            false,
            Some(egui::Key::Escape)
        )
        .is_none());
        assert!(picker.request.is_none());

        let parent = tempfile::tempdir().unwrap();
        let another = parent.path().join("Another Project");
        super::super::create_project(
            parent.path(),
            "Another Project",
            super::super::Template::Empty,
        )
        .unwrap();
        let mut form = ProjectForm::open_project();
        form.path = another.to_str().unwrap().into();
        picker.form = Some(form);
        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        let Some(OpenedScene::Components(path, _)) =
            frame(&ctx, &mut picker, &workspace, false, Some(egui::Key::Enter))
        else {
            panic!("native hub should open the unrelated project");
        };
        assert_eq!(path, another.join("scene.json"));
        assert_eq!(
            reports.observed(),
            [
                json!({"state":"awaiting_creator"}),
                json!({"state":"cancelled"})
            ]
        );
    }

    #[test]
    fn request_new_project_refuses_before_showing_when_connections_are_disabled() {
        let ctx = egui::Context::default();
        let mut workspace = Workspace::detached();
        workspace.prefs.allow_ai_connections = false;
        let reports = Reports::default();
        let mut picker = reports.picker();

        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        assert!(picker.request.is_none());
        assert!(picker.form.is_none());
        assert_eq!(
            reports.observed(),
            [serde_json::json!({"state":"connections_disabled"})]
        );
    }
}
