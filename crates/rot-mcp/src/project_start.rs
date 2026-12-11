//! Opens the native New Project form without connecting to an editor document.
use super::{exact_keys, object_schema};
use serde_json::{json, Value};

pub(super) const NAME: &str = "project_new_request";

pub(super) fn definition() -> Value {
    json!({"name":NAME,"inputSchema":object_schema(json!({
        "action":{"type":"string","enum":["open","status"]}
    }),vec!["action"])})
}

pub(super) fn valid(arguments: &Value) -> bool {
    arguments
        .as_object()
        .is_some_and(|map| exact_keys(map, &["action"], &[]))
        && matches!(arguments["action"].as_str(), Some("open" | "status"))
}

#[cfg(any(target_os = "linux", windows))]
mod native {
    use super::*;
    use crate::{discovered, domain_error, read_frame, strict_json};
    #[cfg(target_os = "linux")]
    use rot_support::{discovery, project_hub};
    #[cfg(target_os = "linux")]
    use std::io::Write;
    use std::io::{BufRead, BufReader};
    #[cfg(target_os = "linux")]
    use std::os::unix::net::UnixStream;
    use std::path::{Path, PathBuf};
    use std::process::Stdio;
    use std::sync::mpsc::{self, Receiver};

    const MAX_EVENT_BYTES: usize = 32 * 1024;

    #[derive(Debug, PartialEq, Eq)]
    enum State {
        Requested,
        AwaitingCreator,
        Created(PathBuf),
        Cancelled,
        ConnectionsDisabled,
        Busy,
        LockFailed,
        Unconfirmed,
    }

    impl State {
        fn pending(&self) -> bool {
            matches!(self, Self::Requested | Self::AwaitingCreator)
        }

        fn accept(&mut self, event: Self) {
            if matches!(self, Self::Requested)
                && matches!(
                    event,
                    Self::AwaitingCreator
                        | Self::Cancelled
                        | Self::ConnectionsDisabled
                        | Self::Busy
                        | Self::LockFailed
                )
                || matches!(self, Self::AwaitingCreator)
                    && matches!(
                        event,
                        Self::Created(_) | Self::Cancelled | Self::ConnectionsDisabled
                    )
                || self.pending() && matches!(event, Self::Unconfirmed)
            {
                *self = event;
            }
        }

        fn result(&self, editor_id: u32) -> Value {
            let state = match self {
                Self::Requested => "requested",
                Self::AwaitingCreator => "awaiting_creator",
                Self::Created(scene) => {
                    return json!({"ok":true,"result":{
                        "state":"created","scene":scene,"editor_id":editor_id.to_string(),
                        "next":"Wait for this editor ID and scene in project_list, then call project_connect with that ID for creator approval. Verify the connected scene matches before editing."
                    }});
                }
                Self::Cancelled => "cancelled",
                Self::ConnectionsDisabled => {
                    return domain_error(
                        "connections_disabled",
                        "The creator has disabled AI connections in Rot Engine Preferences.",
                    );
                }
                Self::Busy => {
                    return domain_error(
                        "project_request_busy",
                        "Rot already has an active dialog. Retry after the creator finishes or cancels it.",
                    );
                }
                Self::LockFailed => {
                    return domain_error(
                        "project_request_lock_failed",
                        "Rot could not prepare private local storage for the New Project request. Check the editor's runtime directory and retry.",
                    );
                }
                Self::Unconfirmed => {
                    return domain_error(
                        "project_request_unconfirmed",
                        "Rot could not confirm this New Project request. Check the editor window or the app’s desktop environment.",
                    );
                }
            };
            json!({"ok":true,"result":{"state":state}})
        }
    }

    fn event(frame: &[u8]) -> Option<State> {
        let value = strict_json::parse(frame).ok()?;
        let fields = value.as_object()?;
        match value["state"].as_str()? {
            "awaiting_creator" if fields.len() == 1 => Some(State::AwaitingCreator),
            "cancelled" if fields.len() == 1 => Some(State::Cancelled),
            "connections_disabled" if fields.len() == 1 => Some(State::ConnectionsDisabled),
            "busy" if fields.len() == 1 => Some(State::Busy),
            "lock_failed" if fields.len() == 1 => Some(State::LockFailed),
            "created" if fields.len() == 2 => {
                let scene = Path::new(value["scene"].as_str()?);
                scene
                    .is_absolute()
                    .then(|| State::Created(scene.to_path_buf()))
            }
            _ => None,
        }
    }

    fn read_events(reader: &mut impl BufRead, updates: mpsc::Sender<State>) {
        let first = read_frame(reader, MAX_EVENT_BYTES);
        let first = match first {
            Ok(Some(frame)) => event(&frame).unwrap_or(State::Unconfirmed),
            Ok(None) | Err(_) => State::Unconfirmed,
        };
        let shown = first == State::AwaitingCreator;
        let first = match first {
            State::AwaitingCreator
            | State::Cancelled
            | State::ConnectionsDisabled
            | State::Busy
            | State::LockFailed => first,
            _ => State::Unconfirmed,
        };
        if updates.send(first).is_err() || !shown {
            return;
        }
        let last = match read_frame(reader, MAX_EVENT_BYTES) {
            Ok(Some(frame)) => match event(&frame) {
                Some(
                    event @ (State::Created(_) | State::Cancelled | State::ConnectionsDisabled),
                ) => event,
                _ => State::Unconfirmed,
            },
            Ok(None) | Err(_) => State::Unconfirmed,
        };
        let _ = updates.send(last);
    }

    struct Request {
        editor_id: u32,
        updates: Receiver<State>,
        state: State,
    }

    impl Request {
        fn start() -> Result<Self, Value> {
            let editor = discovered::installed_editor().ok_or_else(|| {
                domain_error(
                    "editor_start_failed",
                    "The installed Rot Engine editor was not found next to rot-mcp.",
                )
            })?;
            #[cfg(target_os = "linux")]
            return Self::open_route(
                project_hub::connect(&discovery::directory(), &editor),
                || Self::start_editor(editor),
            );
            #[cfg(windows)]
            Self::start_editor(editor)
        }

        #[cfg(target_os = "linux")]
        fn open_route(
            hub: Option<(u32, UnixStream)>,
            launch: impl FnOnce() -> Result<Self, Value>,
        ) -> Result<Self, Value> {
            let Some((editor_id, mut stream)) = hub else {
                return launch();
            };
            // Delivery may have succeeded even if setup or reporting fails.
            // Start a new editor only before attempting delivery to a Hub.
            stream
                .write_all(&[project_hub::OPEN_REQUEST])
                .and_then(|()| stream.set_nonblocking(false))
                .map_err(|_| State::Unconfirmed.result(editor_id))?;
            let (events, updates) = mpsc::channel();
            std::thread::Builder::new()
                .name("rot-new-project-hub".into())
                .spawn(move || read_events(&mut BufReader::new(stream), events))
                .map_err(|_| State::Unconfirmed.result(editor_id))?;
            Ok(Self {
                editor_id,
                updates,
                state: State::Requested,
            })
        }

        fn start_editor(editor: PathBuf) -> Result<Self, Value> {
            let mut child = discovered::editor_command(editor)
                .arg("--request-new-project")
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|error| {
                    domain_error(
                        "editor_start_failed",
                        &format!("Could not open the Rot Engine New Project form: {error}"),
                    )
                })?;
            let editor_id = child.id();
            let stdout = child.stdout.take().expect("child stdout was piped");
            let (events, updates) = mpsc::channel();
            std::thread::spawn(move || {
                read_events(&mut BufReader::new(stdout), events);
                let _ = child.wait();
            });
            Ok(Self {
                editor_id,
                updates,
                state: State::Requested,
            })
        }

        fn drain(&mut self) {
            for event in self.updates.try_iter() {
                self.state.accept(event);
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct ProjectStart(Option<Result<Request, Value>>);

    impl ProjectStart {
        pub(crate) fn call(&mut self, arguments: &Value) -> Value {
            self.update(arguments["action"] == "open", Request::start)
        }

        fn update(&mut self, open: bool, start: impl FnOnce() -> Result<Request, Value>) -> Value {
            if let Some(Ok(request)) = &mut self.0 {
                request.drain();
                if request.state.pending() {
                    return request.state.result(request.editor_id);
                }
            }
            if open {
                self.0 = Some(start());
            }
            match &self.0 {
                Some(Ok(request)) => request.state.result(request.editor_id),
                Some(Err(failure)) => failure.clone(),
                None => json!({"ok":true,"result":{"state":"none"}}),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[cfg(target_os = "linux")]
        #[test]
        fn reuse_delivers_one_preface_and_uses_the_connected_pid_in_the_receipt() {
            use std::io::Read;
            use std::time::Duration;

            let (adapter, mut hub) = UnixStream::pair().unwrap();
            hub.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            let mut request =
                Request::open_route(Some((144, adapter)), || panic!("launch fallback")).unwrap();
            let mut preface = [0];
            hub.read_exact(&mut preface).unwrap();
            assert_eq!(preface, [project_hub::OPEN_REQUEST]);

            hub.write_all(
                b"{\"state\":\"awaiting_creator\"}\n{\"state\":\"created\",\"scene\":\"/selected/scene.json\"}\n",
            )
            .unwrap();
            for expected in [
                State::AwaitingCreator,
                State::Created(PathBuf::from("/selected/scene.json")),
            ] {
                let received = request
                    .updates
                    .recv_timeout(Duration::from_secs(1))
                    .unwrap();
                assert_eq!(received, expected);
                request.state.accept(received);
            }
            let result = request.state.result(request.editor_id);
            assert_eq!(result["result"]["editor_id"], "144");
            assert_eq!(result["result"]["scene"], "/selected/scene.json");
        }

        #[cfg(target_os = "linux")]
        #[test]
        fn lost_hub_receipt_stays_with_the_request_and_never_launches() {
            use std::io::Read;
            use std::time::Duration;

            let (adapter, hub) = UnixStream::pair().unwrap();
            drop(hub);
            let refused = Request::open_route(Some((144, adapter)), || panic!("launch fallback"))
                .err()
                .unwrap();
            assert_eq!(refused["error"]["code"], "project_request_unconfirmed");

            let (adapter, mut hub) = UnixStream::pair().unwrap();
            hub.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            let mut request =
                Request::open_route(Some((144, adapter)), || panic!("launch fallback")).unwrap();
            let mut preface = [0];
            hub.read_exact(&mut preface).unwrap();
            assert_eq!(preface, [project_hub::OPEN_REQUEST]);
            drop(hub);

            let event = request
                .updates
                .recv_timeout(Duration::from_secs(1))
                .unwrap();
            request.state.accept(event);
            let status = request.state.result(request.editor_id);
            assert_eq!(status["error"]["code"], "project_request_unconfirmed");

            let fallback = State::Busy.result(145);
            assert_eq!(
                Request::open_route(None, || Err(fallback.clone())).err(),
                Some(fallback)
            );
        }

        #[test]
        fn creation_requires_the_displayed_form_and_its_exact_path() {
            let mut state = State::Requested;
            state.accept(State::Created(PathBuf::from("/unrelated/scene.json")));
            assert_eq!(state, State::Requested);
            state.accept(State::AwaitingCreator);
            let confirmed = State::Created(PathBuf::from("/selected/scene.json"));
            state.accept(confirmed);
            state.accept(State::Unconfirmed);
            state.accept(State::Created(PathBuf::from("/unrelated/scene.json")));
            assert_eq!(state.result(144)["result"]["scene"], "/selected/scene.json");
            assert_eq!(state.result(144)["result"]["editor_id"], "144");
            let scene = std::env::temp_dir().join("selected").join("scene.json");
            let receipt = serde_json::to_vec(&json!({"state":"created","scene":scene})).unwrap();
            assert_eq!(event(&receipt), Some(State::Created(scene)));
            assert!(event(br#"{"state":"created","scene":"relative/scene.json"}"#).is_none());
            assert!(event(
                br#"{"state":"cancelled","state":"created","scene":"/unrelated/scene.json"}"#
            )
            .is_none());
        }

        #[test]
        fn pending_retry_and_terminal_status_use_the_existing_request() {
            let (events, updates) = mpsc::channel();
            let mut start = ProjectStart(Some(Ok(Request {
                editor_id: 144,
                updates,
                state: State::Requested,
            })));
            assert_eq!(
                start.call(&json!({"action":"open"}))["result"]["state"],
                "requested"
            );
            events.send(State::AwaitingCreator).unwrap();
            assert_eq!(
                start.call(&json!({"action":"open"}))["result"]["state"],
                "awaiting_creator"
            );
            events.send(State::Cancelled).unwrap();
            events
                .send(State::Created(PathBuf::from("/unrelated/scene.json")))
                .unwrap();
            assert_eq!(
                start.call(&json!({"action":"status"}))["result"]["state"],
                "cancelled"
            );
        }

        #[test]
        fn busy_and_lock_failure_are_private_terminal_startup_results() {
            for (state, code) in [
                ("busy", "project_request_busy"),
                ("lock_failed", "project_request_lock_failed"),
            ] {
                let (events, updates) = mpsc::channel();
                let wire = format!("{{\"state\":\"{state}\"}}\n{{\"state\":\"created\",\"scene\":\"/unrelated/scene.json\"}}\n");
                read_events(&mut wire.as_bytes(), events);
                let mut start = ProjectStart(Some(Ok(Request {
                    editor_id: 144,
                    updates,
                    state: State::Requested,
                })));
                let status = start.call(&json!({"action":"status"}));
                assert_eq!(status["error"]["code"], code);
                assert!(status.get("result").is_none());
                assert!(!status.to_string().contains("144"));
                assert!(!status.to_string().contains("/unrelated"));
                let (_events, updates) = mpsc::channel();
                let retried = start.update(true, || {
                    Ok(Request {
                        editor_id: 145,
                        updates,
                        state: State::Requested,
                    })
                });
                assert_eq!(retried["result"]["state"], "requested");
            }

            assert!(event(br#"{"state":"busy","other_request":144}"#).is_none());
            let (events, updates) = mpsc::channel();
            read_events(
                &mut &b"{\"state\":\"awaiting_creator\"}\n{\"state\":\"busy\"}\n"[..],
                events,
            );
            assert_eq!(
                updates.try_iter().collect::<Vec<_>>(),
                [State::AwaitingCreator, State::Unconfirmed]
            );
        }

        #[test]
        fn a_failed_new_launch_replaces_a_previous_success() {
            let (_events, updates) = mpsc::channel();
            let mut start = ProjectStart(Some(Ok(Request {
                editor_id: 144,
                updates,
                state: State::Created(PathBuf::from("/old-project/scene.json")),
            })));
            let failure = domain_error("editor_start_failed", "The editor could not start.");
            assert_eq!(start.update(true, || Err(failure.clone())), failure);
            assert_eq!(start.call(&json!({"action":"status"})), failure);
        }

        #[test]
        fn exit_and_malformed_messages_never_report_creation() {
            let (events, updates) = mpsc::channel();
            let bytes =
                b"{\"state\":\"awaiting_creator\"}\n{\"state\":\"created\",\"scene\":\"x\"}\n";
            read_events(&mut &bytes[..], events);
            let mut start = ProjectStart(Some(Ok(Request {
                editor_id: 144,
                updates,
                state: State::Requested,
            })));
            assert_eq!(
                start.call(&json!({"action":"status"}))["error"]["code"],
                "project_request_unconfirmed"
            );
            let (events, updates) = mpsc::channel();
            read_events(&mut &b"{\"state\":\"awaiting_creator\"}\n"[..], events);
            let mut start = ProjectStart(Some(Ok(Request {
                editor_id: 144,
                updates,
                state: State::Requested,
            })));
            assert_eq!(
                start.call(&json!({"action":"status"}))["error"]["code"],
                "project_request_unconfirmed"
            );
            assert_eq!(
                ProjectStart::default().call(&json!({"action":"status"}))["result"]["state"],
                "none"
            );
        }
    }
}

#[cfg(any(target_os = "linux", windows))]
pub(super) use native::ProjectStart;
