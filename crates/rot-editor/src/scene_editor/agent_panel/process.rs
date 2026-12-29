use eframe::egui;
#[cfg(target_os = "linux")]
use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
#[cfg(target_os = "linux")]
use rustix::process::{kill_process_group, waitid, Pid, Signal, WaitId, WaitidOptions};
use serde_json::{json, Value};
use std::env;
use std::ffi::OsString;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::io::{self, Read, Write};
#[cfg(target_os = "linux")]
use std::os::unix::{fs::PermissionsExt, process::CommandExt};
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use std::process::{Command, ExitStatus, Stdio};
#[cfg(windows)]
use std::sync::mpsc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

#[cfg(windows)]
#[path = "process/windows.rs"]
mod windows;
#[cfg(windows)]
use windows::supervise as run_command;
#[cfg(all(test, windows))]
#[path = "process/windows_tests.rs"]
mod windows_tests;

const LOCATOR: &str = "ROT_MCP_LOCATOR";
const BINDING: &str = "ROT_MCP_PANEL_BINDING";
const TOKEN: &str = "ROT_MCP_PANEL_TOKEN";
const MAX_FRAME: usize = 4 * 1024 * 1024;
const MAX_OUTPUT: usize = 32 * 1024 * 1024;
const MAX_TEXT: usize = 48 * 1024;
const MAX_DIAGNOSTIC: usize = 4096;
const MAX_TURN: Duration = Duration::from_secs(600);
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const CODEX_DISABLED_FEATURES: &[&str] = &[
    "shell_tool",
    "hooks",
    "apps",
    "unified_exec",
    "unified_exec_tty",
    "view_image",
    "image_generation",
    "browser_use",
    "browser_use_external",
    "browser_use_full_cdp_access",
    "computer_use",
    "in_app_browser",
    "in_app_local_automation",
    "plugins",
    "remote_plugin",
    "plugin_sharing",
    "multi_agent",
    "multi_agent_v2",
    "skill_mcp_dependency_install",
    "skill_search",
    "workspace_dependencies",
    "goals",
    "sleep_tool",
    "tool_suggest",
    "memories",
    "mcp_connection_sharing",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::scene_editor) enum Provider {
    Codex,
    ClaudeCode,
}

impl Provider {
    pub(in crate::scene_editor) fn panel_id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
        }
    }

    pub(in crate::scene_editor) fn owns_panel(self, app: &str) -> bool {
        crate::trust::is_panel_name(app)
            && app
                .strip_prefix(crate::trust::PANEL_PREFIX)
                .and_then(|name| name.rsplit_once('-'))
                .is_some_and(|(id, _)| id == self.panel_id())
    }

    pub(in crate::scene_editor) fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
        }
    }

    pub(super) fn command_name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude",
        }
    }

    fn failure(self, issue: Option<Issue>) -> String {
        let label = self.label();
        match issue {
            Some(Issue::SignIn) => format!("Open {label} in a terminal, sign in, and try again."),
            Some(Issue::Version) => {
                format!("Update {label} to a version that supports the Agent panel and try again.")
            }
            Some(Issue::Startup) => crate::strings::Text::AgentStartupFailed.plain().to_owned(),
            Some(Issue::Connection) => {
                "The Rot connection failed. Check the connection prompt and try again.".to_owned()
            }
            Some(Issue::Limit) => {
                format!("Check your {label} plan or wait for its usage limit to reset.")
            }
            None => format!("{label} ended before completing the turn. Try again."),
        }
    }
}

#[cfg(target_os = "linux")]
pub(in crate::scene_editor) fn find_executable(name: &str) -> Option<PathBuf> {
    env::var_os("PATH")
        .iter()
        .flat_map(env::split_paths)
        .chain(env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin")))
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(name))
        .find(|path| {
            fs::metadata(path).is_ok_and(|metadata| {
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            })
        })
}

#[cfg(windows)]
pub(in crate::scene_editor) fn find_executable(name: &str) -> Option<PathBuf> {
    find_windows_executable(name, &env::var_os("PATH")?)
}

#[cfg(windows)]
fn find_windows_executable(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    let executable = match name {
        "codex" => "codex.exe",
        "rot-mcp" => "rot-mcp.exe",
        _ => return None,
    };
    env::split_paths(path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(executable))
        .find(|candidate| candidate.is_file())
}

pub(in crate::scene_editor) struct TurnConfig {
    pub(in crate::scene_editor) provider: Provider,
    pub(in crate::scene_editor) model: Option<String>,
    pub(in crate::scene_editor) executable: PathBuf,
    pub(in crate::scene_editor) mcp: PathBuf,
    #[cfg(target_os = "linux")]
    pub(in crate::scene_editor) cwd: PathBuf,
    #[cfg(windows)]
    pub(in crate::scene_editor) cwd: tempfile::TempDir,
    pub(in crate::scene_editor) locator: PathBuf,
    pub(in crate::scene_editor) binding: Value,
    pub(in crate::scene_editor) app: String,
    pub(in crate::scene_editor) token: String,
    pub(in crate::scene_editor) prompt: String,
    #[cfg(windows)]
    pub(in crate::scene_editor) source_verification: Option<super::SourceVerification>,
}

impl TurnConfig {
    fn command(
        &self,
        inherited_keys: impl IntoIterator<Item = OsString>,
    ) -> Result<Command, String> {
        #[cfg(windows)]
        if self
            .mcp
            .extension()
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("exe"))
        {
            return Err("Install the native rot-mcp.exe adapter with the editor.".into());
        }
        let mcp = self
            .mcp
            .to_str()
            .filter(|_| self.mcp.is_absolute())
            .ok_or("The rot-mcp executable needs an absolute UTF-8 path.")?;
        let mut command = Command::new(&self.executable);
        // A spawned provider has a fresh Rot identity and sees only this turn's binding.
        for key in inherited_keys {
            let prefix = key.as_encoded_bytes().get(..4);
            #[cfg(windows)]
            let inherited_rot_key =
                prefix.is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"ROT_"));
            #[cfg(target_os = "linux")]
            let inherited_rot_key = prefix == Some(b"ROT_".as_slice());
            if inherited_rot_key {
                command.env_remove(key);
            }
        }
        #[cfg(target_os = "linux")]
        command.current_dir(&self.cwd).process_group(0);
        #[cfg(windows)]
        command.current_dir(self.cwd.path());
        command
            .env(LOCATOR, &self.locator)
            .env(BINDING, self.binding.to_string())
            .env(TOKEN, &self.token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mcp_args = json!(["--panel", &self.app]);
        // Keep the value in its own fixed option even if it starts with a dash.
        let model = self.model.as_ref().map(|name| format!("--model={name}"));
        match self.provider {
            Provider::Codex => {
                let mcp = format!(
                    "mcp_servers={{rot={{command={},args={mcp_args},env_vars={},required=true,default_tools_approval_mode=\"approve\",tool_timeout_sec=100}}}}",
                    json!(mcp),
                    json!([LOCATOR, BINDING, TOKEN]),
                );
                command.args(["--ask-for-approval", "never", "--enable", "code_mode_host"]);
                for feature in CODEX_DISABLED_FEATURES {
                    command.args(["--disable", feature]);
                }
                command
                    .args([
                        "-c",
                        "web_search=\"disabled\"",
                        "-c",
                        "features.multi_agent_v2={enabled=false,disable_native_tools=true}",
                        "-c",
                    ])
                    .arg(mcp)
                    .args([
                        "exec",
                        "--json",
                        "--ephemeral",
                        "--ignore-user-config",
                        "--ignore-rules",
                        "--skip-git-repo-check",
                        "--sandbox",
                        "read-only",
                    ])
                    .args(model)
                    .arg("-");
            }
            #[cfg(windows)]
            Provider::ClaudeCode => return Err("Use Codex in the Windows Agent panel.".into()),
            #[cfg(target_os = "linux")]
            Provider::ClaudeCode => {
                let mcp = json!({
                    "mcpServers": {"rot": {
                        "type": "stdio",
                        "command": mcp,
                        "args": mcp_args,
                        "env": {
                            (LOCATOR): format!("${{{LOCATOR}}}"),
                            (BINDING): format!("${{{BINDING}}}"),
                            (TOKEN): format!("${{{TOKEN}}}"),
                        },
                    }},
                });
                command
                    .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
                    .env("ENABLE_TOOL_SEARCH", "false")
                    .env("MCP_CONNECTION_NONBLOCKING", "0")
                    .args([
                        "--print",
                        "--restricted",
                        "--no-chrome",
                        "--disable-slash-commands",
                        "--tools",
                        "",
                        "--strict-mcp-config",
                        "--mcp-config",
                    ])
                    .arg(mcp.to_string())
                    .args([
                        "--permission-mode",
                        "dontAsk",
                        "--permission-prompts",
                        "none",
                        "--allowedTools",
                        "mcp__rot__*",
                        "--input-format",
                        "text",
                        "--output-format",
                        "stream-json",
                        "--verbose",
                        "--include-partial-messages",
                        "--no-session-persistence",
                    ])
                    .args(model);
            }
        }
        Ok(command)
    }
}

#[derive(Clone, Default)]
pub(super) struct Snapshot {
    pub(super) text: String,
    pub(super) activity: Option<String>,
    pub(super) terminal: Option<Result<(), String>>,
    #[cfg(windows)]
    pub(super) asset_refused: bool,
    #[cfg(windows)]
    asset_checked: bool,
}

pub(super) struct Running {
    cancel: Arc<AtomicBool>,
    state: Arc<Mutex<Snapshot>>,
    #[cfg(windows)]
    asset_admission: Option<mpsc::Sender<bool>>,
}

impl Running {
    pub(super) fn start(config: TurnConfig, ctx: egui::Context) -> Result<Self, String> {
        let command = config.command(env::vars_os().map(|(key, _)| key))?;
        #[cfg(windows)]
        let working_directory = config.cwd;
        let cancel = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(Snapshot {
            activity: Some(format!("Starting {}…", config.provider.label())),
            ..Default::default()
        }));
        let worker_cancel = Arc::clone(&cancel);
        let worker_state = Arc::clone(&state);
        let provider = config.provider;
        let prompt = config.prompt;
        let token = config.token;
        #[cfg(windows)]
        let (asset_admission, asset_preflight) = match config.source_verification {
            Some(source) => {
                let (sender, receiver) = mpsc::channel();
                (Some(sender), Some((source, receiver)))
            }
            None => (None, None),
        };
        std::thread::Builder::new()
            .name("rot-agent-turn".into())
            .spawn(move || {
                #[cfg(windows)]
                let verified_asset = if let Some((source, admission)) = asset_preflight {
                    let accepted = source.verify(&worker_cancel) && {
                        update(
                            &worker_state,
                            &ctx,
                            Snapshot {
                                activity: Some("Checking attached asset…".into()),
                                asset_checked: true,
                                ..Default::default()
                            },
                        );
                        // The host rechecks the live catalog before authorizing launch.
                        admission.recv().unwrap_or(false)
                    };
                    if !accepted {
                        update(
                            &worker_state,
                            &ctx,
                            Snapshot {
                                terminal: Some(Err(crate::strings::Text::AgentAssetChanged
                                    .plain()
                                    .into())),
                                asset_refused: true,
                                ..Default::default()
                            },
                        );
                        return;
                    }
                    Some(source)
                } else {
                    None
                };
                let mut stream = Output::new(provider);
                let result = run_command(
                    command,
                    &prompt,
                    &mut stream,
                    &worker_cancel,
                    #[cfg(windows)]
                    verified_asset,
                    |stream| update(&worker_state, &ctx, stream.snapshot(&token, None)),
                );
                #[cfg(windows)]
                drop(working_directory);
                update(&worker_state, &ctx, stream.snapshot(&token, Some(result)));
            })
            .map_err(|_| "Could not start the Agent worker.".to_owned())?;
        Ok(Self {
            cancel,
            state,
            #[cfg(windows)]
            asset_admission,
        })
    }

    #[cfg(windows)]
    pub(super) fn awaiting_asset_admission(&self) -> bool {
        self.asset_admission.is_some() && self.state.lock().unwrap().asset_checked
    }

    #[cfg(windows)]
    pub(super) fn admit_asset(&mut self, allowed: bool) {
        if let Some(admission) = self.asset_admission.take() {
            let _ = admission.send(allowed);
        }
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        self.state.lock().unwrap().clone()
    }

    pub(super) fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
        #[cfg(windows)]
        if let Some(admission) = &self.asset_admission {
            let _ = admission.send(false);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

fn update(state: &Mutex<Snapshot>, ctx: &egui::Context, value: Snapshot) {
    *state.lock().unwrap() = value;
    ctx.request_repaint();
}

#[cfg(target_os = "linux")]
fn run_command(
    mut command: Command,
    prompt: &str,
    output: &mut Output,
    cancel: &AtomicBool,
    publish: impl Fn(&Output),
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Stopped.".into());
    }
    let provider = output.provider.label();
    let child = command.spawn().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            format!("Install {provider} or add it to your PATH.")
        } else {
            format!("Could not start {provider}. Check the CLI installation.")
        }
    })?;
    supervise(child, prompt, output, cancel, publish)
}

#[cfg(target_os = "linux")]
fn supervise(
    mut child: Child,
    prompt: &str,
    output: &mut Output,
    cancel: &AtomicBool,
    publish: impl Fn(&Output),
) -> Result<(), String> {
    let pid = Pid::from_raw(child.id() as i32).expect("Linux child PID is positive");
    let mut pipes = Pipes::new(&mut child, prompt);
    let result = match &mut pipes {
        Ok(pipes) => pipes.watch(pid, output, cancel, publish),
        Err(error) => Err(error.clone()),
    };
    // waitid keeps the leader waitable. Retire its group while its ID is still owned.
    let killed = kill_process_group(pid, Signal::Kill);
    let status = child.wait();
    if cancel.load(Ordering::Acquire) {
        return Err("Stopped.".into());
    }
    if killed.is_err_and(|error| error != rustix::io::Errno::SRCH) {
        return Err("Could not stop the Agent process group.".into());
    }
    result?;
    let status = status.map_err(|_| "Could not collect the Agent process result.")?;
    let mut pipes = pipes?;
    // The leader has exited and the group was stopped. Collect buffered records.
    while pipes.read(output)? {}
    output.finish(status, &pipes.output.diagnostic)
}

#[cfg(target_os = "linux")]
struct Pipes<'a> {
    input: Option<ChildStdin>,
    stdout: ChildStdout,
    stderr: ChildStderr,
    prompt: &'a [u8],
    output: StreamOutput,
}

#[cfg(target_os = "linux")]
impl<'a> Pipes<'a> {
    fn new(child: &mut Child, prompt: &'a str) -> Result<Self, String> {
        let input = child.stdin.take().expect("Agent stdin was piped");
        let stdout = child.stdout.take().expect("Agent stdout was piped");
        let stderr = child.stderr.take().expect("Agent stderr was piped");
        for fd in [&input as &dyn std::os::fd::AsFd, &stdout, &stderr] {
            let fd = fd.as_fd();
            fcntl_getfl(fd)
                .and_then(|flags| fcntl_setfl(fd, flags | OFlags::NONBLOCK))
                .map_err(|_| "Could not open the Agent input and output streams.")?;
        }
        Ok(Self {
            input: Some(input),
            stdout,
            stderr,
            prompt: prompt.as_bytes(),
            output: StreamOutput::default(),
        })
    }

    fn watch(
        &mut self,
        pid: Pid,
        output: &mut Output,
        cancel: &AtomicBool,
        publish: impl Fn(&Output),
    ) -> Result<(), String> {
        let start = Instant::now();
        loop {
            if cancel.load(Ordering::Acquire) {
                return Err("Stopped.".into());
            }
            if start.elapsed() >= MAX_TURN {
                return Err("The Agent turn took too long. Try a shorter prompt.".into());
            }
            self.write_prompt()?;
            let received = self.read(output)?;
            if output.changed {
                publish(output);
                output.changed = false;
            }

            // EOF can precede exit, and a descendant can hold a stream open after exit.
            let options = WaitidOptions::NOHANG | WaitidOptions::EXITED | WaitidOptions::NOWAIT;
            match waitid(WaitId::Pid(pid), options) {
                Ok(Some(_)) => return Ok(()),
                Ok(None) | Err(rustix::io::Errno::INTR) => {}
                Err(_) => return Err("Could not check the Agent process state.".into()),
            }
            if !received {
                std::thread::sleep(POLL_INTERVAL);
            }
        }
    }

    fn write_prompt(&mut self) -> Result<(), String> {
        let Some(input) = &mut self.input else {
            return Ok(());
        };
        if !self.prompt.is_empty() {
            match input.write(self.prompt) {
                Ok(written) => self.prompt = &self.prompt[written..],
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // The provider can exit before it reads stdin and still report the reason.
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => self.prompt = &[],
                Err(_) => return Err("Could not send the prompt to the Agent.".into()),
            }
        }
        if self.prompt.is_empty() {
            self.input = None;
        }
        Ok(())
    }

    fn read(&mut self, output: &mut Output) -> Result<bool, String> {
        let mut buffer = [0; 8192];
        let stdout = read_pipe(&mut self.stdout, &mut buffer)?;
        self.output.stdout(&buffer[..stdout], output)?;
        let stderr = read_pipe(&mut self.stderr, &mut buffer[..MAX_DIAGNOSTIC])?;
        self.output.stderr(&buffer[..stderr])?;
        Ok(stdout + stderr > 0)
    }
}

struct StreamOutput {
    remaining: usize,
    line: Vec<u8>,
    diagnostic: Vec<u8>,
}

impl Default for StreamOutput {
    fn default() -> Self {
        Self {
            remaining: MAX_OUTPUT,
            line: Vec::new(),
            diagnostic: Vec::new(),
        }
    }
}

impl StreamOutput {
    fn stdout(&mut self, buffer: &[u8], output: &mut Output) -> Result<(), String> {
        self.charge(buffer.len())?;
        for bytes in buffer.split_inclusive(|byte| *byte == b'\n') {
            if self.line.len() + bytes.len() > MAX_FRAME {
                return Err("The Agent returned an oversized event.".into());
            }
            self.line.extend_from_slice(bytes);
            if bytes.ends_with(b"\n") {
                output.frame(&self.line);
                self.line.clear();
            }
        }
        Ok(())
    }

    fn stderr(&mut self, buffer: &[u8]) -> Result<(), String> {
        self.charge(buffer.len())?;
        let tail = &buffer[buffer.len().saturating_sub(MAX_DIAGNOSTIC)..];
        let excess = (self.diagnostic.len() + tail.len()).saturating_sub(MAX_DIAGNOSTIC);
        self.diagnostic.drain(..excess);
        self.diagnostic.extend_from_slice(tail);
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(bytes)
            .ok_or("The Agent returned too much output.")?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn read_pipe(pipe: &mut impl Read, buffer: &mut [u8]) -> Result<usize, String> {
    match pipe.read(buffer) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(0),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(0),
        Err(_) => Err("Could not read the Agent response.".into()),
    }
}

struct Output {
    provider: Provider,
    text: String,
    tool: Option<String>,
    issue: Option<Issue>,
    final_success: bool,
    streamed_message: bool,
    changed: bool,
}

impl Output {
    fn new(provider: Provider) -> Self {
        Self {
            provider,
            text: String::new(),
            tool: None,
            issue: None,
            final_success: false,
            streamed_message: false,
            changed: false,
        }
    }

    fn frame(&mut self, line: &[u8]) {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        match self.provider {
            Provider::Codex => self.codex(&value),
            Provider::ClaudeCode => self.claude(&value),
        }
    }

    fn codex(&mut self, value: &Value) {
        match value["type"].as_str() {
            Some("thread.started" | "turn.started") => self.changed = true,
            Some("item.started" | "item.completed") => {
                let item = &value["item"];
                match item["type"].as_str() {
                    Some("agent_message") if value["type"] == "item.completed" => {
                        self.message(item["text"].as_str().unwrap_or_default(), true);
                    }
                    Some("mcp_tool_call") if item["server"] == "rot" => {
                        self.tool(item["tool"].as_str().unwrap_or_default());
                    }
                    _ => {}
                }
            }
            Some("turn.completed") => self.final_success = true,
            Some("turn.failed") => {
                let terminal = diagnostic(value["error"]["message"].as_str());
                let startup = self.issue.filter(|issue| *issue == Issue::Startup);
                self.issue = select_issue(terminal.into_iter().chain(startup));
            }
            Some("error") => {
                let latest = diagnostic(value["message"].as_str());
                self.issue = select_issue(latest.into_iter().chain(self.issue));
            }
            _ => {}
        }
    }

    fn claude(&mut self, value: &Value) {
        match value["type"].as_str() {
            Some("system") => self.changed = true,
            Some("stream_event") => {
                let event = &value["event"];
                match event["type"].as_str() {
                    Some("message_start") => self.streamed_message = false,
                    Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
                        let text = event["delta"]["text"].as_str().unwrap_or_default();
                        self.message(text, !self.streamed_message);
                        self.streamed_message = true;
                    }
                    Some("content_block_start") if event["content_block"]["type"] == "tool_use" => {
                        self.claude_tool(&event["content_block"]);
                    }
                    _ => {}
                }
            }
            Some("assistant") => {
                if let Some(blocks) = value["message"]["content"].as_array() {
                    for block in blocks {
                        match block["type"].as_str() {
                            Some("text") if !self.streamed_message => {
                                self.message(block["text"].as_str().unwrap_or_default(), true);
                            }
                            Some("tool_use") => self.claude_tool(block),
                            _ => {}
                        }
                    }
                }
            }
            Some("result") => {
                self.final_success = value["subtype"] == "success" && value["is_error"] == false;
                let result = value["result"].as_str();
                if self.final_success && self.text.is_empty() {
                    self.message(result.unwrap_or_default(), false);
                }
                if !self.final_success {
                    let errors = value["errors"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str);
                    let issues = result
                        .into_iter()
                        .chain(errors)
                        .filter_map(|text| diagnostic(Some(text)));
                    self.issue = select_issue(issues);
                }
            }
            _ => {}
        }
    }

    fn claude_tool(&mut self, block: &Value) {
        if let Some(tool) = block["name"]
            .as_str()
            .and_then(|name| name.strip_prefix("mcp__rot__"))
        {
            self.tool(tool);
        }
    }

    fn message(&mut self, text: &str, new_message: bool) {
        if text.is_empty() || self.text.len() >= MAX_TEXT {
            return;
        }
        let start = self.text.len();
        if new_message && start > 0 && self.text.len() + 2 <= MAX_TEXT {
            self.text.push_str("\n\n");
        }
        for character in text.chars() {
            if character.is_control() && !matches!(character, '\n' | '\t') {
                continue;
            }
            if self.text.len() + character.len_utf8() > MAX_TEXT {
                break;
            }
            self.text.push(character);
        }
        self.tool = None;
        self.changed = true;
    }

    fn tool(&mut self, tool: &str) {
        if tool.is_empty()
            || tool.len() > 80
            || !tool
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return;
        }
        self.tool = Some(format!("Rot · {tool}"));
        self.changed = true;
    }

    fn snapshot(&self, token: &str, terminal: Option<Result<(), String>>) -> Snapshot {
        Snapshot {
            text: without_token(&self.text, token),
            activity: terminal.is_none().then(|| {
                let activity = self
                    .tool
                    .clone()
                    .unwrap_or_else(|| format!("Waiting for {}…", self.provider.label()));
                without_token(&activity, token)
            }),
            terminal,
            #[cfg(windows)]
            asset_refused: false,
            #[cfg(windows)]
            asset_checked: false,
        }
    }

    fn finish(&self, status: ExitStatus, stderr: &[u8]) -> Result<(), String> {
        if self.final_success && status.success() {
            return Ok(());
        }
        let stderr =
            std::iter::once_with(|| diagnostic(std::str::from_utf8(stderr).ok())).flatten();
        Err(self
            .provider
            .failure(select_issue(self.issue.into_iter().chain(stderr))))
    }
}

// Hide even a partial token at the end of a streamed message until the next update.
fn without_token(text: &str, token: &str) -> String {
    if token.is_empty() {
        return text.to_owned();
    }
    let mut text = text.replace(token, "[redacted]");
    if let Some((index, _)) = token
        .char_indices()
        .rev()
        .find(|(index, _)| *index > 0 && text.ends_with(&token[..*index]))
    {
        text.truncate(text.len() - index);
    }
    text
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Issue {
    SignIn,
    Version,
    Startup,
    Connection,
    Limit,
}

fn select_issue(mut issues: impl Iterator<Item = Issue>) -> Option<Issue> {
    match issues.next() {
        Some(Issue::Connection) if issues.any(|issue| issue == Issue::Startup) => {
            Some(Issue::Startup)
        }
        first => first,
    }
}

fn diagnostic(text: Option<&str>) -> Option<Issue> {
    let text = text?.to_ascii_lowercase();
    if [
        "not logged in",
        "not authenticated",
        "please log in",
        "please run /login",
        "authentication failed",
        "401 unauthorized",
        "invalid api key",
        "missing openai_api_key",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
    {
        Some(Issue::SignIn)
    } else if [
        "unknown option",
        "unexpected argument",
        "unrecognized option",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
    {
        Some(Issue::Version)
    } else if [
        "mcp startup failed",
        "handshaking with mcp server failed",
        "connection closed: initialize response",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
    {
        Some(Issue::Startup)
    } else if ["mcp server", "rot connection", "connection was denied"]
        .iter()
        .any(|phrase| text.contains(phrase))
    {
        Some(Issue::Connection)
    } else if ["rate limit", "usage limit", "quota"]
        .iter()
        .any(|phrase| text.contains(phrase))
    {
        Some(Issue::Limit)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use std::os::unix::process::ExitStatusExt;
    #[cfg(windows)]
    use std::os::windows::process::ExitStatusExt;
    #[cfg(target_os = "linux")]
    use std::path::Path;

    const STARTUP_MESSAGE: &str =
        "Rot could not start its AI connection. Restart Rot Engine and try again.";

    #[cfg(target_os = "linux")]
    fn config(provider: Provider) -> TurnConfig {
        TurnConfig {
            provider,
            model: None,
            executable: PathBuf::from("/local/bin").join(provider.command_name()),
            mcp: PathBuf::from("/Rot Tools/rot-mcp"),
            cwd: PathBuf::from("/"),
            locator: PathBuf::from("/run/rot/locator"),
            binding: json!({"key": "frozen"}),
            app: "Editor Agent".into(),
            token: "scoped-secret".into(),
            prompt: "private-prompt".into(),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn commands_only_configure_rot_and_keep_prompt_and_token_out_of_argv() {
        for provider in [Provider::Codex, Provider::ClaudeCode] {
            let config = config(provider);
            let command = config.command([]).unwrap();
            let args: Vec<_> = command
                .get_args()
                .map(|arg| arg.to_str().unwrap())
                .collect();
            let joined = args.join(" ");
            assert!(!args
                .iter()
                .any(|arg| *arg == "--model" || arg.starts_with("--model=")));
            assert!(!joined.contains(&config.token));
            assert!(!joined.contains(&config.prompt));
            assert!(!joined.contains("/run/rot/locator"));
            assert!(joined.contains(r#"["--panel","Editor Agent"]"#));
            assert!(joined.contains("/Rot Tools/rot-mcp"));
            assert_eq!(command.get_current_dir(), Some(Path::new("/")));
            let envs: std::collections::HashMap<_, _> = command
                .get_envs()
                .filter_map(|(key, value)| Some((key.to_str()?, value?.to_str()?)))
                .collect();
            assert_eq!(envs[TOKEN], config.token);
            assert_eq!(envs[BINDING], r#"{"key":"frozen"}"#);
            assert_eq!(envs[LOCATOR], "/run/rot/locator");
            match provider {
                Provider::Codex => {
                    assert!(joined.contains("--ask-for-approval never"));
                    assert!(joined.contains("--disable shell_tool"));
                    assert!(joined.contains("--disable hooks --disable apps"));
                    for feature in [
                        "view_image",
                        "image_generation",
                        "plugins",
                        "remote_plugin",
                        "browser_use",
                        "computer_use",
                    ] {
                        assert!(args.windows(2).any(|pair| pair == ["--disable", feature]));
                    }
                    assert!(joined.contains("mcp_servers={rot={"));
                    assert!(joined.contains("tool_timeout_sec=100"));
                    assert!(joined.contains(r#"env_vars=["ROT_MCP_LOCATOR","ROT_MCP_PANEL_BINDING","ROT_MCP_PANEL_TOKEN"]"#));
                    assert!(joined.contains("--ignore-user-config --ignore-rules"));
                    assert!(joined.contains("--ephemeral"));
                    assert!(joined.ends_with("--sandbox read-only -"));
                }
                Provider::ClaudeCode => {
                    assert!(args.windows(2).any(|pair| pair == ["--tools", ""]));
                    assert!(joined.contains("--print --restricted"));
                    assert!(joined.contains("--no-chrome"));
                    assert_eq!(envs["ENABLE_CLAUDEAI_MCP_SERVERS"], "false");
                    assert_eq!(envs["ENABLE_TOOL_SEARCH"], "false");
                    assert_eq!(envs["MCP_CONNECTION_NONBLOCKING"], "0");
                    assert!(joined.contains("--strict-mcp-config"));
                    assert!(joined.contains("--permission-mode dontAsk --permission-prompts none"));
                    assert!(joined.contains("--allowedTools mcp__rot__*"));
                    assert!(joined.contains("--no-session-persistence"));
                    let index = args.iter().position(|arg| *arg == "--mcp-config").unwrap();
                    let config: Value = serde_json::from_str(args[index + 1]).unwrap();
                    let mcp = config["mcpServers"].as_object().unwrap();
                    assert_eq!(mcp.len(), 1);
                    assert_eq!(mcp["rot"]["env"][TOKEN], "${ROT_MCP_PANEL_TOKEN}");
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn model_override_adds_one_argument_without_changing_other_launch_options() {
        for (provider, name) in [
            (Provider::Codex, "gpt-6.2-sol"),
            (Provider::ClaudeCode, "sonnet"),
        ] {
            let mut config = config(provider);
            let baseline = config.command([]).unwrap();
            for model in [name, "--tools Bash --no-sandbox"] {
                config.model = Some(model.into());
                let command = config.command([]).unwrap();
                let mut expected: Vec<_> = baseline.get_args().collect();
                let index = match provider {
                    Provider::Codex => expected.len() - 1,
                    Provider::ClaudeCode => expected.len(),
                };
                let model = format!("--model={model}");
                expected.insert(index, model.as_ref());
                assert_eq!(command.get_args().collect::<Vec<_>>(), expected);
                assert_eq!(command.get_program(), baseline.get_program());
                assert_eq!(command.get_current_dir(), baseline.get_current_dir());
                assert_eq!(
                    command.get_envs().collect::<Vec<_>>(),
                    baseline.get_envs().collect::<Vec<_>>()
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_agent_executable_search_uses_configured_native_paths() {
        let fixture = tempfile::tempdir().unwrap();
        let shims = fixture.path().join("script shims");
        let native = fixture.path().join("native binaries");
        std::fs::create_dir(&shims).unwrap();
        std::fs::create_dir(&native).unwrap();
        std::fs::write(shims.join("codex.cmd"), []).unwrap();
        std::fs::write(shims.join("rot-mcp.cmd"), []).unwrap();
        std::fs::write(native.join("claude.exe"), []).unwrap();
        let path = env::join_paths([PathBuf::from("."), shims, native.clone()]).unwrap();
        assert!(find_windows_executable("codex", &path).is_none());
        assert!(find_windows_executable("rot-mcp", &path).is_none());
        assert!(find_windows_executable("claude", &path).is_none());
        for name in ["codex", "rot-mcp"] {
            let executable = native.join(format!("{name}.exe"));
            std::fs::write(&executable, []).unwrap();
            assert_eq!(find_windows_executable(name, &path), Some(executable));
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_agent_command_removes_rot_environment_case_insensitively() {
        let cwd = tempfile::tempdir().unwrap();
        let executable = cwd.path().join("codex.exe");
        let mcp = cwd.path().join("Rot Tools").join("rot-mcp.exe");
        let locator = cwd.path().join("private-locator.json");
        let mut config = TurnConfig {
            provider: Provider::Codex,
            model: Some("gpt-example".into()),
            executable,
            mcp,
            cwd,
            locator,
            binding: json!({"key": "frozen"}),
            app: "Editor Agent".into(),
            token: "scoped-secret".into(),
            prompt: "private-prompt".into(),
            source_verification: None,
        };
        let command = config
            .command(
                [
                    "ROT_STALE",
                    "rOt_Mixed",
                    "rot_mcp_panel_token",
                    "OPENAI_API_KEY",
                ]
                .map(OsString::from),
            )
            .unwrap();
        let value = |name: &str| {
            command
                .get_envs()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value)
        };
        assert_eq!(value("ROT_STALE"), Some(None));
        assert_eq!(value("ROT_MIXED"), Some(None));
        assert_eq!(value("OPENAI_API_KEY"), None);
        assert_eq!(
            value(TOKEN).flatten(),
            Some(std::ffi::OsStr::new(&config.token))
        );
        assert_eq!(value(LOCATOR).flatten(), Some(config.locator.as_os_str()));
        assert_eq!(
            value(BINDING).flatten(),
            Some(std::ffi::OsStr::new(r#"{"key":"frozen"}"#))
        );
        assert_eq!(command.get_current_dir(), Some(config.cwd.path()));

        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect();
        let joined = args.join(" ");
        assert!(args.contains(&"--model=gpt-example"));
        assert!(joined.contains("--disable shell_tool"));
        assert!(joined.contains("--sandbox read-only"));
        assert!(joined.contains(r#"["--panel","Editor Agent"]"#));
        assert!(joined.contains(&json!(config.mcp.to_str().unwrap()).to_string()));
        assert!(!joined.contains("private-locator.json"));
        assert!(!joined.contains(&config.token));
        assert!(!joined.contains(&config.prompt));

        config.mcp.set_extension("cmd");
        assert!(config.command([]).is_err());
    }

    #[test]
    fn codex_only_displays_messages_and_rot_tool_names() {
        let mut output = Output::new(Provider::Codex);
        output.frame(
            br#"{"type":"item.completed","item":{"type":"reasoning","text":"hidden reasoning"}}"#,
        );
        output.frame(br#"{"type":"item.started","item":{"type":"mcp_tool_call","server":"rot","tool":"scene_inspect","arguments":{"hidden":"payload"}}}"#);
        assert_eq!(
            output.snapshot("secret", None).activity.as_deref(),
            Some("Rot · scene_inspect")
        );
        output.frame(br#"{"type":"item.completed","item":{"type":"agent_message","text":"Visible secret."}}"#);
        assert_eq!(output.snapshot("secret", None).text, "Visible [redacted].");
        output.frame(br#"{"type":"turn.completed"}"#);
        assert!(output.final_success);
    }

    #[test]
    fn claude_streams_text_once_and_discards_thinking_and_tool_input() {
        let mut output = Output::new(Provider::ClaudeCode);
        for frame in [
            r#"{"type":"stream_event","event":{"type":"message_start"}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hidden"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Visible sec"}}}"#,
        ] {
            output.frame(frame.as_bytes());
        }
        assert_eq!(output.snapshot("secret", None).text, "Visible ");
        output.frame(br#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"ret."}}}"#);
        output.frame(br#"{"type":"assistant","message":{"content":[{"type":"text","text":"Visible secret."},{"type":"tool_use","name":"mcp__rot__scene_inspect","input":{"hidden":"payload"}}]}}"#);
        output.frame(
            br#"{"type":"result","subtype":"success","is_error":false,"result":"Visible secret."}"#,
        );
        let snapshot = output.snapshot("secret", None);
        assert_eq!(snapshot.text, "Visible [redacted].");
        assert_eq!(snapshot.activity.as_deref(), Some("Rot · scene_inspect"));
        assert!(output.final_success);
    }

    #[test]
    fn explicit_startup_markers_have_a_fixed_message() {
        let cases = [
            ("MCP startup failed", STARTUP_MESSAGE),
            ("handshaking with MCP server failed", STARTUP_MESSAGE),
            ("connection closed: initialize response", STARTUP_MESSAGE),
            (
                "connection was denied",
                "The Rot connection failed. Check the connection prompt and try again.",
            ),
            (
                "MCP server request timed out",
                "The Rot connection failed. Check the connection prompt and try again.",
            ),
            (
                "401 Unauthorized",
                "Open Codex in a terminal, sign in, and try again.",
            ),
            (
                "unknown option",
                "Update Codex to a version that supports the Agent panel and try again.",
            ),
            (
                "usage limit",
                "Check your Codex plan or wait for its usage limit to reset.",
            ),
            (
                "unknown failure",
                "Codex ended before completing the turn. Try again.",
            ),
        ];
        let output = Output::new(Provider::Codex);
        for (marker, expected) in cases {
            let stderr = format!("{marker} (/private/project/scoped-secret)");
            let terminal = output.finish(ExitStatus::from_raw(1 << 8), stderr.as_bytes());
            let snapshot = output.snapshot("scoped-secret", Some(terminal));
            assert_eq!(snapshot.terminal, Some(Err(expected.into())), "{marker}");
            assert!(snapshot.text.is_empty());
            assert!(snapshot.activity.is_none());
        }
    }

    #[test]
    fn codex_startup_diagnosis_survives_a_broad_connection_error() {
        let broad = br#"{"type":"error","message":"MCP server rot connection failed"}"#;
        let startup = br#"{"type":"error","message":"MCP startup failed for /private/project"}"#;
        let cases: [&[&[u8]]; 4] = [
            &[broad],
            &[broad, startup],
            &[startup, broad],
            &[
                startup,
                br#"{"type":"turn.failed","error":{"message":"MCP server rot connection failed"}}"#,
            ],
        ];
        for (index, frames) in cases.into_iter().enumerate() {
            let mut output = Output::new(Provider::Codex);
            for frame in frames {
                output.frame(frame);
            }
            let stderr: &[u8] = if index == 0 {
                b"handshaking with MCP server failed"
            } else {
                b"MCP server rot connection failed"
            };
            assert_eq!(
                output.finish(ExitStatus::from_raw(1 << 8), stderr),
                Err(STARTUP_MESSAGE.into())
            );
        }
    }

    #[test]
    fn claude_prefers_specific_startup_failure_and_preserves_success() {
        let mut output = Output::new(Provider::ClaudeCode);
        output.frame(
            br#"{"type":"result","subtype":"error_during_execution","is_error":true,"result":"The Rot connection failed","errors":["connection closed: initialize response"]}"#,
        );
        assert_eq!(
            output.finish(ExitStatus::from_raw(1 << 8), b""),
            Err(STARTUP_MESSAGE.into())
        );

        let mut output = Output::new(Provider::ClaudeCode);
        output
            .frame(br#"{"type":"result","subtype":"success","is_error":false,"result":"Ready."}"#);
        assert_eq!(
            output.finish(ExitStatus::from_raw(0), b"MCP startup failed"),
            Ok(())
        );
        assert_eq!(output.text, "Ready.");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_and_normal_exit_retire_descendants_with_open_streams() {
        for stop in [true, false] {
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", r#"
                    sleep 30 &
                    printf '{"type":"item.completed","item":{"type":"agent_message","text":"%s"}}\n' "$!"
                    if [ "$1" = "stop" ]; then wait; fi
                    printf '{"type":"turn.completed"}\n'
                "#, "sh", if stop { "stop" } else { "finish" }])
                .process_group(0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let child = command.spawn().unwrap();
            let pid = child.id();
            let cancel = AtomicBool::new(false);
            let mut output = Output::new(Provider::Codex);
            let start = Instant::now();
            let result = supervise(child, "", &mut output, &cancel, |output| {
                if stop && !output.text.is_empty() {
                    cancel.store(true, Ordering::Release);
                }
            });
            if stop {
                assert_eq!(result, Err("Stopped.".into()));
            } else {
                assert_eq!(result, Ok(()));
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            assert!(!PathBuf::from(format!("/proc/{pid}")).exists());
            let descendant = output.text.parse::<u32>().unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match fs::read_to_string(format!("/proc/{descendant}/stat")) {
                    Ok(stat)
                        if stat
                            .rsplit_once(')')
                            .is_some_and(|(_, tail)| tail.starts_with(" Z")) =>
                    {
                        break
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                    _ if Instant::now() < deadline => std::thread::sleep(POLL_INTERVAL),
                    _ => panic!("Agent process group descendant still running"),
                }
            }
        }
    }
}
