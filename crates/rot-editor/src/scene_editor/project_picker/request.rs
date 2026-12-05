//! One startup request, owned by the Hub and reported on the launch pipe.
use super::{egui, OpenedScene, ProjectForm, ProjectPicker, Workspace};
use std::{io::Write, path::PathBuf};

pub(super) struct NewProjectRequest {
    // Only this form can produce a creation event for the request.
    form: Option<ProjectForm>,
    output: Box<dyn Write>,
    #[cfg(target_os = "linux")]
    lock: Option<rustix::fd::OwnedFd>,
}

#[derive(serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Event {
    AwaitingCreator,
    Created {
        scene: PathBuf,
    },
    Cancelled,
    ConnectionsDisabled,
    #[cfg(target_os = "linux")]
    Busy,
    #[cfg(target_os = "linux")]
    LockFailed,
    Unconfirmed,
}

impl Event {
    fn report(self, output: &mut dyn Write) {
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
        #[cfg(target_os = "linux")]
        let lock = match super::request_lock::acquire(&rot_support::discovery::directory()) {
            Ok(Some(lock)) => lock,
            Ok(None) => {
                Event::Busy.report(&mut std::io::stdout());
                return None;
            }
            Err(error) => {
                eprintln!("Could not prepare the New Project request lock. {error}");
                Event::LockFailed.report(&mut std::io::stdout());
                return None;
            }
        };
        Some(Self {
            request: Some(NewProjectRequest {
                form: None,
                output: Box::new(std::io::stdout()),
                #[cfg(target_os = "linux")]
                lock: Some(lock),
            }),
            ..Self::default()
        })
    }

    pub(in crate::scene_editor) fn show_startup(
        &mut self,
        ui: &mut egui::Ui,
        workspace: &Workspace,
        recovery_open: bool,
    ) -> Option<OpenedScene> {
        if !workspace.prefs.allow_ai_connections {
            self.finish_request(Event::ConnectionsDisabled);
        }
        let manual_form_was_open = self.form.is_some();
        let (manual_document, _) = self.show(ui, workspace);
        if manual_document.is_some() {
            self.abandon_request();
            return manual_document;
        }
        let choosing_style = workspace.first_launch && workspace.prefs.style.is_none();
        if recovery_open || choosing_style || manual_form_was_open || self.form.is_some() {
            return None;
        }
        let request = self.request.as_mut()?;
        let first_frame = request.form.is_none();
        let form = request.form.get_or_insert_with(ProjectForm::new_project);
        let (document, close) = form.show(ui.ctx());
        if first_frame {
            Event::AwaitingCreator.report(&mut request.output);
        }
        if close {
            // Discovery advertises the canonical scene path for this editor.
            let event = match &document {
                Some(OpenedScene::Components(path, _)) => path
                    .canonicalize()
                    .map_or(Event::Unconfirmed, |scene| Event::Created { scene }),
                _ => Event::Cancelled,
            };
            self.finish_request(event);
        }
        document
    }

    pub(in crate::scene_editor) fn abandon_request(&mut self) {
        self.finish_request(Event::Cancelled);
    }

    fn finish_request(&mut self, event: Event) {
        if let Some(NewProjectRequest {
            form,
            mut output,
            #[cfg(target_os = "linux")]
            lock,
        }) = self.request.take()
        {
            drop(form);
            #[cfg(target_os = "linux")]
            drop(lock);
            event.report(&mut output);
        }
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
                    #[cfg(target_os = "linux")]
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
    #[test]
    fn request_claim_survives_waits_and_releases_before_its_terminal_event() {
        use super::super::request_lock::acquire;
        use std::io;

        struct ClosedAdapter {
            directory: PathBuf,
            events: Rc<RefCell<Vec<(String, bool)>>>,
        }

        impl Write for ClosedAdapter {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let event: serde_json::Value = serde_json::from_slice(bytes).unwrap();
                let state = event["state"].as_str().unwrap().to_owned();
                let held = acquire(&self.directory).unwrap().is_none();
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
        let parent = tempfile::tempdir().unwrap();
        let directory = parent.path().join("rot");
        let events = Rc::new(RefCell::new(Vec::new()));
        let mut picker = ProjectPicker {
            request: Some(NewProjectRequest {
                form: None,
                output: Box::new(ClosedAdapter {
                    directory: directory.clone(),
                    events: events.clone(),
                }),
                lock: acquire(&directory).unwrap(),
            }),
            ..ProjectPicker::default()
        };
        let _ = frame(&ctx, &mut picker, &workspace, false, None);
        workspace.prefs.style = Some(crate::editor_theme::Style::Rot);
        let _ = frame(&ctx, &mut picker, &workspace, true, None);
        assert!(events.borrow().is_empty());
        assert!(acquire(&directory).unwrap().is_none());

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
        assert!(acquire(&directory).unwrap().is_some());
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
