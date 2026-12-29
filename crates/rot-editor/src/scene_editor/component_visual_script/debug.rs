//! Breakpoints on actions, and the game stopped on one: the marks beside the
//! actions, the strip with the step buttons and the script's values, and the
//! Lua behind it. The dialog shows a stop; the workspace owns it, so a step
//! here is the Script Debugger's own command.
use super::*;
use crate::ui_kit::tokens::{CONTROL_HEIGHT, MIN_HIT, ROW_HEIGHT};
use rot_behavior::debug::{StopId, StopSnapshot, ValueNode};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// What the workspace found out about the current stop.
#[derive(Clone)]
pub(in crate::scene_editor) struct Stop {
    pub(in crate::scene_editor) id: StopId,
    /// The place in the opened file, or on the way to Lua it called.
    pub(in crate::scene_editor) action: Option<String>,
    /// The stop is in other Lua, called from the action.
    pub(in crate::scene_editor) elsewhere: bool,
    /// Where it stopped, in words.
    pub(in crate::scene_editor) location: String,
    pub(in crate::scene_editor) variables: Vec<(String, String)>,
    pub(in crate::scene_editor) event: Vec<(String, String)>,
    /// The Lua it stopped in and the line.
    pub(in crate::scene_editor) lua: Option<(Arc<str>, u32)>,
}

/// The step buttons, with their shortcuts in the same order.
pub(super) const STEPS: [(Action, Text, Text); 4] = [
    (
        Action::DebugContinue,
        Text::Continue,
        Text::DebuggerContinueTip,
    ),
    (
        Action::DebugStep,
        Text::LabelStep,
        Text::VisualScriptStepTip,
    ),
    (
        Action::DebugStepInto,
        Text::DebuggerStepInto,
        Text::VisualScriptStepIntoTip,
    ),
    (
        Action::DebugStepOut,
        Text::DebuggerStepOut,
        Text::VisualScriptStepOutTip,
    ),
];

/// How long the dialog waits for another stop after Continue, in seconds.
const AFTER_STOP: f64 = 0.4;

/// The dialog's part of the debugger.
#[derive(Default)]
pub(super) struct Debug {
    /// The Lua of the file as opened, and its hash, when it compiles.
    pub(super) text: Option<Arc<str>>,
    pub(super) hash: Option<String>,
    /// The place in the opened file of each node, which moves keep.
    opened: HashMap<u64, String>,
    /// The project's marks on the opened file, by node.
    marks: HashMap<u64, bool>,
    /// Marks on actions the file does not have yet; Save sets them.
    fresh: HashMap<u64, bool>,
    /// The actions On Start runs before Play can stop.
    early: HashSet<u64>,
    /// The action whose mark was clicked this frame.
    clicked: Cell<Option<u64>>,
    pub(super) error: Option<String>,
    pub(super) stop: Option<Stop>,
    /// The stop that has been scrolled to.
    shown: Option<StopId>,
    /// The node the game is stopped on, and whether to scroll to it.
    current: Option<u64>,
    reveal: Cell<bool>,
    pub(super) shortcuts: [String; 4],
    /// Show Lua was turned on, or off again for the Lua a step landed in.
    show_lua: bool,
    hide_lua: bool,
    /// A stop opened the dialog, so it closes when the stop is over.
    pub(super) from_stop: bool,
    /// A step is running to its next stop.
    stepping: bool,
    /// When the last stop ended.
    left: Option<f64>,
}

/// Each action of a file with its place.
fn each_action<'a>(script: &'a VisualScript, visit: &mut impl FnMut(String, &'a Node)) {
    fn list<'a>(path: &str, nodes: &'a [Node], visit: &mut impl FnMut(String, &'a Node)) {
        for (index, node) in nodes.iter().enumerate() {
            let path = format!("{path}[{index}]");
            inside(&path, node, visit);
            visit(path, node);
        }
    }
    fn inside<'a>(path: &str, node: &'a Node, visit: &mut impl FnMut(String, &'a Node)) {
        for (field, arg) in node.spec.fields.iter().zip(&node.args) {
            if let Some(Arg::Actions(nodes)) = arg {
                list(&format!("{path}.{}", field.key), nodes, visit);
            }
        }
    }
    for (index, function) in script.functions.iter().enumerate() {
        list(
            &format!("functions[{index}].actions"),
            &function.actions,
            visit,
        );
    }
    for (index, event) in script.events.iter().enumerate() {
        inside(&format!("events[{index}]"), event, visit);
    }
}

/// Whether the event may wait inside this action.
fn may_wait(node: &Node) -> bool {
    matches!(node.spec.name, "wait" | "run_function")
        || node
            .args
            .iter()
            .flatten()
            .any(|arg| matches!(arg, Arg::Actions(inner) if inner.iter().any(may_wait)))
}

impl Debug {
    /// On Start runs while Play is being made; only what follows its first
    /// wait runs in a tick, where the game can stop.
    pub(super) fn find_early(&mut self, draft: &VisualScript) {
        self.early.clear();
        for event in draft
            .events
            .iter()
            .filter(|event| event.spec.name == "start")
        {
            let Some(actions) = event.args.iter().flatten().find_map(|arg| match arg {
                Arg::Actions(actions) => Some(actions),
                _ => None,
            }) else {
                continue;
            };
            for node in actions {
                if node.spec.name == "wait" {
                    self.early.insert(node.id.get());
                }
                if may_wait(node) {
                    break;
                }
                self.early.insert(node.id.get());
            }
        }
    }

    pub(super) fn open(draft: Option<&VisualScript>) -> Self {
        let mut debug = Self::default();
        let Some(draft) = draft else {
            return debug;
        };
        let Ok(text) = draft.compile() else {
            return debug;
        };
        debug.hash = Some(rot_behavior::source_hash(&text));
        debug.text = Some(text.into());
        each_action(draft, &mut |path, node| {
            debug.opened.insert(node.id.get(), path);
        });
        debug
    }

    /// The project's marks on the file as opened.
    pub(super) fn set_marks(&mut self, marks: &[(&str, bool)]) {
        self.marks = self
            .opened
            .iter()
            .filter_map(|(id, path)| {
                let (_, enabled) = marks.iter().find(|(marked, _)| marked == path)?;
                Some((*id, *enabled))
            })
            .collect();
    }

    fn mark(&self, id: u64) -> Option<bool> {
        self.marks.get(&id).or(self.fresh.get(&id)).copied()
    }

    /// Each mark on the draft with its action's place now.
    pub(super) fn marks_of(&self, draft: &VisualScript) -> Vec<(String, bool)> {
        let mut marks = Vec::new();
        each_action(draft, &mut |path, node| {
            if let Some(enabled) = self.mark(node.id.get()) {
                marks.push((path, enabled));
            }
        });
        marks
    }

    /// The clicked mark: a place in the opened file with the change to make
    /// there. A new action's mark waits for Save.
    pub(super) fn take_click(&mut self) -> Option<(String, Option<bool>)> {
        let id = self.clicked.take()?;
        self.error = None;
        let change = match self.mark(id) {
            Some(_) => None,
            None => Some(true),
        };
        if let Some(path) = self.opened.get(&id) {
            return Some((path.clone(), change));
        }
        match change {
            Some(enabled) => self.fresh.insert(id, enabled),
            None => self.fresh.remove(&id),
        };
        None
    }

    pub(super) fn set_stop(&mut self, stop: Option<Stop>) {
        let id = stop.as_ref().map(|stop| stop.id);
        if id.is_some() && id != self.shown {
            self.shown = id;
            self.stepping = false;
            self.left = None;
            self.hide_lua = false;
            self.reveal.set(true);
        }
        self.current = stop.as_ref().and_then(|stop| {
            let action = stop.action.as_ref()?;
            self.opened
                .iter()
                .find_map(|(id, path)| (path == action).then_some(*id))
        });
        self.stop = stop;
    }

    pub(super) fn resumed(&mut self, stepping: bool) {
        self.stepping = stepping;
    }

    /// Whether the last stop is over. A step holds on while the game runs,
    /// and Continue for a moment, as the next tick may stop again.
    pub(super) fn runs_on(&mut self, ctx: &egui::Context, running: bool) -> bool {
        self.stepping &= running;
        if self.stop.is_some() || self.shown.is_none() {
            return false;
        }
        let now = ctx.input(|input| input.time);
        let left = *self.left.get_or_insert(now);
        if self.stepping || running && now - left < AFTER_STOP {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            return false;
        }
        self.shown = None;
        self.stepping = false;
        true
    }

    /// Whether the Lua takes the place of the lists.
    pub(super) fn shows_lua(&self) -> Option<(Arc<str>, u32)> {
        let stop = self.stop.as_ref()?;
        let shown = if stop.elsewhere {
            !self.hide_lua
        } else {
            self.show_lua
        };
        stop.lua.clone().filter(|_| shown)
    }

    fn toggle_lua(&mut self) {
        if self.stop.as_ref().is_some_and(|stop| stop.elsewhere) {
            self.hide_lua = !self.hide_lua;
        } else {
            self.show_lua = !self.show_lua;
            self.reveal.set(!self.show_lua);
        }
    }

    /// Whether the game is stopped on an action inside `node`, whose section
    /// opens so the action can be scrolled to.
    pub(super) fn opens(&self, nodes: &[Node]) -> bool {
        self.reveal.get()
            && self.current.is_some_and(|current| {
                fn holds(nodes: &[Node], id: u64) -> bool {
                    nodes.iter().any(|node| {
                        node.id.get() == id
                            || node
                                .args
                                .iter()
                                .flatten()
                                .any(|arg| matches!(arg, Arg::Actions(inner) if holds(inner, id)))
                    })
                }
                holds(nodes, current)
            })
    }

    pub(super) fn is_current(&self, node: &Node) -> bool {
        self.current == Some(node.id.get())
    }

    /// Scroll to the stopped action once.
    pub(super) fn revealed(&self, ui: &egui::Ui, rect: egui::Rect) {
        if self.reveal.replace(false) {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
            ui.request_repaint();
        }
    }

    /// The round mark at the start of an action's row.
    pub(super) fn mark_ui(&self, ui: &mut egui::Ui, path: &str, node: &Node) {
        let id = node.id.get();
        let mark = self.mark(id);
        let name = if mark.is_some() {
            Text::VisualScriptRemoveBreakpoint
        } else {
            Text::AddBreakpoint
        };
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(MIN_HIT, CONTROL_HEIGHT), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, mark.is_some(), name.plain())
        });
        let colors = ui_kit::colors(ui);
        let stroke = |color| egui::Stroke::new(1.5, color);
        let radius = 5.0;
        match mark {
            Some(true) => {
                ui.painter()
                    .circle_filled(rect.center(), radius, colors.error);
            }
            Some(false) => {
                ui.painter()
                    .circle_stroke(rect.center(), radius, stroke(colors.error));
            }
            None => {
                let color = if response.hovered() || response.has_focus() {
                    ui.visuals().text_color()
                } else {
                    colors.secondary
                };
                ui.painter()
                    .circle_stroke(rect.center(), radius, stroke(color));
            }
        }
        crate::editor_theme::paint_focus_ring(ui, &response);
        #[cfg(test)]
        remember(ui, &format!("{path}@"), response.id);
        let _ = path;
        let mut tip = name.plain().to_owned();
        if self.early.contains(&id) {
            tip = format!("{tip}\n{}", Text::VisualScriptEarlyBreakpoint.plain());
        }
        if response.on_hover_text(tip).clicked() {
            self.clicked.set(Some(id));
        }
    }

    /// Where the game is stopped, the step buttons and the script's values.
    pub(super) fn strip_ui(&mut self, ui: &mut egui::Ui, height: f32) -> Option<Action> {
        // It keeps its place while the game runs on to the next stop.
        self.shown?;
        let mut chosen = None;
        let mut toggle = false;
        let shows_lua = self.shows_lua().is_some();
        let stop = self.stop.as_ref();
        ui_kit::inspector_card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                for ((action, label, tip), keys) in STEPS.iter().zip(&self.shortcuts) {
                    let button = ui
                        .add_enabled(
                            stop.is_some(),
                            egui::Button::new(label.plain()).shortcut_text(keys),
                        )
                        .on_hover_text(tip.plain().replace("{shortcut}", keys));
                    #[cfg(test)]
                    remember(ui, label.plain(), button.id);
                    if button.clicked() {
                        chosen = Some(*action);
                    }
                }
                let lua = ui
                    .add_enabled(
                        stop.is_some_and(|stop| stop.lua.is_some()),
                        egui::Button::selectable(shows_lua, Text::VisualScriptShowLua.plain()),
                    )
                    .on_hover_text(Text::VisualScriptShowLuaTip.plain());
                #[cfg(test)]
                remember(ui, "show-lua", lua.id);
                toggle = lua.clicked();
                ui.label(stop.map_or(Text::VisualScriptStepping.plain(), |stop| {
                    stop.location.as_str()
                }));
            });
            let Some(stop) = stop.filter(|s| !(s.variables.is_empty() && s.event.is_empty()))
            else {
                return;
            };
            ui.add_space(SPACE_XS);
            ui_kit::visible_scrollbar(
                ui,
                egui::ScrollArea::vertical()
                    .id_salt("values")
                    .max_height(height)
                    .min_scrolled_height(ROW_HEIGHT)
                    .auto_shrink([false, true]),
                |ui| {
                    ui.columns(2, |columns| {
                        for (ui, title, values) in columns
                            .iter_mut()
                            .zip([
                                (Text::VisualScriptVariables, &stop.variables),
                                (Text::VisualScriptEventValues, &stop.event),
                            ])
                            .map(|(ui, (title, values))| (ui, title, values))
                        {
                            if values.is_empty() {
                                continue;
                            }
                            ui_kit::section_title(ui, title.plain());
                            for (name, value) in values {
                                ui_kit::property_row(ui, name, |ui| {
                                    ui.add(egui::Label::new(value).truncate())
                                        .on_hover_text(value)
                                });
                            }
                        }
                    });
                },
            );
        });
        ui.add_space(SPACE_XS);
        if toggle {
            self.toggle_lua();
        }
        chosen
    }
}

/// The Lua with its line numbers; the stopped line is marked and in view.
pub(super) fn lua_ui(ui: &mut egui::Ui, text: &str, line: u32, height: f32, stop: Option<StopId>) {
    let lines: Vec<&str> = text.lines().collect();
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    let spacing = ui.spacing().item_spacing.y;
    let mut area = egui::ScrollArea::both()
        .id_salt("lua")
        .max_height(height)
        .min_scrolled_height(height.min(CONTROL_HEIGHT))
        .auto_shrink([false, true]);
    // Scroll to the line when the view opens and at each new stop.
    let seen = ui.scope_id().with("lua-line");
    let now = (stop, line);
    if ui.data(|data| data.get_temp::<(Option<StopId>, u32)>(seen)) != Some(now) {
        ui.data_mut(|data| data.insert_temp(seen, now));
        let above = (line.saturating_sub(1) as f32) * (row + spacing) - height / 2.0;
        area = area.vertical_scroll_offset(above.max(0.0));
    }
    let digits = lines.len().to_string().len();
    ui.scope(|ui| {
        ui.spacing_mut().scroll = egui::style::ScrollStyle {
            foreground_color: true,
            ..egui::style::ScrollStyle::solid()
        };
        area.show_rows(ui, row, lines.len(), |ui, rows| {
            for index in rows {
                let number = index as u32 + 1;
                let text = format!("{number:>digits$}  {}", lines[index]);
                let mut shown = egui::RichText::new(text).monospace();
                if number == line {
                    shown = shown.background_color(ui.visuals().selection.bg_fill);
                }
                ui.add(egui::Label::new(shown).extend());
            }
        });
    });
}

/// A value of a stop in the words of the dialog.
fn value_text(stop: &StopSnapshot, node: u32) -> String {
    match stop.nodes.get(node as usize) {
        Some(ValueNode::Nil) => Text::VisualScriptNone.plain().into(),
        Some(ValueNode::Boolean(value)) => value.to_string(),
        Some(ValueNode::Integer(value)) => value.to_string(),
        Some(ValueNode::Number(value)) => value.to_string(),
        Some(ValueNode::Text(value)) => format!("{value:?}"),
        Some(ValueNode::Object(name)) => name.clone(),
        Some(ValueNode::Table(entries)) => {
            let key = |index: u32| match stop.nodes.get(index as usize) {
                Some(ValueNode::Integer(key)) => Some(*key),
                _ => None,
            };
            let mut parts: Vec<(i64, String)> = entries
                .iter()
                .filter_map(|entry| Some((key(entry.key)?, value_text(stop, entry.value))))
                .collect();
            if parts.len() != entries.len() {
                return Text::DebuggerTableEntries
                    .plain()
                    .replace("{count}", &entries.len().to_string());
            }
            parts.sort_by_key(|(key, _)| *key);
            let parts: Vec<String> = parts.into_iter().map(|(_, value)| value).collect();
            parts.join(", ")
        }
        // The same table shown before in this stop.
        Some(ValueNode::Cycle) => stop
            .repeats
            .iter()
            .find(|(cycle, first)| *cycle == node && *first != node)
            .map_or_else(
                || Text::DebuggerCycle.plain().into(),
                |(_, first)| value_text(stop, *first),
            ),
        // A sound or a prefab, which the game names by itself.
        Some(ValueNode::Opaque(_)) => Text::VisualScriptAssigned.plain().into(),
        Some(ValueNode::Truncated) | None => Text::DebuggerOmitted.plain().into(),
    }
}

/// The script's variables in the file's order, and the values of the event
/// or function, from one frame of a stop.
#[allow(clippy::type_complexity)]
pub(in crate::scene_editor) fn values(
    stop: &StopSnapshot,
    frame: usize,
    variables: &[Variable],
) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let Some(frame) = stop.frames.get(frame) else {
        return Default::default();
    };
    let mut shown = Vec::new();
    let mut event: Vec<(String, String)> = Vec::new();
    for local in &frame.locals {
        if local.name == "v" {
            let mut node = local.node;
            if let Some((_, first)) = stop.repeats.iter().find(|(cycle, _)| *cycle == node) {
                node = *first;
            }
            let Some(ValueNode::Table(entries)) = stop.nodes.get(node as usize) else {
                continue;
            };
            shown = variables
                .iter()
                .map(|variable| {
                    let value = entries.iter().find(|entry| {
                        matches!(stop.nodes.get(entry.key as usize),
                            Some(ValueNode::Text(name)) if *name == variable.name)
                    });
                    let text = value.map_or_else(
                        || Text::VisualScriptNone.plain().into(),
                        |entry| value_text(stop, entry.value),
                    );
                    (variable.name.clone(), text)
                })
                .collect();
            continue;
        }
        let name = match local.name.as_str() {
            "other" => Text::VisualScriptOther.plain().to_owned(),
            "payload" => Text::VisualScriptPayload.plain().to_owned(),
            "event_name" => Text::VisualScriptEventName.plain().to_owned(),
            "dt" => Text::VisualScriptDeltaTime.plain().to_owned(),
            "current" => Text::VisualScriptCurrentObject.plain().to_owned(),
            name => match name.strip_prefix("in_") {
                Some(input) => input.to_owned(),
                None if name.strip_prefix("index").is_some_and(|depth| {
                    !depth.is_empty() && depth.bytes().all(|byte| byte.is_ascii_digit())
                }) =>
                {
                    Text::VisualScriptIndex.plain().to_owned()
                }
                None => continue,
            },
        };
        // An inner loop's value hides an outer one's.
        event.retain(|(known, _)| *known != name);
        event.push((name, value_text(stop, local.node)));
    }
    (shown, event)
}

impl ComponentWorkspace {
    /// What the open dialog shows of the current stop.
    pub(super) fn visual_script_stop(&self, editor: &Editor) -> Option<Stop> {
        let stop = self.runtime.debug_snapshot()?;
        let asset = |source: &str| self.debugger_asset(source) == editor.id;
        let hash = editor.debug.hash.as_deref();
        let here = asset(&stop.source_id);
        let place = |line| self.action_at(&editor.id, hash, line);
        // The first frame of this file that runs one of its actions.
        let frame = stop.frames.iter().position(|frame| {
            frame
                .source
                .as_deref()
                .and_then(|source| source.strip_prefix("@rot/"))
                .is_some_and(asset)
                && place(frame.line).is_some()
        });
        let current = !here || hash == Some(stop.source_hash.as_str());
        let frame = frame.filter(|_| current);
        let action = frame
            .and_then(|frame| place(stop.frames[frame].line))
            .map(|(_, action)| action.path.clone());
        let (variables, event) = match (&editor.draft, frame) {
            (Ok(_), Some(frame)) => {
                let (script, _) = place(stop.frames[frame].line)?;
                values(&stop, frame, &script.script.variables)
            }
            _ => Default::default(),
        };
        let lua = stop.line.and_then(|line| {
            let text = if here {
                editor.debug.text.clone().filter(|_| current)
            } else {
                self.stopped_text(&stop)
            };
            Some((text?, line))
        });
        Some(Stop {
            id: stop.stop,
            elsewhere: !here,
            location: self.debugger_location(&stop),
            action,
            variables,
            event,
            lua,
        })
    }

    /// The text of the Lua file a stop is in, while it is the text that runs.
    fn stopped_text(&self, stop: &StopSnapshot) -> Option<Arc<str>> {
        let id = self.debugger_asset(&stop.source_id);
        let assets = self.assets.as_ref();
        let text = assets
            .and_then(|assets| assets.ready_script(id))
            .or_else(|| {
                // A module is named by its path.
                let info = assets?.infos().find(|info| info.source == id)?;
                assets?.ready_script(&info.id)
            })
            .map(|(_, text)| Arc::clone(text))
            .or_else(|| {
                let scene = self.session.scene();
                let source = scene.sources.get(id)?;
                Some(source.text.as_str().into())
            })?;
        (rot_behavior::source_hash(&text) == stop.source_hash).then_some(text)
    }

    /// Set or remove the breakpoint whose mark was clicked.
    pub(super) fn click_action_mark(&mut self, editor: &mut Editor, ctx: &egui::Context) {
        let Some((action, change)) = editor.debug.take_click() else {
            return;
        };
        let hash = editor.debug.hash.clone();
        editor.debug.error = self
            .edit_action_breakpoint(&editor.id, hash.as_deref(), &action, change)
            .err();
        self.runtime.flush_editor_debugger(ctx);
        ctx.request_repaint();
    }
}
