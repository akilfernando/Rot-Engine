//! Explicit opt-in, same-user local bridge. Never owns mutable editor state.
use crate::connection::{self, Locator};
#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{json, Value};

const LIMIT: u64 = 65536;
/// Requests that may wait for the editor at once.
const QUEUE: usize = 32;

struct Pending {
    request: Value,
    lease: RequestLease,
}

struct RequestState {
    deadline: Instant,
    phase: Mutex<Phase>,
    wake_reply: mpsc::SyncSender<()>,
    authority: Option<Authority>,
}

/// One lock orders revocation against final publication authorization.
#[derive(Clone)]
pub struct Authority(Arc<Mutex<AuthorityState>>);
#[cfg(unix)]
type EndpointIdentity = (u64, u64);
#[cfg(windows)]
type EndpointIdentity = connection::LocatorFile;
type EndpointRecord = (Locator, PathBuf, EndpointIdentity);

struct AuthorityState {
    live: bool,
    approved: bool,
    owner: Option<(String, u32)>,
    /// The AI app's name and trust token, as its adapter presented them.
    client: Option<(String, String)>,
    /// Approved by Allow Always, so a later revoke in the store ends it.
    remembered: bool,
    commits: usize,
    requests: usize,
    listener_owned: bool,
    receipts: std::collections::VecDeque<Value>,
    endpoint: Option<EndpointRecord>,
    #[cfg(windows)]
    trust: Option<PathBuf>,
}
impl AuthorityState {
    fn admitted(&self) -> bool {
        self.live && self.approved && self.endpoint_valid() && self.trust_valid()
    }
    fn trust_valid(&self) -> bool {
        // A DACL change can leave the last-write time unchanged. Reopen the
        // private store for application requests and at publication/readback.
        #[cfg(windows)]
        if self.remembered {
            return self.trust.as_deref().zip(self.client.as_ref()).is_some_and(
                |(path, (name, token))| crate::trust::Store::load(path).allowed(name, token),
            );
        }
        true
    }
    fn endpoint_valid(&self) -> bool {
        self.endpoint
            .as_ref()
            .is_none_or(|record| validate_record(record).is_ok())
    }
}
fn validate_record((locator, path, identity): &EndpointRecord) -> std::io::Result<()> {
    #[cfg(unix)]
    return locator.validate_file(path, identity.0, identity.1);
    #[cfg(windows)]
    locator.validate_file(path, *identity)
}

impl Authority {
    #[cfg(test)]
    pub(crate) fn test_approved() -> Self {
        let authority = Self::new();
        authority.0.lock().unwrap().approved = true;
        authority
    }
    fn new() -> Self {
        Self(Arc::new(Mutex::new(AuthorityState {
            live: true,
            approved: false,
            owner: None,
            client: None,
            remembered: false,
            commits: 0,
            requests: 0,
            listener_owned: false,
            receipts: Default::default(),
            endpoint: None,
            #[cfg(windows)]
            trust: None,
        })))
    }
    pub fn revoke(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.live = false;
        }
    }
    pub fn live(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.live && s.endpoint_valid())
    }
    pub(crate) fn authorized(&self) -> bool {
        self.0.lock().is_ok_and(|s| s.admitted())
    }
    /// Identity is the authenticated native connection, never caller JSON.
    pub(crate) fn same_authorized(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) && self.authorized()
    }
    pub fn draining(&self) -> bool {
        self.0
            .lock()
            .map_or(true, |s| s.requests != 0 || s.listener_owned)
    }
    /// Async operations acknowledge preparation separately. Their final
    /// publication still races revocation through the same lease gate.
    #[cfg(test)]
    #[cfg(any(target_os = "linux", all(test, unix)))]
    pub fn authorize_publication(&self) -> Option<CommitLease> {
        let (pending, state, _) = new_pending_authorized(
            json!({}),
            Instant::now() + connection::DEADLINE,
            Some(self.clone()),
        );
        if !state.begin_prepare() {
            return None;
        }
        pending.lease.try_commit().ok()
    }
}

enum Phase {
    Queued,
    Preparing,
    Committing,
    Completed(Option<Value>),
    Expired,
}

/// Pre-publication authority for one request. Dropping it cancels preparation.
/// This is intentionally not Clone: publication has one consuming handoff.
#[must_use]
pub struct RequestLease {
    shared: Arc<RequestState>,
}

/// Publication was authorized before expiry. Retain through acknowledgement and
/// editor adoption, even if the socket times out or its client disconnects.
#[must_use]
pub struct CommitLease {
    shared: Arc<RequestState>,
}

#[derive(Debug)]
pub struct Expired;

#[cfg(all(test, unix))]
fn new_pending(
    request: Value,
    deadline: Instant,
) -> (Pending, Arc<RequestState>, mpsc::Receiver<()>) {
    new_pending_authorized(request, deadline, None)
}
fn new_pending_authorized(
    request: Value,
    deadline: Instant,
    authority: Option<Authority>,
) -> (Pending, Arc<RequestState>, mpsc::Receiver<()>) {
    if let Some(authority) = &authority {
        if let Ok(mut state) = authority.0.lock() {
            state.requests += 1;
        }
    }
    let (wake_reply, receiver) = mpsc::sync_channel(1);
    let shared = Arc::new(RequestState {
        deadline,
        phase: Mutex::new(Phase::Queued),
        wake_reply,
        authority,
    });
    let pending = Pending {
        request,
        lease: RequestLease {
            shared: shared.clone(),
        },
    };
    (pending, shared, receiver)
}

impl RequestState {
    fn begin_prepare(&self) -> bool {
        self.begin_prepare_with(Instant::now)
    }

    fn begin_prepare_with(&self, now: impl FnOnce() -> Instant) -> bool {
        let authority = self.authority.as_ref().map(|a| a.0.lock());
        if authority
            .as_ref()
            .is_some_and(|s| s.as_ref().map_or(true, |s| !s.admitted()))
        {
            return false;
        }
        let Ok(mut phase) = self.phase.lock() else {
            return false;
        };
        if !matches!(*phase, Phase::Queued) {
            return false;
        }
        if now() >= self.deadline {
            *phase = Phase::Expired;
            return false;
        }
        *phase = Phase::Preparing;
        true
    }

    fn take_reply_or_expire(&self) -> Option<Value> {
        self.take_reply_or_expire_with(Instant::now)
    }

    fn take_reply_or_expire_with(&self, now: impl FnOnce() -> Instant) -> Option<Value> {
        let mut phase = self.phase.lock().ok()?;
        let now = now();
        match &mut *phase {
            Phase::Completed(response) => response.take(),
            Phase::Queued | Phase::Preparing if now >= self.deadline => {
                *phase = Phase::Expired;
                None
            }
            // A timeout cannot cancel already authorized publication. The
            // controller still owns its acknowledgement/adoption obligation.
            _ => None,
        }
    }
}

impl RequestLease {
    /// A worker waiting for a publication signal can release preparation at the deadline.
    #[cfg(target_os = "linux")]
    pub fn deadline(&self) -> Instant {
        self.shared.deadline
    }

    /// Advisory only; try_commit performs the authoritative locked check.
    pub fn is_expired(&self) -> bool {
        if self
            .shared
            .authority
            .as_ref()
            .is_some_and(|a| !a.authorized())
        {
            return true;
        }
        self.shared.phase.lock().map_or(true, |phase| {
            matches!(*phase, Phase::Expired) || Instant::now() >= self.shared.deadline
        })
    }

    /// Complete a rejection or read-only result before publication. This method
    /// grants no mutation authority; mutating callbacks must use run_immediate.
    pub fn respond(self, response: Value) -> bool {
        let authority = self.shared.authority.as_ref().map(|a| a.0.lock());
        if authority
            .as_ref()
            .is_some_and(|s| s.as_ref().map_or(true, |s| !s.admitted()))
        {
            return false;
        }
        let completed = {
            let Ok(mut phase) = self.shared.phase.lock() else {
                return false;
            };
            if !matches!(*phase, Phase::Preparing) {
                return false;
            }
            if Instant::now() >= self.shared.deadline {
                *phase = Phase::Expired;
                return false;
            }
            *phase = Phase::Completed(Some(response));
            true
        };
        let _ = self.shared.wake_reply.try_send(());
        completed
    }

    pub fn try_commit(self) -> Result<CommitLease, Expired> {
        self.try_commit_with(Instant::now)
    }

    fn try_commit_with(self, now: impl FnOnce() -> Instant) -> Result<CommitLease, Expired> {
        let mut authority = self.shared.authority.as_ref().map(|a| a.0.lock());
        if authority
            .as_ref()
            .is_some_and(|s| s.as_ref().map_or(true, |s| !s.admitted()))
        {
            return Err(Expired);
        }
        {
            let mut phase = self.shared.phase.lock().map_err(|_| Expired)?;
            if !matches!(*phase, Phase::Preparing) {
                return Err(Expired);
            }
            // Read the clock under the phase lock: a timestamp captured before
            // acquiring it could authorize publication after the deadline.
            if now() >= self.shared.deadline {
                *phase = Phase::Expired;
                return Err(Expired);
            }
            *phase = Phase::Committing;
            if let Some(Ok(state)) = &mut authority {
                state.commits += 1;
            }
        }
        Ok(CommitLease {
            shared: self.shared.clone(),
        })
    }

    /// Display name from this lease's socket owner, independent of editor UI state.
    pub fn client_display_name(&self) -> Option<String> {
        let state = self.shared.authority.as_ref()?.0.lock().ok()?;
        state
            .client
            .as_ref()
            .map(|(name, _)| crate::trust::display_name(name))
    }

    /// Authorize before executing legacy code, with no phase mutex held while
    /// the callback accesses editor state or performs its existing I/O.
    pub fn run_immediate(self, handle: impl FnOnce() -> Value) -> bool {
        if self.is_expired() {
            return false;
        }
        let Ok(commit) = self.try_commit() else {
            return false;
        };
        commit.complete(handle());
        true
    }
}

impl Drop for RequestLease {
    fn drop(&mut self) {
        let mut transferred = false;
        if let Ok(mut phase) = self.shared.phase.lock() {
            transferred = matches!(*phase, Phase::Committing);
            if matches!(*phase, Phase::Queued | Phase::Preparing) {
                *phase = Phase::Expired;
            }
        }
        if !transferred {
            if let Some(authority) = &self.shared.authority {
                if let Ok(mut state) = authority.0.lock() {
                    state.requests = state.requests.saturating_sub(1);
                }
            }
        }
    }
}

impl CommitLease {
    /// Publish the unchanged terminal wire response after editor adoption.
    /// Completion remains valid after the request deadline; a lost reply never
    /// reverses publication or authorizes an automatic retry.
    pub fn complete(self, response: Value) {
        if let Some(authority) = &self.shared.authority {
            if let Ok(mut state) = authority.0.lock() {
                let receipt = if serde_json::to_vec(&response)
                    .is_ok_and(|bytes| (bytes.len() as u64) < LIMIT)
                {
                    response.clone()
                } else {
                    json!({"ok":false,"error":{"code":"receipt_too_large","message":"Authorized operation completed, but its response exceeds bounded receipt storage. Inspect current state without replay."}})
                };
                state.receipts.push_back(receipt);
                if state.receipts.len() > 8 {
                    state.receipts.pop_front();
                }
            }
        }
        {
            let Ok(mut phase) = self.shared.phase.lock() else {
                return;
            };
            if !matches!(*phase, Phase::Committing) {
                return;
            }
            *phase = Phase::Completed(Some(response));
        }
        let _ = self.shared.wake_reply.try_send(());
    }
}

impl Drop for CommitLease {
    fn drop(&mut self) {
        if let Some(authority) = &self.shared.authority {
            if let Ok(mut state) = authority.0.lock() {
                state.commits = state.commits.saturating_sub(1);
                state.requests = state.requests.saturating_sub(1);
            }
        }
    }
}

pub mod browser;

/// Where an endpoint's `<stem>.sock` and `<stem>.json` live. A private test
/// directory is removed with the endpoint; the shared discovery directory is not.
#[cfg(unix)]
struct EndpointDir {
    path: std::path::PathBuf,
    stem: String,
    remove: bool,
}
#[cfg(unix)]
impl EndpointDir {
    fn path(&self) -> &std::path::Path {
        &self.path
    }
    fn file(&self, extension: &str) -> std::path::PathBuf {
        self.path.join(format!("{}.{extension}", self.stem))
    }
}
#[cfg(unix)]
impl From<tempfile::TempDir> for EndpointDir {
    fn from(directory: tempfile::TempDir) -> Self {
        Self {
            path: directory.keep(),
            stem: "editor".into(),
            remove: true,
        }
    }
}

pub struct Bridge {
    browser: Option<browser::BrowserPairing>,
    receiver: mpsc::Receiver<Pending>,
    /// A request taken off the queue to look at, not yet dispatched.
    next: Option<Pending>,
    #[cfg(unix)]
    directory: EndpointDir,
    #[cfg(windows)]
    locator_path: PathBuf,
    nonce: String,
    authority: Authority,
    stop: Arc<AtomicBool>,
    wake: mpsc::SyncSender<()>,
    worker: Option<JoinHandle<()>>,
    #[cfg(unix)]
    locator: Option<Locator>,
}

impl Bridge {
    /// Creates an unbound listener, never project authority. The Host owns the
    /// incarnation/generation; every Connect gets a new never-reused locator.
    #[cfg(all(test, unix))]
    pub fn start(ctx: egui::Context) -> std::io::Result<Self> {
        Self::start_for(
            ctx,
            connection::unpredictable()?,
            connection::unpredictable()?,
        )
    }
    #[cfg(unix)]
    pub fn start_for(
        ctx: egui::Context,
        incarnation: String,
        generation: String,
    ) -> std::io::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("rot-mcp-")
            .rand_bytes(24)
            .tempdir()?;
        // Cleanup is identity-scoped below, never recursive deletion of a path
        // another cooperating process may have replaced.
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))?;
        Self::start_at(ctx, directory.into(), incarnation, generation, None)
    }
    #[cfg(windows)]
    pub fn start_for(
        ctx: egui::Context,
        incarnation: String,
        generation: String,
    ) -> std::io::Result<Self> {
        Self::start_windows(
            ctx,
            &crate::discovery::directory(),
            incarnation,
            generation,
            None,
        )
    }

    /// Listen where `rot-mcp` finds running editors with a private record naming
    /// the project folder and scene.
    pub fn start_discoverable(
        ctx: egui::Context,
        incarnation: String,
        generation: String,
        directory: &std::path::Path,
        scene: Option<&std::path::Path>,
        trust: Option<std::path::PathBuf>,
    ) -> std::io::Result<Self> {
        let scene = scene.and_then(|s| s.canonicalize().ok());
        let project = scene.as_ref().and_then(|s| s.parent()).map(Into::into);
        let advertised = Advertised {
            project,
            scene,
            trust,
        };
        #[cfg(unix)]
        {
            crate::discovery::prepare(directory)?;
            let endpoint = EndpointDir {
                path: directory.to_path_buf(),
                stem: std::process::id().to_string(),
                remove: false,
            };
            // Files under this process ID belong to an exited editor that reused
            // it or to this editor's own retired endpoint.
            for extension in ["sock", "json"] {
                let _ = std::fs::remove_file(endpoint.file(extension));
            }
            Self::start_at(ctx, endpoint, incarnation, generation, Some(advertised))
        }
        #[cfg(windows)]
        Self::start_windows(ctx, directory, incarnation, generation, Some(advertised))
    }

    #[cfg(windows)]
    fn start_windows(
        ctx: egui::Context,
        directory: &Path,
        incarnation: String,
        generation: String,
        discovery: Option<Advertised>,
    ) -> std::io::Result<Self> {
        let (mut endpoint, listener) =
            connection::Endpoint::bind(directory, incarnation, generation, discovery.is_some())?;
        let (project, scene, trust) =
            discovery.map_or((None, None, None), |a| (a.project, a.scene, a.trust));
        endpoint.publish(project, scene)?;
        let locator = endpoint.locator().clone();
        let path = endpoint.path().to_path_buf();
        let identity = endpoint
            .identity()
            .ok_or_else(|| std::io::Error::other("missing locator identity"))?;
        Self::spawn(
            ctx,
            (locator, path, identity),
            trust,
            move || listener.try_accept(),
            move || endpoint.validate(),
        )
    }

    #[cfg(unix)]
    fn start_at(
        ctx: egui::Context,
        directory: EndpointDir,
        incarnation: String,
        generation: String,
        discovery: Option<Advertised>,
    ) -> std::io::Result<Self> {
        let path = directory.file("sock");
        let listener = connection::bind_socket(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        let mut locator = Locator::capture(&path, incarnation, generation)?;
        let mut trust = None;
        if let Some(advertised) = discovery {
            locator.project = advertised.project;
            locator.scene = advertised.scene;
            locator.started = crate::discovery::process_start(locator.pid);
            trust = advertised.trust;
        }
        let locator_path = directory.file("json");
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&locator_path)?;
        file.write_all(&serde_json::to_vec(&locator)?)?;
        use std::os::unix::fs::MetadataExt;
        let file_identity = (file.metadata()?.dev(), file.metadata()?.ino());
        let record = (locator.clone(), locator_path, file_identity);
        let worker_record = record.clone();
        let cleanup = SocketCleanup { locator, path };
        Self::spawn(
            ctx,
            record,
            trust,
            move || match listener.accept() {
                Ok((stream, _)) => Ok(Some(stream)),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
                Err(error) => Err(error),
            },
            move || {
                let _keep_socket = &cleanup;
                validate_record(&worker_record)
            },
            directory,
        )
    }

    fn spawn(
        ctx: egui::Context,
        record: EndpointRecord,
        trust: Option<PathBuf>,
        accept: impl Fn() -> std::io::Result<Option<connection::Stream>> + Send + 'static,
        validate: impl Fn() -> std::io::Result<()> + Send + 'static,
        #[cfg(unix)] directory: EndpointDir,
    ) -> std::io::Result<Self> {
        let locator = record.0.clone();
        #[cfg(windows)]
        let locator_path = record.1.clone();
        // One adapter sends one request at a time; the room is for bursts.
        let (sender, receiver) = mpsc::sync_channel(QUEUE);
        let (wake, wake_receiver) = mpsc::sync_channel(1);
        let authority = Authority::new();
        {
            let mut state = authority.0.lock().unwrap();
            state.listener_owned = true;
            state.endpoint = Some(record);
            #[cfg(windows)]
            {
                state.trust = trust.clone();
            }
        }
        let worker_authority = authority.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker_locator = locator.clone();
        let capability = connection::unpredictable()?;
        let worker = std::thread::Builder::new().name("rot-mcp-owner".into()).spawn(move || {
            let run = || -> std::io::Result<()> {
                while !worker_stop.load(Ordering::Acquire) && worker_authority.live() {
                    validate()?;
                    let Some(mut stream) = accept()? else {
                        let _ = wake_receiver.recv_timeout(connection::POLL);
                        continue;
                    };
                    let Ok(pid) = connection::peer_pid(&stream) else { continue; };
                    let mut framing = connection::Framing::default();
                    let hello_deadline = Instant::now() + connection::DEADLINE;
                    let hello = loop {
                        if worker_stop.load(Ordering::Acquire) || !worker_authority.live() { return Ok(()); }
                        validate()?;
                        if let Some(value) = framing.poll(&mut stream)? { break value; }
                        if Instant::now() >= hello_deadline { return Ok(()); }
                    };
                    if hello["wire"] != connection::WIRE || hello["binding"] != worker_locator.binding()
                        || hello.as_object().is_none_or(|m| m.len() != 3 + usize::from(hello.get("client").is_some()))
                        || hello["hello"].as_str().is_none_or(|s| s.len() != 64)
                        || hello.get("client").is_some_and(|c| client_identity(c).is_none()) {
                        let _ = connection::send(&mut stream, &denied("wire_incompatible"));
                        continue;
                    }
                    let client = hello.get("client").and_then(client_identity);
                    let owner = hello["hello"].as_str().unwrap().to_string();
                    // An app the creator chose Allow Always for connects
                    // without a prompt. Read the store before taking the lock.
                    #[cfg(unix)]
                    let mut store_seen = trust.as_deref().and_then(crate::trust::Store::modified);
                    let remembered = client.as_ref().zip(trust.as_ref())
                        .is_some_and(|((name, token), store)| crate::trust::Store::load(store).allowed(name, token));
                    {
                        let mut state = worker_authority.0.lock().map_err(|_| std::io::Error::other("authority poisoned"))?;
                        if !state.live || state.owner.is_some() { return Ok(()); }
                        state.owner = Some((owner.clone(), pid));
                        state.approved = remembered;
                        state.remembered = remembered;
                        state.client = client.clone();
                    }
                    ctx.request_repaint();
                    connection::send(&mut stream, &json!({"binding":worker_locator.binding(),"state":"approval_required"}))?;
                    // A single persistent owner socket. EOF, protocol failure or
                    // stop retires the whole connection; there is no takeover.
                    while !worker_stop.load(Ordering::Acquire) && worker_authority.live() {
                        validate()?;
                        let Some(request) = framing.poll(&mut stream)? else { continue; };
                        #[cfg(windows)]
                        if !worker_authority.0.lock().is_ok_and(|state| state.trust_valid()) {
                            worker_authority.revoke();
                            let _ = connection::send(&mut stream, &denied("trust_revoked"));
                            return Ok(());
                        }
                        if request == json!({"wire":connection::WIRE,"bind":owner}) {
                            let approved = worker_authority.authorized();
                            let reply = if approved { json!({"binding":worker_locator.binding(),"capability":capability}) }
                                else { json!({"state":"approval_required"}) };
                            connection::send(&mut stream, &reply)?;
                            continue;
                        }
                        // Revoke elsewhere (another editor, or the file) ends
                        // an Allow Always connection at its next call.
                        #[cfg(unix)]
                        if let (Some(store), Some((name, token))) = (&trust, &client) {
                            let modified = crate::trust::Store::modified(store);
                            if modified != store_seen {
                                store_seen = modified;
                                let allowed = crate::trust::Store::load(store).allowed(name, token);
                                let remembered = worker_authority.0.lock().is_ok_and(|s| s.remembered);
                                if remembered && !allowed {
                                    worker_authority.revoke();
                                    let _ = connection::send(&mut stream, &denied("trust_revoked"));
                                    return Ok(());
                                }
                            }
                        }
                        if !worker_authority.authorized() || request["wire"] != connection::WIRE
                            || request["binding"] != worker_locator.binding() || request["capability"] != capability
                            || request.as_object().is_none_or(|m| m.len() != 5) {
                            connection::send(&mut stream, &denied("unauthorized"))?;
                            continue;
                        }
                        let deadline = framing.deadline();
                        let value = json!({"operation":request["operation"],"arguments":request["arguments"]});
                        let (pending, state, result) = new_pending_authorized(value, deadline, Some(worker_authority.clone()));
                        if sender.try_send(pending).is_err() { connection::send(&mut stream, &denied("busy"))?; continue; }
                        ctx.request_repaint();
                        loop {
                            if let Some(reply) = state.take_reply_or_expire() {
                                #[cfg(windows)]
                                if !worker_authority.authorized() { return Ok(()); }
                                let reply = if serde_json::to_vec(&reply).map_or(true, |v| v.len() as u64 >= LIMIT) { denied("response_too_large") } else { reply };
                                connection::send(&mut stream, &reply)?;
                                break;
                            }
                            if Instant::now() >= deadline { connection::send(&mut stream, &denied("outcome_unknown"))?; break; }
                            if worker_stop.load(Ordering::Acquire) || !worker_authority.live() { return Ok(()); }
                            // Detect owner EOF even while preparation/publication
                            // is pending, without admitting pipelined requests.
                            if owner_sent_data_or_closed(&mut stream)? { return Ok(()); }
                            let _ = result.recv_timeout(connection::POLL);
                        }
                    }
                    return Ok(());
                }
                Ok(())
            };
            let _ = run();
            worker_authority.revoke();
            drop(accept);
            drop(validate);
            ctx.request_repaint();
        })?;
        Ok(Self {
            browser: None,
            receiver,
            next: None,
            #[cfg(unix)]
            directory,
            #[cfg(windows)]
            locator_path,
            nonce: locator.incarnation.clone(),
            authority,
            stop,
            wake,
            worker: Some(worker),
            #[cfg(unix)]
            locator: Some(locator),
        })
    }

    pub fn authority(&self) -> Authority {
        self.authority.clone()
    }
    pub fn approved(&self) -> bool {
        self.authority.authorized()
    }
    /// Local owner only; no unauthenticated transport receipt exception.
    pub fn take_terminal_receipts(&self) -> Vec<Value> {
        self.authority
            .0
            .lock()
            .map(|mut s| s.receipts.drain(..).collect())
            .unwrap_or_default()
    }
    pub fn locator_path(&self) -> std::path::PathBuf {
        #[cfg(unix)]
        return self.directory.file("json");
        #[cfg(windows)]
        self.locator_path.clone()
    }
    pub fn pending_owner(&self) -> Option<(String, u32)> {
        self.authority.0.lock().ok()?.owner.clone()
    }
    /// The connected AI app's name and trust token, when its adapter named it.
    pub fn client(&self) -> Option<(String, String)> {
        self.authority.0.lock().ok()?.client.clone()
    }
    /// After Allow Always: a revoke in the store now ends this connection.
    pub fn remember_client(&self) {
        if let Ok(mut state) = self.authority.0.lock() {
            state.remembered = state.client.is_some();
        }
    }
    /// This API is human-owner-only, never reachable through MCP. CP2 supplies UI.
    pub fn approve_owner(&self, owner: &(String, u32)) -> bool {
        let Ok(mut state) = self.authority.0.lock() else {
            return false;
        };
        if !state.live
            || !state.endpoint_valid()
            || state.approved
            || state.owner.as_ref() != Some(owner)
        {
            return false;
        }
        state.approved = true;
        true
    }
    /// Bounded pending slot; neither selection nor transport can grant authority.
    #[cfg(all(test, unix))]
    pub(crate) fn request_browser(&mut self, request: browser::BrowserRequest) -> &'static str {
        if !self.authority.live()
            || request.id.len() != 64
            || !request.id.bytes().all(|b| b.is_ascii_hexdigit())
            || request.context.len() > 2048
        {
            return "denied";
        }
        let pairing = self
            .browser
            .get_or_insert_with(|| browser::BrowserPairing::new(request.clone()));
        pairing.state(&request)
    }
    pub fn browser_request(&self) -> Option<browser::BrowserRequest> {
        let pairing = self.browser.as_ref()?;
        (self.authority.live() && pairing.state(pairing.request()) == "pending")
            .then(|| pairing.request().clone())
    }
    /// Human-native only; deliberately absent from every command/MCP dispatcher.
    pub fn approve_browser(&mut self, request: &browser::BrowserRequest) -> bool {
        self.approved() && self.browser.as_mut().is_some_and(|p| p.approve(request))
    }
    pub fn deny_browser(&mut self) {
        if let Some(pairing) = &mut self.browser {
            pairing.deny();
        }
    }
    #[cfg(all(test, unix))]
    pub(crate) fn browser_authorized(&self, request: &browser::BrowserRequest) -> bool {
        self.approved()
            && self
                .browser
                .as_ref()
                .is_some_and(|p| p.state(request) == "approved")
    }
    pub fn disconnect(&mut self) {
        self.deny_browser();
        self.authority.revoke();
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
        // Bounded queue cancellation needs no further editor dispatch pass.
        self.next = None;
        while self.receiver.try_recv().is_ok() {}
    }
    /// Never join a running thread on the UI. Revoked may still be draining
    /// authorized publication; retired requires both owned obligations gone.
    pub fn poll_retired(&mut self) -> bool {
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            let _ = self.worker.take().unwrap().join();
            if let Ok(mut state) = self.authority.0.lock() {
                state.listener_owned = false;
            }
        }
        let retired = self.worker.is_none() && !self.authority.live() && !self.authority.draining();
        #[cfg(unix)]
        if retired {
            self.cleanup_job().run();
        }
        retired
    }

    fn cleanup_job(&self) -> EndpointCleanup {
        EndpointCleanup {
            #[cfg(unix)]
            directory: self.directory.path().to_path_buf(),
            #[cfg(unix)]
            socket: self.directory.file("sock"),
            #[cfg(unix)]
            remove_directory: self.directory.remove,
            #[cfg(unix)]
            locator: self.locator.clone(),
            authority: self.authority.clone(),
        }
    }
    #[cfg(all(test, unix))]
    pub fn dispatch_command(&mut self, handle: impl FnOnce(&str, &str, Value) -> Value) -> bool {
        self.dispatch_request(|nonce, operation, arguments, lease| {
            lease.run_immediate(|| handle(nonce, operation, arguments));
        })
    }

    /// Admit at most one request this frame. A deferred handler retains its lease
    /// during preparation and consumes it at final publication authorization.
    /// The operation of the next waiting request, if any.
    pub fn waiting(&mut self) -> Option<String> {
        if self.next.is_none() {
            self.next = self.receiver.try_recv().ok();
        }
        self.next
            .as_ref()
            .map(|p| p.request["operation"].as_str().unwrap_or("").to_owned())
    }
    /// Like `waiting`, but waits until `deadline` for a request to arrive.
    pub fn wait_for_request(&mut self, deadline: Instant) -> Option<String> {
        if self.next.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            self.next = self.receiver.recv_timeout(left).ok();
        }
        self.waiting()
    }
    pub fn dispatch_request(
        &mut self,
        handle: impl FnOnce(&str, &str, Value, RequestLease),
    ) -> bool {
        // One command per frame; never drain unbounded external work into UI.
        if let Some(pending) = self.next.take().or_else(|| self.receiver.try_recv().ok()) {
            if !pending.lease.shared.begin_prepare() {
                return false;
            }
            let started = Instant::now();
            let Pending { request, lease } = pending;
            match request.as_object() {
                Some(map)
                    if map.len() == 2
                        && map.contains_key("operation")
                        && map.contains_key("arguments") =>
                {
                    handle(
                        &self.nonce,
                        request["operation"].as_str().unwrap_or(""),
                        request["arguments"].clone(),
                        lease,
                    );
                }
                _ => {
                    lease.respond(json!({"ok":false,"error":{"code":"invalid_arguments","message":"Expected operation and arguments only"}}));
                }
            }
            if started.elapsed() > Duration::from_millis(50) {
                eprintln!("MCP dispatch exceeded 50ms: {:?}", started.elapsed());
            }
            return true;
        }
        false
    }
}

#[cfg(unix)]
struct SocketCleanup {
    locator: Locator,
    path: PathBuf,
}

#[cfg(unix)]
impl Drop for SocketCleanup {
    fn drop(&mut self) {
        if self.locator.validate_socket(&self.path).is_ok() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct EndpointCleanup {
    #[cfg(unix)]
    directory: std::path::PathBuf,
    #[cfg(unix)]
    socket: std::path::PathBuf,
    #[cfg(unix)]
    remove_directory: bool,
    #[cfg(unix)]
    locator: Option<Locator>,
    authority: Authority,
}
impl EndpointCleanup {
    #[cfg(unix)]
    fn run(&self) {
        use std::os::unix::fs::MetadataExt;
        let Some(locator) = &self.locator else {
            return;
        };
        let Ok(dir) = std::fs::symlink_metadata(&self.directory) else {
            return;
        };
        if !dir.is_dir() || dir.dev() != locator.directory_dev || dir.ino() != locator.directory_ino
        {
            return;
        }
        if locator.validate_socket(&self.socket).is_ok() {
            let _ = std::fs::remove_file(&self.socket);
        }
        if let Ok(state) = self.authority.0.lock() {
            if let Some((_, path, (dev, ino))) = &state.endpoint {
                if std::fs::symlink_metadata(path)
                    .is_ok_and(|meta| meta.is_file() && meta.dev() == *dev && meta.ino() == *ino)
                {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        if self.remove_directory {
            let _ = std::fs::remove_dir(&self.directory); // Empty original only.
        }
    }
    fn joined(&self) {
        if let Ok(mut state) = self.authority.0.lock() {
            state.listener_owned = false;
        }
        // The listener worker owns and retires the Windows endpoint.
        #[cfg(unix)]
        self.run();
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.disconnect();
        let cleanup = self.cleanup_job();
        if let Some(worker) = self.worker.take() {
            if worker.is_finished() {
                let _ = worker.join();
                cleanup.joined();
            } else {
                // Abnormal owner destruction has no UI owner left to poll.
                // Transfer the actual listener JoinHandle to one finite join
                // job, never detach the listener or block this caller. This is
                // not a discovery/service daemon and normal retirement needs no
                // extra thread. `listener_owned` remains true until real join.
                std::thread::spawn(move || {
                    let _ = worker.join();
                    cleanup.joined();
                });
            }
        } else {
            #[cfg(unix)]
            cleanup.run();
        }
    }
}

fn owner_sent_data_or_closed(stream: &mut connection::Stream) -> std::io::Result<bool> {
    use std::io::ErrorKind;
    let mut byte = [0];
    #[cfg(unix)]
    let probe = {
        use std::io::Read;
        stream.set_nonblocking(true)?;
        let probe = stream.read(&mut byte);
        stream.set_nonblocking(false)?;
        probe
    };
    #[cfg(windows)]
    let probe = stream.read_with_timeout(&mut byte, Duration::ZERO);
    match probe {
        Ok(_) => Ok(true),
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

/// `{"name": printable, at most 64 bytes, "token": 64 hex digits}`.
fn client_identity(value: &Value) -> Option<(String, String)> {
    let map = value.as_object()?;
    let name = map.get("name")?.as_str()?;
    let token = map.get("token")?.as_str()?;
    (map.len() == 2
        && crate::trust::valid_name(name)
        && token.len() == 64
        && token.bytes().all(|b| b.is_ascii_hexdigit()))
    .then(|| (name.to_owned(), token.to_owned()))
}

/// Where a discoverable endpoint advertises itself and checks trust.
struct Advertised {
    project: Option<std::path::PathBuf>,
    scene: Option<std::path::PathBuf>,
    trust: Option<std::path::PathBuf>,
}

fn denied(code: &str) -> Value {
    json!({"ok":false,"error":{"code":code,"message":"Unapproved, retired or incompatible owner transport; no automatic replay."}})
}

#[cfg(all(test, unix))]
pub(crate) fn queued_test_bridge(
    request: Value,
    deadline: Instant,
) -> (Bridge, impl FnMut() -> Option<Value>) {
    let (sender, receiver) = mpsc::sync_channel(1);
    let (pending, state, _) = new_pending(request, deadline);
    assert!(sender.try_send(pending).is_ok());
    (
        Bridge {
            browser: None,
            receiver,
            next: None,
            directory: tempfile::tempdir().unwrap().into(),
            nonce: "test".into(),
            authority: Authority::new(),
            stop: Arc::new(AtomicBool::new(false)),
            wake: mpsc::sync_channel(1).0,
            worker: None,
            locator: None,
        },
        move || state.take_reply_or_expire(),
    )
}

#[cfg(all(test, unix))]
pub(crate) fn preparing_test_lease(
    deadline: Instant,
) -> (RequestLease, impl FnMut() -> Option<Value>) {
    let (pending, state, _wake) = new_pending(json!({}), deadline);
    assert!(state.begin_prepare_with(|| deadline - Duration::from_nanos(1)));
    (pending.lease, move || state.take_reply_or_expire())
}

#[cfg(all(test, unix))]
pub(crate) fn owned_test_lease(
    deadline: Instant,
) -> (RequestLease, impl FnMut() -> Option<Value>, Authority) {
    owned_test_lease_from_app(deadline, None)
}

#[cfg(all(test, unix))]
pub(crate) fn owned_test_lease_from_app(
    deadline: Instant,
    app: Option<&str>,
) -> (RequestLease, impl FnMut() -> Option<Value>, Authority) {
    let authority = Authority::test_approved();
    authority.0.lock().unwrap().client = app.map(|app| (app.into(), "test-trust-token".into()));
    let (pending, state, _) = new_pending_authorized(json!({}), deadline, Some(authority.clone()));
    assert!(state.begin_prepare());
    (
        pending.lease,
        move || state.take_reply_or_expire(),
        authority,
    )
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;
    use std::io::BufReader;
    use std::os::unix::fs::FileTypeExt;

    #[test]
    fn terminal_receipt_retention_bounds_count_and_bytes() {
        let authority = Authority::test_approved();
        for size in [8, 8, 8, 8, 8, 8, 8, 8, 8, LIMIT as usize * 2] {
            let commit = authority.authorize_publication().unwrap();
            commit.complete(json!({"ok":true,"result":{"payload":"x".repeat(size)}}));
        }
        let state = authority.0.lock().unwrap();
        assert_eq!(state.receipts.len(), 8);
        assert!(state
            .receipts
            .iter()
            .all(|receipt| serde_json::to_vec(receipt).unwrap().len() < LIMIT as usize));
    }

    #[test]
    fn dropping_owner_never_joins_a_blocked_service_on_the_caller() {
        let (release, blocked) = mpsc::sync_channel(1);
        let authority = Authority::new();
        authority.0.lock().unwrap().listener_owned = true;
        let worker = std::thread::spawn(move || {
            blocked.recv_timeout(Duration::from_secs(3)).unwrap();
        });
        let (dropped, observed) = mpsc::sync_channel(1);
        let bridge = Bridge {
            browser: None,
            receiver: mpsc::sync_channel(1).1,
            next: None,
            directory: tempfile::tempdir().unwrap().into(),
            nonce: "drop-test".into(),
            authority: authority.clone(),
            stop: Arc::new(AtomicBool::new(false)),
            wake: mpsc::sync_channel(1).0,
            worker: Some(worker),
            locator: None,
        };
        let owner = std::thread::spawn(move || {
            drop(bridge);
            dropped.send(()).unwrap();
        });
        let nonblocking = observed.recv_timeout(Duration::from_millis(100)).is_ok();
        release.send(()).unwrap();
        owner.join().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while authority.draining() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            nonblocking,
            "Drop waited on a running service rather than handing off owned retirement"
        );
        assert!(
            !authority.draining(),
            "asynchronous join obligation did not finish"
        );
    }

    #[test]
    fn revoked_preparation_remains_draining_until_its_owner_releases_cleanup() {
        let authority = Authority::test_approved();
        let (pending, state, _) = new_pending_authorized(
            json!({}),
            Instant::now() + Duration::from_secs(30),
            Some(authority.clone()),
        );
        assert!(state.begin_prepare());
        authority.revoke();
        assert!(
            authority.draining(),
            "revoked preparation still owns cancellation/cleanup"
        );
        drop(pending);
        assert!(!authority.draining());
    }

    #[test]
    #[ignore = "isolated proc FD/thread accounting; run exact with --ignored --test-threads=1"]
    fn retirement_returns_owned_listener_threads_and_fds_after_twenty_cycles() {
        let ctx = egui::Context::default();
        let count = |path| std::fs::read_dir(path).unwrap().count();
        let baseline = (count("/proc/self/fd"), count("/proc/self/task"));
        for cycle in 0..20 {
            let mut bridge = Bridge::start(ctx.clone()).unwrap();
            let path = bridge.directory.path().to_path_buf();
            let mut owner = if cycle % 3 != 0 {
                Some(approved(&bridge).0)
            } else {
                None
            };
            if cycle % 3 == 2 {
                owner.as_mut().unwrap().write_all(b"{").unwrap();
            }
            bridge.disconnect();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !bridge.poll_retired() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(owner);
            drop(bridge);
            assert!(!path.exists(), "original runtime directory was not cleaned");
            assert!(!std::fs::read_to_string("/proc/net/unix")
                .unwrap()
                .contains(path.to_str().unwrap()));
            assert_eq!(
                (count("/proc/self/fd"), count("/proc/self/task")),
                baseline,
                "cycle {cycle}"
            );
        }
        println!(
            "20 retired cycles; FD/thread baseline {:?}; final {:?}; owned listeners=0",
            baseline,
            (count("/proc/self/fd"), count("/proc/self/task"))
        );
    }

    #[test]
    fn revocation_and_publication_have_barrier_controlled_terminal_ownership() {
        use std::sync::Barrier;
        for ordering in ["queued", "prepared", "authorized"] {
            let authority = Authority::new();
            authority.0.lock().unwrap().approved = true;
            let deadline = Instant::now() + Duration::from_secs(30);
            let (pending, state, receiver) =
                new_pending_authorized(json!({}), deadline, Some(authority.clone()));
            if ordering == "queued" {
                authority.revoke();
                assert!(!state.begin_prepare());
                assert!(pending.lease.try_commit().is_err());
                continue;
            }
            assert!(state.begin_prepare());
            let barrier = Arc::new(Barrier::new(2));
            let worker_barrier = barrier.clone();
            let (ready, observed) = mpsc::sync_channel(1);
            let worker = std::thread::spawn(move || {
                if ordering == "prepared" {
                    ready.send(()).unwrap();
                    worker_barrier.wait();
                }
                let commit = pending.lease.try_commit();
                if ordering == "authorized" {
                    assert!(commit.is_ok());
                    ready.send(()).unwrap();
                    worker_barrier.wait();
                }
                if let Ok(commit) = commit {
                    commit.complete(
                        json!({"ok":true,"result":{"old_generation":"adopted_then_cleaned"}}),
                    );
                    true
                } else {
                    false
                }
            });
            observed.recv_timeout(Duration::from_secs(2)).unwrap();
            authority.revoke();
            assert!(
                authority.draining(),
                "preparation cleanup and authorized adoption remain owned"
            );
            assert!(state.take_reply_or_expire_with(|| deadline).is_none());
            drop(receiver); // Lost reply never releases authorized adoption.
            barrier.wait();
            assert_eq!(worker.join().unwrap(), ordering == "authorized");
            assert!(!authority.draining());
            assert_eq!(
                state.take_reply_or_expire_with(|| deadline).is_some(),
                ordering == "authorized"
            );
            assert_eq!(
                authority.0.lock().unwrap().receipts.len(),
                usize::from(ordering == "authorized")
            );
        }
    }

    #[test]
    fn pinned_endpoint_replacement_revokes_prepared_publication_and_stale_clients() {
        use std::os::unix::fs::symlink;
        for replacement in ["socket", "socket_symlink", "locator", "directory_symlink"] {
            let mut bridge = Bridge::start(egui::Context::default()).unwrap();
            let (owner, _) = approved(&bridge);
            let fixture_directory = bridge.directory.path().to_path_buf();
            let mut client = connection::Client::open(bridge.locator_path()).unwrap();
            let authority = bridge.authority();
            let (pending, state, _) = new_pending_authorized(
                json!({}),
                Instant::now() + Duration::from_secs(30),
                Some(authority),
            );
            assert!(state.begin_prepare());
            let path = bridge.directory.path().join("editor.sock");
            let mut other_listener = None;
            let moved = bridge.directory.path().with_extension("moved");
            match replacement {
                "socket" => {
                    std::fs::remove_file(&path).unwrap();
                    other_listener = Some(connection::bind_socket(&path).unwrap());
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                        .unwrap();
                }
                "socket_symlink" => {
                    std::fs::rename(&path, path.with_extension("original")).unwrap();
                    symlink(path.with_extension("original"), &path).unwrap();
                }
                "locator" => {
                    let original = bridge.locator_path();
                    std::fs::rename(&original, original.with_extension("original")).unwrap();
                    std::fs::copy(original.with_extension("original"), &original).unwrap();
                }
                _ => {
                    std::fs::rename(bridge.directory.path(), &moved).unwrap();
                    symlink(&moved, bridge.directory.path()).unwrap();
                }
            }
            assert!(
                pending.lease.try_commit().is_err(),
                "{replacement} must fail final authorization"
            );
            assert_eq!(client.call("scene_inspect", &json!({}))["ok"], false);
            assert!(
                connection::Client::open(bridge.locator_path()).is_err()
                    || replacement == "locator",
                "symlinks cannot bind"
            );
            bridge.disconnect();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !bridge.poll_retired() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            drop(owner);
            drop(other_listener);
            if replacement == "directory_symlink" {
                std::fs::remove_file(bridge.directory.path()).unwrap();
                std::fs::rename(&moved, bridge.directory.path()).unwrap();
            }
            drop(bridge);
            if replacement == "socket" {
                assert!(
                    std::fs::symlink_metadata(&path)
                        .unwrap()
                        .file_type()
                        .is_socket(),
                    "retirement deleted a replacement socket"
                );
            }
            if replacement == "locator" {
                assert!(
                    fixture_directory.join("editor.json").is_file(),
                    "retirement deleted a replacement locator"
                );
            }
            // Only the test allocator may clean its replacement fixtures.
            if fixture_directory.exists() {
                std::fs::remove_dir_all(fixture_directory).unwrap();
            }
        }
    }

    pub(crate) fn receive(stream: &mut std::os::unix::net::UnixStream) -> Value {
        let mut framing = connection::Framing::default();
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(reply) = framing.poll(stream).unwrap() {
                return reply;
            }
            assert!(Instant::now() < deadline, "reply deadline");
        }
    }
    pub(crate) fn approved(bridge: &Bridge) -> (std::os::unix::net::UnixStream, Value) {
        let mut stream =
            connection::connect_socket(&bridge.directory.path().join("editor.sock")).unwrap();
        let locator = bridge.locator.as_ref().unwrap();
        let owner = connection::unpredictable().unwrap();
        connection::send(
            &mut stream,
            &json!({"wire":connection::WIRE,"hello":owner,"binding":locator.binding()}),
        )
        .unwrap();
        assert_eq!(receive(&mut stream)["state"], "approval_required");
        assert!(bridge.approve_owner(&bridge.pending_owner().unwrap()));
        connection::send(&mut stream, &json!({"wire":connection::WIRE,"bind":owner})).unwrap();
        let handshake = receive(&mut stream);
        assert!(handshake["capability"].is_string());
        (stream, handshake)
    }
    pub(crate) fn frame(handshake: &Value, operation: &str, arguments: Value) -> Value {
        json!({"wire":connection::WIRE,"binding":handshake["binding"],"capability":handshake["capability"],"operation":operation,"arguments":arguments})
    }
    fn roundtrip(
        bridge: &mut Bridge,
        stream: &std::os::unix::net::UnixStream,
        request: Value,
    ) -> (Value, usize) {
        let mut stream = stream.try_clone().unwrap();
        let worker = std::thread::spawn(move || {
            connection::send(&mut stream, &request).unwrap();
            receive(&mut stream)
        });
        let mut calls = 0;
        let deadline = Instant::now() + Duration::from_secs(4);
        while !worker.is_finished() {
            bridge.dispatch_command(|_, op, _| {
                calls += 1;
                json!({"ok":true,"result":{"operation":op}})
            });
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        (worker.join().unwrap(), calls)
    }

    #[test]
    fn two_editor_transport_authenticates_reads_mutations_and_owner_loss() {
        let mut a = Bridge::start(egui::Context::default()).unwrap();
        let mut b = Bridge::start(egui::Context::default()).unwrap();
        let (owner_a, handshake_a) = approved(&a);
        let (owner_b, handshake_b) = approved(&b);
        assert_ne!(handshake_a["binding"], handshake_b["binding"]);
        // Use the owning capability inventory, not a second hand-maintained
        // matrix. All v23 operations cross the same gate.
        let operations: Vec<_> = crate::scene_editor::SCENE_CAPABILITIES.to_vec();
        assert_eq!(operations.len(), 64);
        assert!(operations.contains(&"project_audio_edit"));
        assert!(operations.contains(&"project_player_edit"));
        assert!(operations.contains(&"scene_copy_local_transform"));
        assert!(operations.contains(&"scene_place_on_ground"));
        for debugger_op in [
            "script_debugger_inspect",
            "script_debugger_breakpoint",
            "script_debugger_resume",
        ] {
            assert!(operations.contains(&debugger_op));
        }
        for op in operations {
            for bad in ["missing", "wrong", "other_editor"] {
                let mut request = frame(&handshake_b, op, json!({}));
                match bad {
                    "missing" => {
                        request.as_object_mut().unwrap().remove("capability");
                    }
                    "wrong" => request["capability"] = json!("not-a-capability"),
                    _ => {
                        request["binding"] = handshake_a["binding"].clone();
                        request["capability"] = handshake_a["capability"].clone();
                    }
                }
                let (reply, calls) = roundtrip(&mut b, &owner_b, request);
                assert_eq!(reply["error"]["code"], "unauthorized");
                assert_eq!(calls, 0, "wrong-project access for {op}/{bad}");
            }
            let (reply, calls) = roundtrip(&mut b, &owner_b, frame(&handshake_b, op, json!({})));
            assert_eq!(reply["ok"], true);
            assert_eq!(reply["result"]["operation"], op);
            assert_eq!(calls, 1);
        }
        drop(owner_a);
        drop(owner_b);
        let deadline = Instant::now() + Duration::from_secs(3);
        while !a.poll_retired() || !b.poll_retired() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!a.directory.path().join("editor.sock").exists());
        assert!(!b.directory.path().join("editor.sock").exists());
        assert!(
            !a.approve_owner(&a.pending_owner().unwrap()),
            "no restart reclaim"
        );
    }

    // Two editors and a dead record: the adapter picks the editor whose
    // project holds its working directory and still needs approval.
    #[test]
    fn discovered_editor_is_chosen_by_project_and_still_needs_approval() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let directory = root.join("rot");
        let (mine, other) = (root.join("Mine"), root.join("Other"));
        std::fs::create_dir_all(mine.join("Assets")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(mine.join("scene.json"), "{}").unwrap();
        let mut bridge = Bridge::start_discoverable(
            egui::Context::default(),
            "i".into(),
            "g".into(),
            &directory,
            Some(mine.join("scene.json").as_path()),
            None,
        )
        .unwrap();
        let mut sleeper = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let mut dead = std::process::Command::new("true").spawn().unwrap();
        dead.wait().unwrap();
        let record = std::fs::read(bridge.locator_path()).unwrap();
        for (pid, started, project) in [
            (
                sleeper.id(),
                crate::discovery::process_start(sleeper.id()),
                &other,
            ),
            (dead.id(), Some("1".into()), &other),
        ] {
            let mut locator: Locator = serde_json::from_slice(&record).unwrap();
            (locator.pid, locator.started, locator.project) = (pid, started, Some(project.clone()));
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(directory.join(format!("{pid}.json")))
                .unwrap()
                .write_all(&serde_json::to_vec(&locator).unwrap())
                .unwrap();
        }
        let running = crate::discovery::list(&directory);
        assert_eq!(running.len(), 2);
        assert!(!directory.join(format!("{}.json", dead.id())).exists());
        let crate::discovery::Choice::One(chosen) =
            crate::discovery::choose(running, Some(&mine.join("Assets")))
        else {
            panic!("expected the editor holding the working directory");
        };
        assert_eq!(chosen.pid, std::process::id());
        assert_eq!(chosen.scene, Some(mine.join("scene.json")));

        let mut client = connection::Client::open(chosen.record).unwrap();
        assert_eq!(
            client.call("scene_inspect", &json!({}))["error"]["code"],
            "approval_required"
        );
        assert!(bridge.approve_owner(&bridge.pending_owner().unwrap()));
        let worker = std::thread::spawn(move || client.call("scene_inspect", &json!({})));
        let deadline = Instant::now() + Duration::from_secs(4);
        while !worker.is_finished() {
            bridge.dispatch_command(|_, op, _| json!({"ok":true,"result":{"operation":op}}));
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            worker.join().unwrap()["result"]["operation"],
            "scene_inspect"
        );
        sleeper.kill().unwrap();
        sleeper.wait().unwrap();
        bridge.disconnect();
        while !bridge.poll_retired() {
            assert!(Instant::now() < deadline + Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(crate::discovery::list(&directory).is_empty());
        assert!(directory.is_dir(), "the shared directory stays");
    }

    // Allow Always survives an editor restart; a revoked or unknown app, or a
    // wrong token, waits for the creator again.
    #[test]
    fn allowed_app_reconnects_without_a_prompt_until_revoked() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("rot");
        let store = root.path().join("config/rot/ai-apps.json");
        let token = crate::trust::Store::token_for(&store, "claude-code").unwrap();
        let start = || {
            Bridge::start_discoverable(
                egui::Context::default(),
                connection::unpredictable().unwrap(),
                "g".into(),
                &directory,
                None,
                Some(store.clone()),
            )
            .unwrap()
        };
        let call = |bridge: &mut Bridge, token: &str| {
            let mut client = connection::Client::open(bridge.locator_path()).unwrap();
            client.identify(json!({"name":"claude-code","token":token}));
            let worker = std::thread::spawn(move || client.call("scene_inspect", &json!({})));
            let deadline = Instant::now() + Duration::from_secs(4);
            while !worker.is_finished() {
                bridge.dispatch_command(|_, _, _| json!({"ok":true,"result":{}}));
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            worker.join().unwrap()
        };
        let retire = |mut bridge: Bridge| {
            bridge.disconnect();
            let deadline = Instant::now() + Duration::from_secs(3);
            while !bridge.poll_retired() {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
        };

        let mut bridge = start();
        assert_eq!(
            call(&mut bridge, &token)["error"]["code"],
            "approval_required"
        );
        assert_eq!(bridge.client(), Some(("claude-code".into(), token.clone())));
        retire(bridge);

        crate::trust::Store::allow(&store, "claude-code", &token).unwrap();
        for _restart in 0..2 {
            let mut bridge = start();
            assert_eq!(call(&mut bridge, &token)["ok"], true);
            retire(bridge);
        }
        let mut bridge = start();
        assert_eq!(
            call(&mut bridge, &"0".repeat(64))["error"]["code"],
            "approval_required"
        );
        retire(bridge);

        crate::trust::Store::revoke(&store, "claude-code").unwrap();
        let mut bridge = start();
        assert_eq!(
            call(&mut bridge, &token)["error"]["code"],
            "approval_required"
        );
        retire(bridge);
    }

    #[test]
    fn unapproved_transport_never_discloses_project_or_mutates() {
        use std::io::BufRead;
        let mut bridge = Bridge::start(egui::Context::default()).unwrap();
        for operation in [
            "scene_inspect",
            "scene_create",
            "script_debugger_inspect",
            "script_debugger_breakpoint",
            "script_debugger_resume",
        ] {
            let mut stream =
                connection::connect_socket(&bridge.directory.path().join("editor.sock")).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            writeln!(stream, "{}", json!({"operation":operation,"arguments":{}})).unwrap();
            let client = std::thread::spawn(move || {
                let mut reply = String::new();
                BufReader::new(stream).read_line(&mut reply).unwrap();
                reply
            });
            while !client.is_finished() {
                bridge.dispatch_command(|_, _, _| {
                    panic!("unapproved project access reached dispatch")
                });
                std::thread::sleep(Duration::from_millis(1));
            }
            let reply: Value = serde_json::from_str(&client.join().unwrap()).unwrap();
            assert_eq!(reply["ok"], false);
        }
    }

    // Raw same-user socket frames must reject before a mutable editor callback;
    // testing normalized Values alone cannot detect duplicate-key loss.
    #[test]
    fn raw_socket_duplicates_never_dispatch_and_string_payload_is_opaque() {
        use std::io::BufRead;
        for raw in [
            r#"{"input_frame":{"fire":{"type":"axis1d","value":0},"fire":{"type":"axis1d","value":1}}}"#,
            r#"{"input_frame":{"fire":{"type":"axis1d","value":0,"value":1}}}"#,
            r#"{"value":{"type":"text","value":"-- {\"key\":1,\"key\":2}"}}"#,
        ] {
            let mut bridge = Bridge::start(egui::Context::default()).unwrap();
            let (mut stream, handshake) = approved(&bridge);
            let mut request = frame(&handshake, "scene_components_edit", json!({})).to_string();
            request = request.replacen("\"arguments\":{}", &format!("\"arguments\":{raw}"), 1);
            let valid = rot_support::strict_json::parse(request.as_bytes()).is_ok();
            let worker = std::thread::spawn(move || {
                writeln!(stream, "{request}").unwrap();
                let mut line = String::new();
                let _ = BufReader::new(stream).read_line(&mut line);
                line
            });
            let mut observed = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(4);
            while !worker.is_finished() {
                bridge.dispatch_command(|_, _, arguments| {
                    observed.push(arguments);
                    json!({"ok":true,"result":{}})
                });
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            let response = worker.join().unwrap();
            if valid {
                assert_eq!(
                    serde_json::from_str::<Value>(&response).unwrap()["ok"],
                    true
                );
                assert_eq!(observed, vec![serde_json::from_str::<Value>(raw).unwrap()]);
            } else {
                assert!(
                    response.is_empty(),
                    "invalid raw frame closes the owner transport"
                );
                assert!(
                    observed.is_empty(),
                    "duplicate raw input reached editor dispatch"
                );
            }
        }
    }

    #[test]
    fn expired_queued_edit_never_executes_even_when_editor_wins_lock() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let directory = tempfile::tempdir().unwrap();
        let mut bridge = Bridge {
            browser: None,
            receiver,
            next: None,
            directory: directory.into(),
            nonce: "test".into(),
            authority: Authority::new(),
            stop: Arc::new(AtomicBool::new(false)),
            wake: mpsc::sync_channel(1).0,
            worker: None,
            locator: None,
        };
        let mut dispatched = false;
        let request = json!({"operation":"edit","arguments":{"config":{"transfer_per_tick":"4"}}});
        let (pending, state, result) =
            new_pending(request.clone(), Instant::now() - Duration::from_secs(1));
        assert!(sender.send(pending).is_ok());
        assert!(!bridge.dispatch_command(|_, _, _| {
            dispatched = true;
            json!({"ok":true})
        }));
        assert!(!dispatched);
        assert!(result.try_recv().is_err());
        assert!(state.take_reply_or_expire().is_none());

        let (pending, state, result) =
            new_pending(request, Instant::now() + Duration::from_secs(60));
        assert!(sender.send(pending).is_ok());
        assert!(bridge.dispatch_command(|_, op, args| {
            dispatched = true;
            assert_eq!(op, "edit");
            assert_eq!(args["config"]["transfer_per_tick"], "4");
            json!({"ok":true})
        }));
        assert!(dispatched);
        assert!(result.try_recv().is_ok());
        assert_eq!(state.take_reply_or_expire().unwrap()["ok"], true);
    }

    // Boundary risk: timeout and publication contend over one authority, while
    // precommit replies and postcommit replies have different deadline rules.
    #[test]
    fn lease_expiry_commit_and_reply_loss_have_one_terminal_ordering() {
        let deadline = Instant::now() + Duration::from_secs(60);
        let before = deadline - Duration::from_nanos(1);
        for ordering in [
            "expired_preparing",
            "rejection_after_expiry",
            "at_deadline",
            "commit_first",
            "reply_first",
            "reply_lost",
        ] {
            let (pending, state, receiver) = new_pending(json!({}), deadline);
            assert!(state.begin_prepare_with(|| before));
            let response = json!({"ok":true,"result":{"revision":"1"}});
            match ordering {
                "expired_preparing" => {
                    assert!(state.take_reply_or_expire_with(|| deadline).is_none());
                    assert!(pending.lease.is_expired());
                    // Even a supplied predeadline timestamp cannot revive an
                    // authority already expired by the socket side.
                    assert!(pending.lease.try_commit_with(|| before).is_err());
                }
                "at_deadline" => {
                    assert!(pending.lease.try_commit_with(|| deadline).is_err());
                }
                "rejection_after_expiry" => {
                    assert!(state.take_reply_or_expire_with(|| deadline).is_none());
                    assert!(!pending.lease.respond(response));
                    assert!(receiver.try_recv().is_err());
                    assert!(state.take_reply_or_expire_with(|| deadline).is_none());
                }
                "commit_first" => {
                    let commit = pending.lease.try_commit_with(|| before).unwrap();
                    assert!(state.take_reply_or_expire_with(|| deadline).is_none());
                    commit.complete(response.clone());
                    assert_eq!(state.take_reply_or_expire_with(|| deadline), Some(response));
                    assert!(state.take_reply_or_expire_with(|| deadline).is_none());
                }
                "reply_first" => {
                    let commit = pending.lease.try_commit_with(|| before).unwrap();
                    commit.complete(response.clone());
                    // Completion stored just before timeout wins its reply.
                    assert_eq!(state.take_reply_or_expire_with(|| deadline), Some(response));
                    assert!(state.take_reply_or_expire_with(|| deadline).is_none());
                }
                "reply_lost" => {
                    let commit = pending.lease.try_commit_with(|| before).unwrap();
                    drop(receiver);
                    commit.complete(response.clone());
                    assert_eq!(state.take_reply_or_expire_with(|| deadline), Some(response));
                }
                _ => unreachable!(),
            }
        }

        let (pending, state, receiver) = new_pending(json!({}), deadline);
        assert!(state.begin_prepare_with(|| before));
        let rejected =
            json!({"ok":false,"error":{"code":"drafts_pending","message":"Apply draft"}});
        assert!(pending.lease.respond(rejected.clone()));
        assert!(receiver.try_recv().is_ok());
        assert_eq!(state.take_reply_or_expire_with(|| deadline), Some(rejected));

        let (pending, state, _) = new_pending(json!({}), Instant::now() - Duration::from_secs(1));
        assert!(state.begin_prepare_with(|| Instant::now() - Duration::from_secs(2)));
        assert!(!pending
            .lease
            .run_immediate(|| panic!("expired callback must not execute")));

        let (pending, state, _) = new_pending(json!({}), deadline);
        assert!(state.begin_prepare_with(|| before));
        // Legacy immediate callbacks also execute without holding the phase
        // lock; timeout cannot revoke their already admitted mutation.
        let mut mutations = 0;
        assert!(pending.lease.run_immediate(|| {
            assert!(state.take_reply_or_expire_with(|| deadline).is_none());
            mutations += 1;
            json!({"ok":true,"result":{}})
        }));
        assert_eq!(mutations, 1);
        assert!(state.take_reply_or_expire_with(|| deadline).is_some());
    }

    // Boundary risk: a stalled worker must neither hold the socket/phase lock
    // nor lose its publication acknowledgement when the client times out.
    #[test]
    fn blocked_publication_allows_timeout_and_late_completion_without_a_ui_lock() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Barrier,
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        let (pending, state, receiver) = new_pending(json!({}), deadline);
        assert!(state.begin_prepare());
        let commit = pending.lease.try_commit().unwrap();
        let barrier = Arc::new(Barrier::new(2));
        let worker_barrier = barrier.clone();
        let publications = Arc::new(AtomicUsize::new(0));
        let worker_publications = publications.clone();
        let worker = std::thread::spawn(move || {
            worker_barrier.wait();
            worker_publications.fetch_add(1, Ordering::SeqCst);
            commit.complete(json!({"ok":true,"result":{"asset_revision":"1"}}));
        });
        let (done, completed) = mpsc::sync_channel(1);
        let probe_state = state.clone();
        let probe = std::thread::spawn(move || {
            let response = probe_state.take_reply_or_expire_with(|| deadline);
            let _ = done.send(response);
        });
        // A guard against a lock accidentally retained during worker I/O. Always
        // release the worker before asserting, so a regression cannot deadlock
        // the test's cleanup. This timeout is not a latency benchmark.
        let observed = completed.recv_timeout(Duration::from_secs(2));
        drop(receiver);
        barrier.wait();
        worker.join().unwrap();
        probe.join().unwrap();
        assert_eq!(observed.unwrap(), None);
        assert_eq!(publications.load(Ordering::SeqCst), 1);
        assert_eq!(
            state.take_reply_or_expire_with(|| deadline).unwrap()["result"]["asset_revision"],
            "1"
        );
        assert!(state.take_reply_or_expire_with(|| deadline).is_none());
    }
}
