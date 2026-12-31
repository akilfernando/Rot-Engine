//! The docked script debugger and project-local breakpoint settings.
use super::*;
use rot_behavior::debug::{
    resolve_watch, valid_watch, Breakpoint, Resume, StopId, StopSnapshot, ValueNode, WatchValue,
    MAX_WATCHES,
};
use serde::{Deserialize, Serialize};
#[cfg(any(unix, windows))]
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

#[path = "component_debugger_actions.rs"]
mod actions;
use actions::{ActionScript, Resaved, SavedAction};
#[path = "component_debugger_attach.rs"]
mod attached;

const STATE_FILE: &str = ".rot-editor-debugger.json";
const MAX_BREAKPOINTS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedPoint {
    source: String,
    line: u32,
    enabled: bool,
}

/// What `.rot-editor-debugger.json` keeps. A bare list of breakpoints, the
/// earlier form, still loads.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    #[serde(default)]
    breakpoints: Vec<SavedPoint>,
    #[serde(default)]
    watches: Vec<String>,
    /// Breakpoints on Visual Script actions; absent without any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    actions: Vec<SavedAction>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedFile {
    Points(Vec<SavedPoint>),
    Saved(Saved),
}

#[derive(Default)]
pub(super) struct Debugger {
    loaded: bool,
    points: Vec<SavedPoint>,
    watches: Vec<String>,
    actions: Vec<SavedAction>,
    /// The project's Visual Scripts by asset ID, while a breakpoint or the
    /// dialog needs them.
    scripts: BTreeMap<String, std::sync::Arc<ActionScript>>,
    resaved: Resaved,
    /// The Add Watch field, and the row being edited with its draft.
    watch_draft: String,
    watch_edit: Option<(usize, String)>,
    watch_error: Option<String>,
    script: String,
    line: String,
    error: Option<String>,
    stop: Option<StopId>,
    frame: usize,
    compiled_for: Option<(u64, Option<u64>)>,
    /// Attach to Running Game, and the game attached to.
    menu: crate::scene_editor::profiler::attach::Menu,
    game: Option<attached::Game>,
    /// Why no game is attached any more.
    game_note: Option<String>,
    /// Each breakpoint's file as the attached game names it, and its hash.
    built: BTreeMap<String, (String, String)>,
}

impl Debugger {
    /// The debugger of another scene of the same project: a game stays
    /// attached when the creator opens another scene.
    pub(super) fn after(prior: Option<&mut Self>) -> Self {
        let (menu, game, game_note) = prior.map_or_else(Default::default, |prior| {
            let menu = std::mem::take(&mut prior.menu);
            (menu, prior.game.take(), prior.game_note.take())
        });
        Self {
            menu,
            game,
            game_note,
            ..Default::default()
        }
    }

    fn load(root: &Path) -> Result<Saved, String> {
        let file = root.join(STATE_FILE);
        match file.symlink_metadata() {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Saved::default())
            }
            Err(error) => return Err(error.to_string()),
        }
        let bytes =
            rot_assets::read_regular_file(&file, 256 * 1024).map_err(|error| error.to_string())?;
        let saved = match serde_json::from_slice(&bytes).map_err(|error| error.to_string())? {
            SavedFile::Points(breakpoints) => Saved {
                breakpoints,
                ..Default::default()
            },
            SavedFile::Saved(saved) => saved,
        };
        if saved.breakpoints.len() + saved.actions.len() > MAX_BREAKPOINTS
            || saved
                .breakpoints
                .iter()
                .any(|point| point.source.is_empty() || point.line == 0)
            || saved.watches.len() > MAX_WATCHES
            || !saved.watches.iter().all(|path| valid_watch(path))
        {
            return Err(Text::DebuggerInvalidSettings.plain().into());
        }
        Ok(saved)
    }

    fn save(root: &Path, saved: &Saved) -> Result<(), String> {
        let mut temp = tempfile::NamedTempFile::new_in(root).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(&mut temp, saved).map_err(|error| error.to_string())?;
        temp.write_all(b"\n").map_err(|error| error.to_string())?;
        temp.persist(root.join(STATE_FILE))
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

impl ComponentWorkspace {
    pub(super) fn poll_debugger(&mut self) {
        if !self.debugger.loaded {
            self.debugger.loaded = true;
            match Debugger::load(project_directory(&self.path)) {
                Ok(saved) => {
                    self.debugger.points = saved.breakpoints;
                    self.debugger.watches = saved.watches;
                    self.debugger.actions = saved.actions;
                }
                Err(error) => self.console.push(
                    crate::console::Level::Warning,
                    Text::ScriptDebugger.plain(),
                    Text::DebuggerLoadError.plain().replace("{error}", &error),
                ),
            }
        }
        self.poll_debugged_game();
        self.sync_debugger_points();
        if self.runtime.take_debugger_open() {
            self.show_pane(Pane::ScriptDebugger, false);
            self.show_stopped_visual_script();
        }
    }

    fn edit_breakpoint(
        &mut self,
        source: &str,
        line: u32,
        enabled: Option<bool>,
    ) -> Result<bool, String> {
        let mut points = self.debugger.points.clone();
        let index = points
            .iter()
            .position(|point| point.source == source && point.line == line);
        match (index, enabled) {
            (Some(index), Some(enabled)) if points[index].enabled != enabled => {
                points[index].enabled = enabled;
            }
            (None, Some(enabled)) => {
                if points.len() + self.debugger.actions.len() >= MAX_BREAKPOINTS {
                    return Err(Text::DebuggerPointLimit.plain().into());
                }
                points.push(SavedPoint {
                    source: source.into(),
                    line,
                    enabled,
                });
            }
            (Some(index), None) => {
                points.remove(index);
            }
            _ => return Ok(false),
        }
        Debugger::save(
            project_directory(&self.path),
            &Saved {
                breakpoints: points.clone(),
                ..self.saved_debugger()
            },
        )?;
        self.debugger.points = points;
        self.debugger.compiled_for = None;
        self.sync_debugger_points();
        Ok(true)
    }

    /// Replace the watch list, saved with the project's editor settings.
    fn set_watches(&mut self, watches: Vec<String>) -> Result<bool, String> {
        if watches.len() > MAX_WATCHES {
            return Err(Text::DebuggerWatchLimit.plain().into());
        }
        if !watches.iter().all(|path| valid_watch(path)) {
            return Err(Text::DebuggerWatchInvalid.plain().into());
        }
        if watches
            .iter()
            .enumerate()
            .any(|(index, path)| watches[..index].contains(path))
        {
            return Err(Text::DebuggerWatchDuplicate.plain().into());
        }
        if watches == self.debugger.watches {
            return Ok(false);
        }
        Debugger::save(
            project_directory(&self.path),
            &Saved {
                watches: watches.clone(),
                ..self.saved_debugger()
            },
        )?;
        self.debugger.watches = watches;
        Ok(true)
    }

    fn add_watch(&mut self, path: &str) -> Result<bool, String> {
        let path = path.trim();
        if self.debugger.watches.iter().any(|watch| watch == path) {
            return Err(Text::DebuggerWatchDuplicate.plain().into());
        }
        let mut watches = self.debugger.watches.clone();
        watches.push(path.to_owned());
        self.set_watches(watches)
    }

    /// The watch values of one frame of a stop, as MCP reports them.
    #[cfg(any(unix, windows))]
    fn watch_report(&self, stop: Option<&StopSnapshot>, frame: usize) -> Value {
        json!(self
            .debugger
            .watches
            .iter()
            .map(|path| {
                let Some(stop) = stop else {
                    return json!({"path":path,"state":"not_stopped"});
                };
                match resolve_watch(stop, frame, path) {
                    WatchValue::Value(node) => json!({"path":path,"state":"value",
                        "node":node.to_string(),
                        "value":crate::behavior_ui::node_wire(&stop.nodes[node as usize])}),
                    WatchValue::NotFound => json!({"path":path,"state":"not_found"}),
                    WatchValue::PastLimits => json!({"path":path,"state":"past_limits"}),
                }
            })
            .collect::<Vec<_>>())
    }

    #[cfg(any(unix, windows))]
    pub(super) fn ai_debugger(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, (String, String)> {
        use super::mcp::decimal;
        use crate::scene_editor::runtime_commands::{runtime_failure, validate_runtime_args};

        validate_runtime_args(op, args)?;
        let fail = |code: &str, message: &str| (code.to_owned(), message.to_owned());
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open scene again."));
        }
        if decimal(&args["expected_revision"]) != Some(self.session.revision()) {
            return Err(fail(
                "stale_revision",
                "Inspect the current revision again.",
            ));
        }
        if op != "script_debugger_inspect"
            && (self.ai_transition_pending() || self.authored_edit_pending())
        {
            return Err(fail(
                "drafts_pending",
                "Finish the pending editor change first.",
            ));
        }
        self.observe_runtime();
        self.poll_debugger();
        let offset = decimal(&args["offset"])
            .and_then(|offset| usize::try_from(offset).ok())
            .unwrap_or(0);
        let value = match op {
            "script_debugger_inspect" if !args["expected_stop_id"].is_null() => {
                let mut page = self
                    .runtime
                    .script_stop_page(args, offset)
                    .map_err(runtime_failure)?;
                // Watches read the pinned stop's own copy, in its stopped frame.
                let stop = self.runtime.debug_snapshot().filter(|stop| {
                    page["stop_id"].as_str().and_then(|id| id.parse().ok()) == Some(stop.stop.get())
                });
                page["watches"] = self.watch_report(stop.as_deref(), 0);
                self.report_stop_action(&mut page, stop.as_deref());
                page
            }
            "script_debugger_inspect" => {
                let mut report = self
                    .runtime
                    .script_debugger_summary()
                    .map_err(runtime_failure)?;
                let stop = self.runtime.debug_snapshot();
                self.report_stop_action(&mut report["stop"], stop.as_deref());
                report["breakpoints"] = json!(self.debugger.points.iter().map(|point| {
                    let info = self.assets.as_ref().and_then(|assets| assets.asset_info(&point.source))
                        .filter(|info| info.kind == rot_assets::AssetKind::Script);
                    json!({
                        "asset_id":point.source, "line":point.line.to_string(), "enabled":point.enabled,
                        "path":info.map(|info| &info.source), "source_hash":info.and_then(|info| info.hash.as_ref())
                    })
                }).chain(self.action_reports()).skip(offset).take(16).collect::<Vec<_>>());
                report["next_offset"] = json!((offset.saturating_add(16)
                    < self.debugger.points.len() + self.debugger.actions.len())
                .then(|| (offset + 16).to_string()));
                report["watches"] = json!(self.debugger.watches);
                report
            }
            "script_debugger_breakpoint" if args["operation"] == "watches" => {
                let watches = args["watches"]
                    .as_array()
                    .expect("validated watch list")
                    .iter()
                    .filter_map(|path| path.as_str().map(str::to_owned))
                    .collect();
                let changed = self
                    .set_watches(watches)
                    .map_err(|error| fail("watch_settings", &error))?;
                json!({"changed":changed,"watches":self.debugger.watches})
            }
            "script_debugger_breakpoint" => {
                let asset = args["asset_id"].as_str().expect("validated asset ID");
                let enabled = args["enabled"].as_bool();
                if enabled.is_some() {
                    let info = self
                        .assets
                        .as_ref()
                        .and_then(|assets| assets.verify_script(asset).ok())
                        .map(|(info, _)| info)
                        .ok_or_else(|| {
                            fail("asset_unavailable", "Use a ready project Lua asset.")
                        })?;
                    if info.hash.as_deref() != args["expected_source_hash"].as_str() {
                        return Err(fail(
                            "stale_source_hash",
                            "Inspect the current Lua asset again.",
                        ));
                    }
                }
                if let Some(action) = args["action"].as_str() {
                    let changed = self
                        .edit_action_breakpoint(asset, None, action, enabled)
                        .map_err(|error| fail("breakpoint_settings", &error))?;
                    json!({"changed":changed,"asset_id":asset,"action":action,"enabled":enabled})
                } else {
                    let line = decimal(&args["line"]).expect("validated positive u32 line") as u32;
                    let changed = self
                        .edit_breakpoint(asset, line, enabled)
                        .map_err(|error| fail("breakpoint_settings", &error))?;
                    json!({"changed":changed,"asset_id":asset,"line":line.to_string(),"enabled":enabled})
                }
            }
            "script_debugger_resume" => {
                let resume = match args["mode"].as_str() {
                    Some("step") => Resume::Next,
                    Some("step_into") => Resume::StepInto,
                    Some("step_out") => Resume::StepOut,
                    _ => Resume::Continue,
                };
                self.runtime
                    .resume_script_stop(args, resume)
                    .map_err(runtime_failure)?
            }
            _ => return Err(fail("unsupported_operation", "Unknown debugger operation.")),
        };
        if serde_json::to_vec(&value).map_or(true, |bytes| bytes.len() > 60000) {
            return Err(fail("output_limit", "The debugger response is too large."));
        }
        Ok(value)
    }

    fn sync_debugger_points(&mut self) {
        let version = (
            self.session.revision(),
            self.assets.as_ref().map(rot_assets::AssetStore::revision),
        );
        if self.debugger.compiled_for == Some(version) {
            return;
        }
        self.debugger.compiled_for = Some(version);
        let (action_points, actions) = self.action_points();
        let scene = self.session.scene();
        let points = self
            .debugger
            .points
            .iter()
            .filter(|point| point.enabled)
            .filter_map(|point| {
                let hash = self
                    .assets
                    .as_ref()
                    // The runtime hashes script text; a Visual Script's text is
                    // its compiled Lua, not the file bytes.
                    .and_then(|assets| assets.ready_script(&point.source))
                    .map(|(_, text)| rot_behavior::source_hash(text))
                    .or_else(|| {
                        scene
                            .script_files
                            .get(&point.source)
                            .map(|script| rot_behavior::source_hash(&script.text))
                    })
                    .or_else(|| {
                        scene
                            .sources
                            .get(&point.source)
                            .map(|script| rot_behavior::source_hash(&script.text))
                    })?;
                let point = Breakpoint {
                    source_id: point.source.clone(),
                    source_hash: hash,
                    line: point.line,
                    binding_id: None,
                };
                rot_behavior::debug::validate_breakpoints(std::slice::from_ref(&point)).ok()?;
                Some(point)
            })
            .chain(action_points)
            .collect::<Vec<_>>();
        self.send_game_points(&points, &actions);
        self.runtime.replace_debugger_points(points, actions);
    }

    pub(super) fn debugger_command(&mut self, action: Action) {
        if let Some(game) = &self.debugger.game {
            match action {
                Action::DebugContinue => game.resume(Resume::Continue),
                Action::DebugStep => game.resume(Resume::Next),
                Action::DebugStepInto => game.resume(Resume::StepInto),
                Action::DebugStepOut => game.resume(Resume::StepOut),
                Action::DebugStop => self.let_go_of_game(None),
                _ => {}
            }
            return;
        }
        match action {
            Action::DebugContinue => self.runtime.request_debug_resume(Resume::Continue),
            Action::DebugStep => self.runtime.request_debug_resume(Resume::Next),
            Action::DebugStepInto => self.runtime.request_debug_resume(Resume::StepInto),
            Action::DebugStepOut => self.runtime.request_debug_resume(Resume::StepOut),
            Action::DebugStop if self.runtime.debug_snapshot().is_some() => {
                self.runtime
                    .stop(RUNTIME_GENERATION, self.session.revision());
            }
            _ => {}
        }
    }

    /// Which debugger commands do something now: Continue, the steps, and
    /// Stop Play or Detach.
    pub(super) fn debugger_commands(&self) -> (bool, bool, bool) {
        use rot_app::debug_link::Run;
        match &self.debugger.game {
            Some(game) => {
                let run = game.run();
                let stopped = matches!(run, Run::Stopped(_));
                (stopped || run == Run::Paused, stopped, true)
            }
            None => {
                let stopped = self.runtime.debug_snapshot().is_some();
                (stopped, stopped, stopped)
            }
        }
    }

    /// The name of a script in the stop shown: the attached game has names of
    /// its own for the project's files.
    fn stopped_script_label(&self, id: &str) -> String {
        self.game_script_path(id)
            .unwrap_or_else(|| self.debugger_script_label(id).to_owned())
    }

    pub(super) fn debugger_location(&self, stop: &StopSnapshot) -> String {
        let source = &self.stopped_script_label(&stop.source_id);
        let action = if self.debugger.game.is_some() {
            self.game_action_at(&stop.source_id, stop.line)
        } else {
            self.action_at(&stop.source_id, Some(&stop.source_hash), stop.line)
        };
        if let Some((script, action)) = action {
            return Text::DebuggerStoppedAtAction
                .plain()
                .replace("{action}", &script.title(&action.path));
        }
        match stop.line {
            Some(line) => Text::DebuggerStoppedAt
                .plain()
                .replace("{source}", source)
                .replace("{line}", &line.to_string()),
            None => Text::DebuggerStoppedIn.plain().replace("{source}", source),
        }
    }

    fn debugger_script_label<'a>(&'a self, id: &'a str) -> &'a str {
        self.runtime
            .project_script_source(id)
            .map(|source| source.source.as_str())
            .or_else(|| {
                self.assets
                    .as_ref()?
                    .asset_info(id)
                    .map(|info| info.source.as_str())
            })
            .or_else(|| {
                self.session
                    .scene()
                    .script_files
                    .get(id)
                    .map(|file| file.path.as_str())
            })
            .or_else(|| self.inline_script_label(id))
            .unwrap_or(id)
    }

    /// An inline script has no file: its label, or the name of the object
    /// that runs it. A placed prefab's copy has a generated ID (P5B-226).
    fn inline_script_label(&self, id: &str) -> Option<&str> {
        let scene = self.session.scene();
        if let Some(label) = scene
            .sources
            .get(id)
            .and_then(|source| source.label.as_deref())
        {
            return Some(label);
        }
        scene
            .objects
            .iter()
            .find(|object| {
                object.components.iter().any(|component| {
                    matches!(&component.kind,
                        rot_scene::component_scene::Component::Script { binding, .. }
                            if binding.source_id == id)
                })
            })
            .map(|object| object.name.as_str())
    }

    /// The Console's name for the object a script log came from. An object
    /// inside a placed prefab or a loaded scene has a generated ID
    /// ("prefab-<hash>"), so it is named instead; other IDs stay as they are.
    pub(super) fn console_object_label(&self, id: &str) -> String {
        if !id.starts_with("prefab-") {
            return id.to_owned();
        }
        let named = |objects: &[rot_scene::component_scene::ObjectNode]| {
            objects
                .iter()
                .find(|object| object.id == id && !object.name.trim().is_empty())
                .map(|object| object.name.clone())
        };
        named(&self.session.scene().objects)
            .or_else(|| {
                self.runtime
                    .displayed_frame()
                    .and_then(|frame| frame.component_scene.as_ref())
                    .and_then(|scene| named(&scene.objects))
            })
            // An object destroyed this frame, or by Stop (its on_destroy log),
            // is still in a scene the Hierarchy listed before.
            .or_else(|| {
                [
                    self.runtime_rows.scene(),
                    self.runtime_rows.previous_scene(),
                ]
                .into_iter()
                .flatten()
                .find_map(|scene| named(&scene.objects))
            })
            .unwrap_or_else(|| id.to_owned())
    }

    pub(super) fn console_location(
        &self,
        source: &str,
        line: u32,
        captured: Option<&crate::scene_editor::script_assets::ProjectSource>,
    ) -> crate::console::Location {
        crate::console::Location {
            path: captured
                .map(|source| source.source.as_str())
                .unwrap_or_else(|| self.debugger_script_label(source))
                .to_owned(),
            line,
            asset: captured.map(|source| (source.asset_id.clone(), source.accepted_hash.clone())),
        }
    }

    pub(in crate::scene_editor) fn open_console_source(
        &mut self,
        location: crate::console::Location,
    ) {
        if super::component_play_tests::is_play_test(&location) {
            self.open_play_test(&location);
            return;
        }
        #[cfg(target_os = "linux")]
        if let Some((asset, hash)) = location.asset {
            self.open_project_error_source(asset, hash, Some(location.line));
            return;
        }
        let _ = location;
        self.console.push(
            crate::console::Level::Warning,
            Text::ComponentScript.plain(),
            Text::LuaErrorSourceUnavailable.plain(),
        );
    }

    pub(super) fn debugger_ui(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let attached = self.debugger.game.is_some();
        let stop = match &self.debugger.game {
            Some(game) => game.stop(),
            None => self.runtime.debug_snapshot(),
        };
        let (can_continue, can_step, can_stop) = self.debugger_commands();
        if stop.as_ref().map(|stop| stop.stop) != self.debugger.stop {
            self.debugger.stop = stop.as_ref().map(|stop| stop.stop);
            self.debugger.frame = 0;
        }

        ui.horizontal_wrapped(|ui| {
            for (label, action, tip, enabled) in [
                (
                    Text::Continue.plain(),
                    Action::DebugContinue,
                    Text::DebuggerContinueTip,
                    can_continue,
                ),
                (
                    Text::LabelStep.plain(),
                    Action::DebugStep,
                    Text::DebuggerStepTip,
                    can_step,
                ),
                (
                    Text::DebuggerStepInto.plain(),
                    Action::DebugStepInto,
                    Text::DebuggerStepIntoTip,
                    can_step,
                ),
                (
                    Text::DebuggerStepOut.plain(),
                    Action::DebugStepOut,
                    Text::DebuggerStepOutTip,
                    can_step,
                ),
                if attached {
                    (
                        Text::ProfileDetach.plain(),
                        Action::DebugStop,
                        Text::DebuggerDetachTip,
                        can_stop,
                    )
                } else {
                    (
                        Text::StopPlay.plain(),
                        Action::DebugStop,
                        Text::DebuggerStopTip,
                        can_stop,
                    )
                },
            ] {
                let shortcut = self.workspace.shortcut_hint(action);
                let response = ui
                    .add_enabled(
                        enabled && !blocked,
                        egui::Button::new(label).shortcut_text(&shortcut),
                    )
                    .on_hover_text(tip.plain().replace("{shortcut}", &shortcut));
                editor_theme::paint_focus_ring(ui, &response);
                if response.clicked() {
                    self.command(action);
                }
            }
            self.debugged_game_ui(ui, blocked);
            if let Some(stop) = &stop {
                ui.label(self.debugger_location(stop));
            }
        });
        self.debugged_game_notes(ui);
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("debugger")
            .show(ui, |ui| match &stop {
                Some(stop) if ui.available_width() >= 760.0 => {
                    ui.columns(3, |columns| {
                        self.breakpoint_list(&mut columns[0], blocked);
                        self.call_stack(&mut columns[1], stop);
                        self.watch_list(&mut columns[2], Some(stop), blocked);
                        columns[2].separator();
                        self.locals(&mut columns[2], stop);
                    });
                }
                Some(stop) => {
                    self.breakpoint_list(ui, blocked);
                    ui.separator();
                    self.call_stack(ui, stop);
                    ui.separator();
                    self.watch_list(ui, Some(stop), blocked);
                    ui.separator();
                    self.locals(ui, stop);
                }
                None => {
                    self.breakpoint_list(ui, blocked);
                    ui.separator();
                    self.watch_list(ui, None, blocked);
                }
            });
    }

    fn call_stack(&mut self, ui: &mut egui::Ui, stop: &StopSnapshot) {
        ui.strong(Text::DebuggerCallStack.plain());
        for (index, frame) in stop.frames.iter().enumerate() {
            let source = frame.source.as_deref().map(|source| {
                self.stopped_script_label(
                    source
                        .strip_prefix("@rot/")
                        .or_else(|| source.strip_prefix('@'))
                        .unwrap_or(source),
                )
            });
            let name = frame.name.as_deref().unwrap_or(Text::DebuggerChunk.plain());
            let action = frame
                .source
                .as_deref()
                .and_then(|source| source.strip_prefix("@rot/"))
                .and_then(|source| match self.debugger.game {
                    Some(_) => self.game_action_at(source, frame.line),
                    None => self.action_at(source, None, frame.line),
                })
                .map(|(script, action)| script.title(&action.path));
            let label = match (source, frame.line) {
                (Some(source), Some(_)) if action.is_some() => {
                    format!("{}   {source}", action.unwrap_or_default())
                }
                (Some(source), Some(line)) => format!("{name}   {source}:{line}"),
                _ => name.to_owned(),
            };
            let response = ui
                .add(egui::Button::selectable(self.debugger.frame == index, &label).truncate())
                .on_hover_text(&label);
            editor_theme::paint_focus_ring(ui, &response);
            if response.clicked() {
                self.debugger.frame = index;
            }
        }
    }

    fn locals(&mut self, ui: &mut egui::Ui, stop: &StopSnapshot) {
        ui.strong(Text::DebuggerLocals.plain());
        let mut watch = None;
        if let Some(frame) = stop.frames.get(self.debugger.frame) {
            ui.push_id(self.debugger.frame, |ui| {
                for local in frame
                    .locals
                    .iter()
                    .rev()
                    .filter(|local| !local.name.starts_with('('))
                {
                    ui.push_id(local.ordinal, |ui| {
                        let path = Some(local.name.clone()).filter(|path| valid_watch(path));
                        value_row(ui, &stop.nodes, &local.name, path, local.node, &mut watch);
                    });
                }
            });
        }
        if stop.truncated {
            ui.weak(Text::RuntimeDebugSomeValuesAreToo.plain());
        }
        if let Some(path) = watch {
            self.debugger.watch_error = self.add_watch(&path).err();
        }
    }

    /// The text a watch shows in the frame picked in Call Stack.
    fn watch_text(&self, stop: Option<&StopSnapshot>, path: &str) -> String {
        let Some(stop) = stop else {
            return Text::DebuggerWatchNotStopped.plain().to_owned();
        };
        match resolve_watch(stop, self.debugger.frame, path) {
            WatchValue::Value(node) => value_text(stop.nodes.get(node as usize)),
            WatchValue::NotFound => Text::DebuggerWatchNotFound.plain().to_owned(),
            WatchValue::PastLimits => Text::DebuggerWatchPastLimits.plain().to_owned(),
        }
    }

    /// Watches: dotted paths read from the frame picked in Call Stack.
    fn watch_list(&mut self, ui: &mut egui::Ui, stop: Option<&StopSnapshot>, blocked: bool) {
        ui.strong(Text::DebuggerWatches.plain());
        let mut remove = None;
        let mut commit = None;
        ui.add_enabled_ui(!blocked, |ui| {
            for index in 0..self.debugger.watches.len() {
                let path = self.debugger.watches[index].clone();
                let value = self.watch_text(stop, &path);
                ui.push_id(("watch", index), |ui| {
                    ui.horizontal(|ui| {
                        let mut draft = match &self.debugger.watch_edit {
                            Some((row, draft)) if *row == index => draft.clone(),
                            _ => path.clone(),
                        };
                        let edit = ui
                            .add(
                                egui::TextEdit::singleline(&mut draft)
                                    .desired_width(150.0)
                                    .font(egui::TextStyle::Monospace),
                            )
                            .on_hover_text(Text::DebuggerWatchEditTip.plain());
                        if edit.changed() {
                            self.debugger.watch_edit = Some((index, draft.clone()));
                        }
                        if edit.lost_focus() {
                            let escape = ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                            });
                            if !escape && draft.trim() != path {
                                commit = Some((index, draft.trim().to_owned()));
                            }
                            self.debugger.watch_edit = None;
                        }
                        ui.label(egui::RichText::new(format!("= {value}")).monospace());
                        if crate::ui_kit::button(ui, Text::Remove.plain())
                            .on_hover_text(
                                Text::DebuggerRemoveWatch.plain().replace("{path}", &path),
                            )
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                });
            }
            ui.horizontal(|ui| {
                let field = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.debugger.watch_draft)
                            .hint_text(Text::DebuggerWatchHint.plain())
                            .desired_width(180.0),
                    )
                    .on_hover_text(Text::DebuggerWatchPath.plain());
                let enter =
                    field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let add = crate::ui_kit::button(ui, Text::DebuggerAddWatch.plain())
                    .on_hover_text(Text::DebuggerAddWatchTip.plain())
                    .clicked();
                if (add || enter) && !self.debugger.watch_draft.trim().is_empty() {
                    let draft = std::mem::take(&mut self.debugger.watch_draft);
                    self.debugger.watch_error = self.add_watch(&draft).err();
                    if self.debugger.watch_error.is_some() {
                        self.debugger.watch_draft = draft;
                    }
                }
            });
        });
        if let Some(index) = remove {
            let mut watches = self.debugger.watches.clone();
            watches.remove(index);
            self.debugger.watch_error = self.set_watches(watches).err();
        }
        if let Some((index, path)) = commit {
            let mut watches = self.debugger.watches.clone();
            watches[index] = path;
            self.debugger.watch_error = self.set_watches(watches).err();
        }
        if let Some(error) = &self.debugger.watch_error {
            crate::ui_kit::status_error(ui, error);
        }
    }

    /// Says that the attached game runs other text than this file has now.
    fn changed_mark(&self, ui: &mut egui::Ui, source: &str) {
        if self.changed_since_build(source) {
            ui.add(egui::Label::new(
                egui::RichText::new(Text::DebuggerChanged.plain()).weak(),
            ))
            .on_hover_text(Text::DebuggerChangedTip.plain());
        }
    }

    fn breakpoint_list(&mut self, ui: &mut egui::Ui, blocked: bool) {
        ui.strong(Text::DebuggerBreakpoints.plain());
        let mut edit_point = None;
        let mut edit_action = None;
        let mut add = false;
        ui.add_enabled_ui(!blocked, |ui| {
            let label = if self.debugger.script.is_empty() {
                Text::DebuggerChooseScript.plain().to_owned()
            } else {
                self.debugger_script_label(&self.debugger.script).to_owned()
            };
            ui.horizontal_wrapped(|ui| {
                let picker = egui::ComboBox::from_id_salt("debugger_script")
                    .selected_text(label)
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        let scene = self.session.scene();
                        let mut scripts = BTreeMap::new();
                        for id in scene.sources.keys().chain(scene.script_files.keys()) {
                            scripts.insert(id.as_str(), self.debugger_script_label(id));
                        }
                        if let Some(assets) = &self.assets {
                            for info in assets.infos().filter(|info| {
                                info.kind == rot_assets::AssetKind::Script
                                    && info.status == rot_assets::AssetStatus::Ready
                            }) {
                                scripts.insert(&info.id, &info.source);
                            }
                        }
                        let mut chosen = None;
                        for (id, label) in scripts {
                            if ui
                                .selectable_label(id == self.debugger.script, label)
                                .clicked()
                            {
                                chosen = Some(id.to_owned());
                            }
                        }
                        if let Some(id) = chosen {
                            self.debugger.script = id;
                        }
                    })
                    .response
                    .on_hover_text(Text::DebuggerChooseScript.plain());
                editor_theme::paint_focus_ring(ui, &picker);
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.debugger.line)
                            .hint_text(Text::Line.plain())
                            .desired_width(56.0),
                    )
                    .on_hover_text(Text::DebuggerBreakpointLine.plain());
                if edit.lost_focus()
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    })
                {
                    self.debugger.line.clear();
                    self.debugger.error = None;
                }
                add = crate::ui_kit::button(ui, Text::AddBreakpoint.plain())
                    .on_hover_text(Text::AddBreakpoint.plain())
                    .clicked()
                    || edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            });
            for index in 0..self.debugger.points.len() {
                let point = &self.debugger.points[index];
                let label = format!(
                    "{}:{}",
                    self.debugger_script_label(&point.source),
                    point.line
                );
                ui.push_id(index, |ui| {
                    ui.horizontal(|ui| {
                        let mut enabled = point.enabled;
                        let response = ui
                            .checkbox(&mut enabled, &label)
                            .on_hover_text(Text::DebuggerEnableBreakpoint.plain());
                        editor_theme::paint_focus_ring(ui, &response);
                        if response.changed() {
                            edit_point = Some((point.source.clone(), point.line, Some(enabled)));
                        }
                        if crate::ui_kit::button(ui, Text::Remove.plain())
                            .on_hover_text(
                                Text::DebuggerRemoveBreakpoint
                                    .plain()
                                    .replace("{location}", &label),
                            )
                            .clicked()
                        {
                            edit_point = Some((point.source.clone(), point.line, None));
                        }
                        if point.enabled {
                            self.changed_mark(ui, &point.source);
                        }
                    });
                });
            }
            edit_action = self.action_breakpoint_rows(ui);
        });
        if let Some((mark, enabled)) = edit_action {
            self.debugger.error = self
                .edit_action_breakpoint(&mark.source, None, &mark.action, enabled)
                .err();
            self.runtime.flush_editor_debugger(ui.ctx());
        }
        if add {
            self.debugger.error = None;
            match self.debugger.line.trim().parse::<u32>() {
                Ok(line) if line > 0 && !self.debugger.script.is_empty() => {
                    let source = self.debugger.script.clone();
                    if self
                        .debugger
                        .points
                        .iter()
                        .any(|point| point.source == source && point.line == line)
                    {
                        self.debugger.error = Some(Text::DebuggerDuplicatePoint.plain().into());
                    } else {
                        edit_point = Some((source, line, Some(true)));
                        self.debugger.line.clear();
                    }
                }
                _ => self.debugger.error = Some(Text::DebuggerPointRequired.plain().into()),
            }
        }
        if let Some((source, line, enabled)) = edit_point {
            self.debugger.error = self.edit_breakpoint(&source, line, enabled).err();
            self.runtime.flush_editor_debugger(ui.ctx());
        }
        if let Some(error) = &self.debugger.error {
            crate::ui_kit::status_error(ui, error);
        }
    }
}

fn value_text(node: Option<&ValueNode>) -> String {
    match node {
        Some(ValueNode::Nil) => "nil".into(),
        Some(ValueNode::Boolean(value)) => value.to_string(),
        Some(ValueNode::Integer(value)) => value.to_string(),
        Some(ValueNode::Number(value)) => value.to_string(),
        Some(ValueNode::Text(value)) => format!("{value:?}"),
        Some(ValueNode::Object(name)) => format!("<{name}>"),
        Some(ValueNode::Table(entries)) => Text::DebuggerTableEntries
            .plain()
            .replace("{count}", &entries.len().to_string()),
        Some(ValueNode::Cycle) => Text::DebuggerCycle.plain().into(),
        Some(ValueNode::Opaque(kind)) => format!("<{kind}>"),
        Some(ValueNode::Truncated) | None => Text::DebuggerOmitted.plain().into(),
    }
}

/// One local or table entry. `path` is its watch path when it has one; the
/// row's context menu then offers Add Watch.
fn value_row(
    ui: &mut egui::Ui,
    nodes: &[ValueNode],
    name: &str,
    path: Option<String>,
    index: u32,
    watch: &mut Option<String>,
) {
    let node = nodes.get(index as usize);
    let label = egui::RichText::new(format!("{name} = {}", value_text(node))).monospace();
    let response = if let Some(ValueNode::Table(entries)) = node {
        let response = egui::CollapsingHeader::new(label)
            .show(ui, |ui| {
                for entry in entries {
                    let key_node = nodes.get(entry.key as usize);
                    let key = value_text(key_node);
                    let part = match key_node {
                        Some(ValueNode::Text(text)) => Some(text.clone()),
                        Some(ValueNode::Integer(number)) => Some(number.to_string()),
                        _ => None,
                    };
                    let child = path
                        .as_ref()
                        .zip(part)
                        .map(|(path, part)| format!("{path}.{part}"))
                        .filter(|path| valid_watch(path));
                    ui.push_id(entry.key, |ui| {
                        value_row(ui, nodes, &key, child, entry.value, watch)
                    });
                }
            })
            .header_response;
        editor_theme::paint_focus_ring(ui, &response);
        response
    } else {
        ui.add(egui::Label::new(label).sense(egui::Sense::click()))
    };
    if let Some(path) = path {
        response
            .on_hover_text(Text::DebuggerAddWatchTip.plain())
            .context_menu(|ui| {
                if ui.button(Text::DebuggerAddWatch.plain()).clicked() {
                    *watch = Some(path);
                    ui.close();
                }
            });
    }
}

#[cfg(test)]
#[path = "component_debugger_tests.rs"]
mod tests;
