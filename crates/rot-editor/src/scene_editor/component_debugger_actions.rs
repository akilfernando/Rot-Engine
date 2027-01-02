//! Breakpoints on the actions of Visual Scripts. A mark names an action by
//! its place in the file and the text the file compiled to, so a change
//! outside the Visual Script dialog drops it instead of moving it to another
//! action. The dialog's own Save carries its marks to their new places.
use super::*;
use rot_assets::visual_script::{
    is_visual_script, read_project_visual_script, ActionLine, ActionLines, VisualScript,
};
use rot_behavior::debug::ActionSource;
use std::sync::Arc;

/// The room a row keeps for its Remove button.
const REMOVE_WIDTH: f32 = 72.0;
/// The room of "Changed since this build".
const CHANGED_WIDTH: f32 = 168.0;

/// One mark, kept beside the line breakpoints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::scene_editor) struct SavedAction {
    pub(super) source: String,
    /// The hash of the Lua the file compiled to when the mark was set.
    pub(super) hash: String,
    /// The action's place, such as `events[0].actions[2]`.
    pub(super) action: String,
    pub(super) enabled: bool,
}

/// A Visual Script file as the project has it now.
pub(in crate::scene_editor) struct ActionScript {
    pub(super) hash: String,
    pub(in crate::scene_editor) script: VisualScript,
    pub(super) lines: ActionLines,
}

impl ActionScript {
    pub(super) fn new(script: VisualScript) -> Option<(Self, String)> {
        let (text, lines) = script.compile_with_lines().ok()?;
        Some((
            Self {
                hash: rot_behavior::source_hash(&text),
                script,
                lines,
            },
            text,
        ))
    }

    /// The action in words: `On Start › If › Log`.
    pub(super) fn title(&self, path: &str) -> String {
        component_visual_script::place(&self.script, path)
    }
}

/// The dialog's saved file is still being read back: its marks have the new
/// text's hash while the project shows the old one.
#[derive(Default)]
pub(super) struct Resaved(Option<(String, String)>);

impl ComponentWorkspace {
    /// The saved form of the debugger's lists.
    pub(super) fn saved_debugger(&self) -> Saved {
        Saved {
            breakpoints: self.debugger.points.clone(),
            watches: self.debugger.watches.clone(),
            actions: self.debugger.actions.clone(),
        }
    }

    /// Read each Visual Script again whose text changed.
    pub(super) fn read_action_scripts(&mut self) {
        let Some(assets) = &self.assets else {
            return;
        };
        let known = std::mem::take(&mut self.debugger.scripts);
        self.debugger.scripts = assets
            .infos()
            .filter(|info| is_visual_script(&info.source))
            .filter_map(|info| {
                let (_, text) = assets.ready_script(&info.id)?;
                let hash = rot_behavior::source_hash(text);
                if let Some(script) = known.get(&info.id).filter(|script| script.hash == hash) {
                    return Some((info.id.clone(), Arc::clone(script)));
                }
                let json = read_project_visual_script(assets.root(), &info.source).ok()?;
                let (script, compiled) = ActionScript::new(VisualScript::parse(&json).ok()?)?;
                // A file saved since the project read it is read again then.
                (compiled == **text).then(|| (info.id.clone(), Arc::new(script)))
            })
            .collect();
    }

    /// Drop the marks a change outside the dialog left behind, then give the
    /// rest as breakpoints, with where every Visual Script's actions start.
    pub(super) fn action_points(&mut self) -> (Vec<Breakpoint>, Vec<ActionSource>) {
        if self.debugger.actions.is_empty()
            && !self.debugger.points.iter().any(|point| point.enabled)
        {
            return Default::default();
        }
        self.read_action_scripts();
        self.drop_stale_actions();
        let scripts = &self.debugger.scripts;
        let points = self
            .debugger
            .actions
            .iter()
            .filter(|mark| mark.enabled)
            .filter_map(|mark| {
                let script = scripts.get(&mark.source).filter(|s| s.hash == mark.hash)?;
                Some(Breakpoint {
                    source_id: mark.source.clone(),
                    source_hash: mark.hash.clone(),
                    line: script.lines.path(&mark.action)?.stop,
                    binding_id: None,
                })
            })
            .collect();
        let actions = scripts
            .values()
            .map(|script| ActionSource {
                source_hash: script.hash.clone(),
                stops: script.lines.stops(),
            })
            .collect();
        (points, actions)
    }

    fn drop_stale_actions(&mut self) {
        // The dialog is writing the file; its marks follow when that ends.
        let saving = self
            .visual_script
            .as_ref()
            .filter(|editor| editor.saving())
            .map(|editor| editor.id.clone());
        let assets = self.assets.as_ref();
        let hash = |source: &str| {
            assets?
                .ready_script(source)
                .map(|(_, text)| rot_behavior::source_hash(text))
        };
        let resaved = &mut self.debugger.resaved.0;
        let mut dropped = std::collections::BTreeSet::new();
        self.debugger.actions.retain(|mark| {
            if saving.as_ref() == Some(&mark.source) {
                return true;
            }
            // A file that is missing or does not compile keeps its marks.
            let Some(now) = hash(&mark.source) else {
                return true;
            };
            if now == mark.hash {
                if resaved.as_ref().is_some_and(|(id, _)| *id == mark.source) {
                    *resaved = None;
                }
                return true;
            }
            let reading = resaved
                .as_ref()
                .is_some_and(|(id, old)| *id == mark.source && *old == now);
            if !reading {
                dropped.insert(mark.source.clone());
            }
            reading
        });
        if dropped.is_empty() {
            return;
        }
        for source in dropped {
            let message = Text::DebuggerActionsDropped
                .plain()
                .replace("{file}", self.debugger_script_label(&source));
            self.console.push(
                crate::console::Level::Info,
                Text::ScriptDebugger.plain(),
                message,
            );
        }
        if let Err(error) = Debugger::save(project_directory(&self.path), &self.saved_debugger()) {
            self.debugger.error = Some(error);
        }
    }

    /// Set (`Some`) or remove a breakpoint on an action of a project file.
    /// `hash` is the Lua the caller saw; the file must still compile to it.
    pub(in crate::scene_editor) fn edit_action_breakpoint(
        &mut self,
        source: &str,
        hash: Option<&str>,
        action: &str,
        enabled: Option<bool>,
    ) -> Result<bool, String> {
        let index = self
            .debugger
            .actions
            .iter()
            .position(|mark| mark.source == source && mark.action == action);
        match (index, enabled) {
            (Some(index), None) => {
                self.debugger.actions.remove(index);
            }
            (Some(index), Some(enabled)) if self.debugger.actions[index].enabled != enabled => {
                self.debugger.actions[index].enabled = enabled;
            }
            (None, Some(enabled)) => {
                if self.debugger.points.len() + self.debugger.actions.len() >= MAX_BREAKPOINTS {
                    return Err(Text::DebuggerPointLimit.plain().into());
                }
                self.read_action_scripts();
                let script = self
                    .debugger
                    .scripts
                    .get(source)
                    .filter(|script| hash.is_none_or(|hash| hash == script.hash))
                    .ok_or_else(|| Text::DebuggerActionFileChanged.plain().to_owned())?;
                if script.lines.path(action).is_none() {
                    return Err(Text::DebuggerNoSuchAction.plain().into());
                }
                let mark = SavedAction {
                    source: source.into(),
                    hash: script.hash.clone(),
                    action: action.into(),
                    enabled,
                };
                self.debugger.actions.push(mark);
            }
            _ => return Ok(false),
        }
        self.actions_changed()?;
        Ok(true)
    }

    /// The dialog saved `source`: its marks move to the actions' new places.
    pub(in crate::scene_editor) fn save_action_marks(
        &mut self,
        source: &str,
        opened: Option<String>,
        saved: &VisualScript,
        marks: Vec<(String, bool)>,
    ) {
        let had = self.debugger.actions.iter().any(|m| m.source == source);
        if marks.is_empty() && !had {
            return;
        }
        let Some((script, _)) = ActionScript::new(saved.clone()) else {
            return;
        };
        self.debugger.actions.retain(|mark| mark.source != source);
        for (action, enabled) in marks {
            if self.debugger.points.len() + self.debugger.actions.len() >= MAX_BREAKPOINTS {
                break;
            }
            self.debugger.actions.push(SavedAction {
                source: source.into(),
                hash: script.hash.clone(),
                action,
                enabled,
            });
        }
        self.debugger.resaved.0 = opened
            .filter(|opened| *opened != script.hash)
            .map(|opened| (source.to_owned(), opened));
        if let Err(error) = self.actions_changed() {
            self.debugger.error = Some(error);
        }
    }

    /// A row for each mark: its file and action, on or off, and Remove.
    pub(super) fn action_breakpoint_rows(
        &self,
        ui: &mut egui::Ui,
    ) -> Option<(SavedAction, Option<bool>)> {
        let mut edit = None;
        for (index, mark) in self.debugger.actions.iter().enumerate() {
            let title = self
                .debugger
                .scripts
                .get(&mark.source)
                .filter(|script| script.hash == mark.hash)
                .map_or_else(|| mark.action.clone(), |script| script.title(&mark.action));
            let label = format!("{title}   {}", self.debugger_script_label(&mark.source));
            ui.push_id(("action", index), |ui| {
                ui.horizontal(|ui| {
                    let mut enabled = mark.enabled;
                    let response = ui
                        .checkbox(&mut enabled, "")
                        .on_hover_text(Text::DebuggerEnableBreakpoint.plain());
                    editor_theme::paint_focus_ring(ui, &response);
                    if response.changed() {
                        edit = Some((mark.clone(), Some(enabled)));
                    }
                    // Beside the call stack the list is narrow: leave room
                    // for Remove and shorten the place.
                    let changed = mark.enabled && self.changed_since_build(&mark.source);
                    let taken = REMOVE_WIDTH + if changed { CHANGED_WIDTH } else { 0.0 };
                    let room = (ui.available_width() - taken).max(0.0);
                    let title = ui
                        .scope(|ui| {
                            ui.set_max_width(room);
                            ui.add(egui::Label::new(&label).truncate())
                        })
                        .inner
                        .on_hover_text(&label);
                    response.labelled_by(title.id);
                    if crate::ui_kit::button(ui, Text::Remove.plain())
                        .on_hover_text(
                            Text::DebuggerRemoveBreakpoint
                                .plain()
                                .replace("{location}", &label),
                        )
                        .clicked()
                    {
                        edit = Some((mark.clone(), None));
                    }
                    if changed {
                        self.changed_mark(ui, &mark.source);
                    }
                });
            });
        }
        edit
    }

    /// Whether nothing else is open that a stop would cover.
    fn stop_may_open_dialog(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        if self.build.is_open() || self.build_after_save.is_some() {
            return false;
        }
        self.project_settings.is_none()
            && self.palette.is_none()
            && self.project_switch.is_none()
            && self.open_path.is_none()
            && self.scene_picker.is_none()
            && self.new_scene.is_none()
            && self.asset_uses_dialog.is_none()
            && self.sound_cue.is_none()
            && self.script_property.is_none()
            && !self.play_checks.open
            && !self.music_composer.is_open()
            && !self.clear_play_save_data_pending
            && !self.close_pending
    }

    fn actions_changed(&mut self) -> Result<(), String> {
        self.debugger.compiled_for = None;
        self.sync_debugger_points();
        Debugger::save(project_directory(&self.path), &self.saved_debugger())
    }

    /// The marks of a file whose Lua still has this hash, by action.
    pub(in crate::scene_editor) fn action_marks(
        &self,
        source: &str,
        hash: &str,
    ) -> Vec<(&str, bool)> {
        self.debugger
            .actions
            .iter()
            .filter(|mark| mark.source == source && mark.hash == hash)
            .map(|mark| (mark.action.as_str(), mark.enabled))
            .collect()
    }

    /// The Visual Script and action a running script's line belongs to. A
    /// running script is named by its project asset or by the ID Play gave it.
    pub(in crate::scene_editor) fn action_at(
        &self,
        source: &str,
        hash: Option<&str>,
        line: Option<u32>,
    ) -> Option<(&ActionScript, &ActionLine)> {
        let script = self.debugger.scripts.get(self.debugger_asset(source))?;
        if hash.is_some_and(|hash| hash != script.hash) {
            return None;
        }
        Some((script, script.lines.at_line(line?)?))
    }

    /// The project asset of a running script.
    pub(in crate::scene_editor) fn debugger_asset<'a>(&'a self, source: &'a str) -> &'a str {
        self.runtime
            .project_script_source(source)
            .map_or(source, |source| source.asset_id.as_str())
    }

    /// Each mark as the debugger tools report it, beside the line breakpoints.
    pub(super) fn action_reports(&self) -> impl Iterator<Item = Value> + '_ {
        self.debugger.actions.iter().map(|mark| {
            let info = self
                .assets
                .as_ref()
                .and_then(|assets| assets.asset_info(&mark.source));
            let script = self
                .debugger
                .scripts
                .get(&mark.source)
                .filter(|script| script.hash == mark.hash);
            json!({
                "asset_id":mark.source, "action":mark.action, "enabled":mark.enabled,
                "action_title":script.map(|script| script.title(&mark.action)),
                "path":info.map(|info| &info.source),
                "source_hash":info.and_then(|info| info.hash.as_ref())
            })
        })
    }

    /// Name the action of a reported stop, and of each script on its call
    /// stack that is a Visual Script.
    pub(super) fn report_stop_action(&self, report: &mut Value, stop: Option<&StopSnapshot>) {
        let Some(stop) = stop.filter(|_| report.is_object()) else {
            return;
        };
        if let Some((script, action)) =
            self.action_at(&stop.source_id, Some(&stop.source_hash), stop.line)
        {
            report["action"] = json!(action.path);
            report["action_title"] = json!(script.title(&action.path));
        }
        for (index, frame) in stop.frames.iter().enumerate() {
            let source = frame
                .source
                .as_deref()
                .and_then(|s| s.strip_prefix("@rot/"));
            if let (Some((_, action)), Some(shown)) = (
                source.and_then(|source| self.action_at(source, None, frame.line)),
                report["frames"].get_mut(index),
            ) {
                shown["action"] = json!(action.path);
            }
        }
    }

    /// Open the Visual Script the game stopped in, or show the stop in the
    /// open dialog. A dialog with unsaved changes to another file stays.
    pub(super) fn show_stopped_visual_script(&mut self) {
        let Some(stop) = self.runtime.debug_snapshot() else {
            return;
        };
        if self
            .action_at(&stop.source_id, Some(&stop.source_hash), stop.line)
            .is_none()
        {
            return;
        }
        let id = self.debugger_asset(&stop.source_id).to_owned();
        match &self.visual_script {
            Some(editor) if editor.id == id || !editor.can_switch() => return,
            None if !self.stop_may_open_dialog() => return,
            _ => {}
        }
        let Some(source) = self
            .assets
            .as_ref()
            .and_then(|assets| assets.asset_info(&id))
            .map(|info| info.source.clone())
        else {
            return;
        };
        self.visual_script = None;
        self.begin_visual_script(id, source);
        if let Some(editor) = &mut self.visual_script {
            editor.opened_by_stop();
        }
    }
}
