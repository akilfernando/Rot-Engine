//! The docked script debugger and project-local breakpoint settings.
use super::*;
use rot_behavior::debug::{Breakpoint, Resume, StopId, StopSnapshot, ValueNode};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

const STATE_FILE: &str = ".rot-editor-debugger.json";
const MAX_BREAKPOINTS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedPoint {
    source: String,
    line: u32,
    enabled: bool,
}

#[derive(Default)]
pub(super) struct Debugger {
    loaded: bool,
    points: Vec<SavedPoint>,
    script: String,
    line: String,
    error: Option<String>,
    stop: Option<StopId>,
    frame: usize,
    compiled_for: Option<(u64, Option<u64>)>,
}

impl Debugger {
    fn load(root: &Path) -> Result<Vec<SavedPoint>, String> {
        let file = root.join(STATE_FILE);
        match file.symlink_metadata() {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.to_string()),
        }
        let bytes =
            rot_assets::read_regular_file(&file, 256 * 1024).map_err(|error| error.to_string())?;
        let points: Vec<SavedPoint> =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        if points.len() > MAX_BREAKPOINTS
            || points
                .iter()
                .any(|point| point.source.is_empty() || point.line == 0)
        {
            return Err(Text::DebuggerInvalidSettings.plain().into());
        }
        Ok(points)
    }

    fn save(&self, root: &Path) -> Result<(), String> {
        let mut temp = tempfile::NamedTempFile::new_in(root).map_err(|error| error.to_string())?;
        serde_json::to_writer_pretty(&mut temp, &self.points).map_err(|error| error.to_string())?;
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
                Ok(points) => self.debugger.points = points,
                Err(error) => self.console.push(
                    crate::console::Level::Warning,
                    Text::ScriptDebugger.plain(),
                    Text::DebuggerLoadError.plain().replace("{error}", &error),
                ),
            }
        }
        self.sync_debugger_points();
        if self.runtime.take_debugger_open() {
            self.show_pane(Pane::ScriptDebugger, false);
        }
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
                    .and_then(|assets| assets.asset_info(&point.source))
                    .filter(|info| {
                        info.kind == rot_assets::AssetKind::Script
                            && info.status == rot_assets::AssetStatus::Ready
                    })
                    .and_then(|info| info.hash.clone())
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
            .collect();
        self.runtime.replace_debugger_points(points);
    }

    pub(super) fn debugger_command(&mut self, action: Action) {
        match action {
            Action::DebugContinue => self.runtime.request_debug_resume(Resume::Continue),
            Action::DebugStep => self.runtime.request_debug_resume(Resume::Next),
            Action::DebugStop if self.runtime.debug_snapshot().is_some() => {
                self.runtime
                    .stop(RUNTIME_GENERATION, self.session.revision());
            }
            _ => {}
        }
    }

    pub(super) fn debugger_location(&self, stop: &StopSnapshot) -> String {
        let source = self.debugger_script_label(&stop.source_id);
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
            .unwrap_or(id)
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

    pub(super) fn open_console_source(&mut self, location: crate::console::Location) {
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
        let stop = self.runtime.debug_snapshot();
        if stop.as_ref().map(|stop| stop.stop) != self.debugger.stop {
            self.debugger.stop = stop.as_ref().map(|stop| stop.stop);
            self.debugger.frame = 0;
        }

        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                (Text::Continue.plain(), Action::DebugContinue),
                (Text::LabelStep.plain(), Action::DebugStep),
                (Text::StopPlay.plain(), Action::DebugStop),
            ] {
                let shortcut = self.workspace.shortcut_hint(action);
                let response = ui
                    .add_enabled(
                        stop.is_some() && !blocked,
                        egui::Button::new(label).shortcut_text(&shortcut),
                    )
                    .on_hover_text(format!("{label} ({shortcut})"));
                editor_theme::paint_focus_ring(ui, &response);
                if response.clicked() {
                    self.command(action);
                }
            }
            if let Some(stop) = &stop {
                ui.label(self.debugger_location(stop));
            }
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("debugger")
            .show(ui, |ui| match &stop {
                Some(stop) if ui.available_width() >= 760.0 => {
                    ui.columns(3, |columns| {
                        self.breakpoint_list(&mut columns[0], blocked);
                        self.call_stack(&mut columns[1], stop);
                        self.locals(&mut columns[2], stop);
                    });
                }
                Some(stop) => {
                    self.breakpoint_list(ui, blocked);
                    ui.separator();
                    self.call_stack(ui, stop);
                    ui.separator();
                    self.locals(ui, stop);
                }
                None => self.breakpoint_list(ui, blocked),
            });
    }

    fn call_stack(&mut self, ui: &mut egui::Ui, stop: &StopSnapshot) {
        ui.strong(Text::DebuggerCallStack.plain());
        for (index, frame) in stop.frames.iter().enumerate() {
            let source = frame.source.as_deref().map(|source| {
                self.debugger_script_label(
                    source
                        .strip_prefix("@rot/")
                        .or_else(|| source.strip_prefix('@'))
                        .unwrap_or(source),
                )
            });
            let name = frame.name.as_deref().unwrap_or(Text::DebuggerChunk.plain());
            let label = match (source, frame.line) {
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

    fn locals(&self, ui: &mut egui::Ui, stop: &StopSnapshot) {
        ui.strong(Text::DebuggerLocals.plain());
        if let Some(frame) = stop.frames.get(self.debugger.frame) {
            ui.push_id(self.debugger.frame, |ui| {
                for local in frame
                    .locals
                    .iter()
                    .rev()
                    .filter(|local| !local.name.starts_with('('))
                {
                    ui.push_id(local.ordinal, |ui| {
                        value_row(ui, &stop.nodes, &local.name, local.node);
                    });
                }
            });
        }
        if stop.truncated {
            ui.weak(Text::RuntimeDebugSomeValuesAreToo.plain());
        }
    }

    fn breakpoint_list(&mut self, ui: &mut egui::Ui, blocked: bool) {
        ui.strong(Text::DebuggerBreakpoints.plain());
        let mut changed = false;
        let mut remove = None;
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
                let line_id = ui.make_persistent_id("debugger_line");
                if ui.memory(|memory| memory.has_focus(line_id))
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    })
                {
                    self.debugger.line.clear();
                    self.debugger.error = None;
                    ui.memory_mut(|memory| memory.surrender_focus(line_id));
                }
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.debugger.line)
                            .id(line_id)
                            .hint_text(Text::Line.plain())
                            .desired_width(56.0),
                    )
                    .on_hover_text(Text::DebuggerBreakpointLine.plain());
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
                        let response = ui
                            .checkbox(&mut self.debugger.points[index].enabled, &label)
                            .on_hover_text(Text::DebuggerEnableBreakpoint.plain());
                        editor_theme::paint_focus_ring(ui, &response);
                        changed |= response.changed();
                        if crate::ui_kit::button(ui, Text::Remove.plain())
                            .on_hover_text(
                                Text::DebuggerRemoveBreakpoint
                                    .plain()
                                    .replace("{location}", &label),
                            )
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
                });
            }
        });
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
                    } else if self.debugger.points.len() == MAX_BREAKPOINTS {
                        self.debugger.error = Some(Text::DebuggerPointLimit.plain().into());
                    } else {
                        self.debugger.points.push(SavedPoint {
                            source,
                            line,
                            enabled: true,
                        });
                        self.debugger.line.clear();
                        changed = true;
                    }
                }
                _ => self.debugger.error = Some(Text::DebuggerPointRequired.plain().into()),
            }
        }
        if let Some(index) = remove {
            self.debugger.points.remove(index);
            changed = true;
        }
        if changed {
            self.debugger.error = self.debugger.save(project_directory(&self.path)).err();
            self.debugger.compiled_for = None;
            self.sync_debugger_points();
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
        Some(ValueNode::Table(entries)) => Text::DebuggerTableEntries
            .plain()
            .replace("{count}", &entries.len().to_string()),
        Some(ValueNode::Cycle) => Text::DebuggerCycle.plain().into(),
        Some(ValueNode::Opaque(kind)) => format!("<{kind}>"),
        Some(ValueNode::Truncated) | None => Text::DebuggerOmitted.plain().into(),
    }
}

fn value_row(ui: &mut egui::Ui, nodes: &[ValueNode], name: &str, index: u32) {
    let node = nodes.get(index as usize);
    let label = egui::RichText::new(format!("{name} = {}", value_text(node))).monospace();
    if let Some(ValueNode::Table(entries)) = node {
        let response = egui::CollapsingHeader::new(label)
            .show(ui, |ui| {
                for entry in entries {
                    let key = value_text(nodes.get(entry.key as usize));
                    ui.push_id(entry.key, |ui| value_row(ui, nodes, &key, entry.value));
                }
            })
            .header_response;
        editor_theme::paint_focus_ring(ui, &response);
    } else {
        ui.label(label);
    }
}
