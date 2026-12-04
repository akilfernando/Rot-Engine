//! Editor-owned turns have a frozen document binding and no discovery fallback.
use super::{connection, domain_error, trust};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const BINDING_ENV: &str = "ROT_MCP_PANEL_BINDING";
const TOKEN_ENV: &str = "ROT_MCP_PANEL_TOKEN";
const APPROVAL_WAIT: Duration = Duration::from_secs(60);

pub(super) fn configured() -> bool {
    std::env::var_os(BINDING_ENV).is_some() || std::env::var_os(TOKEN_ENV).is_some()
}

struct Target {
    locator: PathBuf,
    binding: Value,
    identity: Value,
}

impl Target {
    fn open(self) -> Option<connection::Client> {
        let mut client = connection::Client::open(self.locator).ok()?;
        if client.binding() != self.binding {
            return None;
        }
        client.identify(self.identity);
        Some(client)
    }
}

pub(super) struct Session {
    target: Option<Target>,
    client: Option<connection::Client>,
}

impl Session {
    pub(super) fn from_env(name: &str) -> Option<Self> {
        let token = std::env::var(TOKEN_ENV).ok()?;
        if !trust::is_panel_name(name)
            || token.len() != 64
            || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        let binding: Value = serde_json::from_str(&std::env::var(BINDING_ENV).ok()?).ok()?;
        if !binding.is_object() {
            return None;
        }
        Some(Self {
            target: Some(Target {
                locator: std::env::var_os("ROT_MCP_LOCATOR")?.into(),
                binding,
                identity: json!({"name": name, "token": token}),
            }),
            client: None,
        })
    }

    pub(super) fn call(&mut self, name: &str, arguments: &Value) -> Value {
        if matches!(
            name,
            "project_list" | "project_connect" | "project_disconnect"
        ) {
            return domain_error(
                "locator_mode",
                "This Agent turn is bound to the editor document that started it.",
            );
        }
        if let Some(mut client) = self.target.take().and_then(Target::open) {
            let start = Instant::now();
            loop {
                match client.poll_approval() {
                    Ok(true) => {
                        self.client = Some(client);
                        break;
                    }
                    Ok(false) if start.elapsed() < APPROVAL_WAIT => {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Ok(false) => {
                        return domain_error(
                            "approval_required",
                            "Agent turn approval timed out. Send again to request access.",
                        );
                    }
                    Err(_) => break,
                }
            }
        }
        self.client.as_mut().map_or_else(
            || {
                domain_error(
                    "bridge_unavailable",
                    "This Agent turn could not connect to its approved editor document.",
                )
            },
            |client| client.call(name, arguments),
        )
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions, Permissions};
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    fn advertise(record: &Path, generation: &str) -> (std::os::unix::net::UnixListener, Value) {
        let socket = connection::socket_path(record);
        let listener = connection::bind_socket(&socket).unwrap();
        fs::set_permissions(&socket, Permissions::from_mode(0o600)).unwrap();
        let locator =
            connection::Locator::capture(&socket, "editor".into(), generation.into()).unwrap();
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(record)
            .unwrap();
        file.write_all(&serde_json::to_vec(&locator).unwrap())
            .unwrap();
        (listener, locator.binding())
    }

    #[test]
    fn a_late_turn_cannot_use_a_replacement_at_the_same_locator_path() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().canonicalize().unwrap().join("rot");
        rot_support::discovery::prepare(&directory).unwrap();
        let record = directory.join(format!("{}.json", std::process::id()));
        let (listener, binding) = advertise(&record, "old");
        drop(listener);
        fs::remove_file(connection::socket_path(&record)).unwrap();
        fs::remove_file(&record).unwrap();
        let (replacement, new_binding) = advertise(&record, "new");
        replacement.set_nonblocking(true).unwrap();
        assert_ne!(binding, new_binding);
        assert_eq!(
            connection::Client::open(record.clone()).unwrap().binding(),
            new_binding
        );
        let mut session = Session {
            target: Some(Target {
                locator: record,
                binding,
                identity: json!({"name":"rot-panel-codex-0123456789abcdef01234567","token":"a".repeat(64)}),
            }),
            client: None,
        };
        assert_eq!(
            session.call("project_list", &json!({}))["error"]["code"],
            "locator_mode"
        );
        assert!(session.target.is_some());
        for _ in 0..2 {
            assert_eq!(
                session.call("scene_inspect", &json!({}))["error"]["code"],
                "bridge_unavailable"
            );
        }
        assert_eq!(
            replacement.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}
