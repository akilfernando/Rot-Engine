//! The editor's message log, Console panel and toasts (UX-STANDARDS §3, §5, §6).
//!
//! Every message the editor shows lands here once: notices, errors, script
//! diagnostics (with file and line), import and build results, and engine
//! warnings from the `log` crate. The status bar shows the latest one; the
//! Console lists them all; toasts confirm what the creator just did.
use crate::scene_editor::script_assets::ProjectSource;
use crate::strings::Text;
use crate::ui_kit::tokens::*;
use eframe::egui::{self, RichText};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub(crate) const CAPACITY: usize = 2000;
const FAULT_MESSAGE_CHARS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    fn index(self) -> usize {
        self as usize
    }
    fn icon(self) -> &'static str {
        match self {
            Self::Info => "●",
            Self::Warning => "⚠",
            Self::Error => "×",
        }
    }
    fn color(self, ui: &egui::Ui) -> egui::Color32 {
        let palette = crate::editor_theme::colors(ui);
        match self {
            Self::Info => palette.secondary,
            Self::Warning => palette.warning,
            Self::Error => palette.error,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub path: String,
    pub line: u32,
    pub asset: Option<(String, String)>,
}

/// A project-backed Lua runtime fault captured with its Console row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScriptFault {
    pub(crate) document_epoch: u64,
    pub(crate) scene_id: String,
    pub(crate) source: ProjectSource,
    pub(crate) line: u32,
    pub(crate) message: String,
}

/// The fault identity borrowed from the runtime until a new row is logged.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScriptFaultOrigin<'a> {
    pub(crate) document_epoch: u64,
    pub(crate) scene_id: &'a str,
    pub(crate) source: &'a ProjectSource,
    pub(crate) line: u32,
}

impl ScriptFaultOrigin<'_> {
    fn capture(self, text: &str) -> ScriptFault {
        let mut characters = text.chars();
        let mut message: String = characters.by_ref().take(FAULT_MESSAGE_CHARS).collect();
        if characters.next().is_some() {
            message.pop();
            message.push('…');
        }
        ScriptFault {
            document_epoch: self.document_epoch,
            scene_id: self.scene_id.to_owned(),
            source: self.source.clone(),
            line: self.line,
            message,
        }
    }
}

impl ScriptFault {
    fn origin(&self) -> ScriptFaultOrigin<'_> {
        ScriptFaultOrigin {
            document_epoch: self.document_epoch,
            scene_id: &self.scene_id,
            source: &self.source,
            line: self.line,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub level: Level,
    pub source: &'static str,
    /// The full message. The list and status bar show its first line.
    pub text: String,
    /// Script source and line, for double-click to open.
    pub location: Option<Location>,
    pub(crate) fault: Option<Arc<ScriptFault>>,
    pub(crate) show_in_status: bool,
    /// Identical consecutive messages count up instead of repeating.
    pub repeats: u32,
}

impl Entry {
    fn same_message(&self, other: &Self) -> bool {
        self.text == other.text
            && self.level == other.level
            && self.location == other.location
            && self.fault == other.fault
            && self.show_in_status == other.show_in_status
    }

    pub fn summary(&self) -> &str {
        self.text
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim()
    }
}

/// Engine log records waiting for the Console (filled by the `log` backend).
static ENGINE_LOG: Mutex<Vec<(Level, String)>> = Mutex::new(Vec::new());

/// Called by the editor's `log` backend for warnings and errors.
pub fn engine_log(level: log::Level, text: String) {
    let level = if level == log::Level::Error {
        Level::Error
    } else {
        Level::Warning
    };
    if let Ok(mut queue) = ENGINE_LOG.lock() {
        if queue.len() < CAPACITY {
            queue.push((level, text));
        }
    }
}

#[derive(Default)]
struct Observation {
    text: String,
    location: Option<Location>,
    fault: Option<Arc<ScriptFault>>,
}

pub struct Console {
    entries: VecDeque<Entry>,
    counts: [usize; 3],
    /// The last text seen from each observed slot, so a message set once
    /// and kept on screen is logged once.
    observed: Vec<(&'static str, Observation)>,
    query: String,
    pub clear_on_play: bool,
    focus_query: bool,
    selected: Option<usize>,
    collapse: bool,
    hide: [bool; 3],
}

impl Default for Console {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            counts: [0; 3],
            observed: Vec::new(),
            selected: None,
            query: String::new(),
            clear_on_play: true,
            focus_query: false,
            collapse: false,
            hide: [false; 3],
        }
    }
}

/// What the creator asked for from the Console this frame.
pub enum Request {
    /// Open a script in the configured code editor at this line.
    OpenSource(Location),
    #[cfg(any(target_os = "linux", windows))]
    DraftInAgent(ScriptFault),
}

impl Console {
    pub fn push(&mut self, level: Level, source: &'static str, text: impl Into<String>) {
        self.push_entry(Entry {
            level,
            source,
            text: text.into(),
            location: None,
            fault: None,
            show_in_status: true,
            repeats: 1,
        });
    }

    pub fn push_entry(&mut self, entry: Entry) {
        if entry.text.trim().is_empty() {
            return;
        }
        if let Some(last) = self.entries.back_mut() {
            if last.source == entry.source && last.same_message(&entry) {
                last.repeats += 1;
                return;
            }
        }
        self.counts[entry.level.index()] += 1;
        if self.entries.len() == CAPACITY {
            if let Some(old) = self.entries.pop_front() {
                self.counts[old.level.index()] -= 1;
            }
            self.selected = self.selected.and_then(|index| index.checked_sub(1));
        }
        self.entries.push_back(entry);
    }

    /// Log `text` from `source` when it differs from what that slot showed
    /// last frame. Returns true when a new message was logged.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn observe(
        &mut self,
        slot: &'static str,
        source: &'static str,
        level: Level,
        text: &str,
    ) -> bool {
        self.observe_at(slot, source, level, text, None, None)
    }

    pub fn observe_at(
        &mut self,
        slot: &'static str,
        source: &'static str,
        level: Level,
        text: &str,
        location: Option<Location>,
        fault: Option<ScriptFaultOrigin<'_>>,
    ) -> bool {
        self.observe_message(slot, source, (level, text), location, fault, true)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub fn observe_console_only(
        &mut self,
        slot: &'static str,
        source: &'static str,
        level: Level,
        text: &str,
    ) {
        self.observe_message(slot, source, (level, text), None, None, false);
    }

    fn observe_message(
        &mut self,
        slot: &'static str,
        source: &'static str,
        (level, text): (Level, &str),
        location: Option<Location>,
        fault: Option<ScriptFaultOrigin<'_>>,
        show_in_status: bool,
    ) -> bool {
        let index = match self.observed.iter().position(|(name, _)| *name == slot) {
            Some(index) => index,
            None => {
                self.observed.push((slot, Observation::default()));
                self.observed.len() - 1
            }
        };
        let observed = &self.observed[index].1;
        if observed.text == text
            && observed.location == location
            && observed.fault.as_deref().map(ScriptFault::origin) == fault
        {
            return false;
        }
        let fault = fault.map(|origin| Arc::new(origin.capture(text)));
        self.observed[index].1 = Observation {
            text: text.to_owned(),
            location: location.clone(),
            fault: fault.clone(),
        };
        if text.trim().is_empty() {
            return false;
        }
        self.push_entry(Entry {
            level,
            source,
            text: text.to_owned(),
            location,
            fault,
            show_in_status,
            repeats: 1,
        });
        true
    }

    /// Move queued engine warnings and errors into the log.
    pub fn drain_engine_log(&mut self) {
        let records = match ENGINE_LOG.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return,
        };
        for (level, text) in records {
            self.push(level, "Engine", text);
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn latest(&self) -> Option<&Entry> {
        self.entries.back()
    }

    pub fn latest_status(&self) -> Option<&Entry> {
        self.entries.iter().rfind(|entry| entry.show_in_status)
    }

    pub fn count(&self, level: Level) -> usize {
        self.counts[level.index()]
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.counts = [0; 3];
        self.selected = None;
    }

    pub fn begin_play(&mut self) {
        if self.clear_on_play {
            self.clear();
        }
        if let Some((_, observed)) = self
            .observed
            .iter_mut()
            .find(|(slot, _)| *slot == "script_error")
        {
            *observed = Observation::default();
        }
    }

    pub fn search_shortcut(&mut self, ctx: &egui::Context) {
        self.focus_query |=
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::F));
    }

    /// The Console panel: toolbar, message list and the selected message.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Request> {
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if crate::ui_kit::button(ui, Text::Clear.plain())
                .on_hover_text(Text::ConsoleClearTip.plain())
                .clicked()
            {
                self.clear();
            }
            ui.toggle_value(&mut self.collapse, Text::ConsoleCollapse.plain())
                .on_hover_text(Text::ConsoleShowIdenticalMessagesOnce.plain());
            ui.checkbox(&mut self.clear_on_play, Text::ConsoleClearOnPlay.plain())
                .on_hover_text(Text::ConsoleClearOnPlayHint.plain());
            ui.separator();
            for level in [Level::Info, Level::Warning, Level::Error] {
                let mut shown = !self.hide[level.index()];
                let label = RichText::new(format!("{} {}", level.icon(), self.count(level)))
                    .color(level.color(ui));
                if ui
                    .toggle_value(&mut shown, label)
                    .on_hover_text(match level {
                        Level::Info => Text::ShowMessages.plain(),
                        Level::Warning => Text::ShowWarnings.plain(),
                        Level::Error => Text::ShowErrors.plain(),
                    })
                    .changed()
                {
                    self.hide[level.index()] = !shown;
                }
            }
            let id = ui.make_persistent_id("console_search");
            if std::mem::take(&mut self.focus_query) {
                ui.memory_mut(|memory| memory.request_focus(id));
            }
            let search = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(id)
                    .hint_text(Text::ConsoleSearch.plain())
                    .desired_width(120.0),
            );
            crate::ui_kit::name_control(
                &search,
                egui::Role::TextInput,
                Text::ConsoleSearch.plain(),
                Some(&self.query),
            );
            let search = search.on_hover_text(Text::ConsoleSearchTip.plain());
            if search.lost_focus()
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                && !self.query.is_empty()
            {
                self.query.clear();
                search.request_focus();
            }
        });
        ui.separator();
        let query = self.query.to_lowercase();
        let visible: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !self.hide[entry.level.index()])
            .filter(|(_, entry)| {
                query.is_empty()
                    || entry.text.to_lowercase().contains(&query)
                    || entry.source.to_lowercase().contains(&query)
                    || entry.location.as_ref().is_some_and(|location| {
                        format!("{}:{}", location.path, location.line)
                            .to_lowercase()
                            .contains(&query)
                    })
            })
            .filter(|(index, entry)| {
                // Collapse keeps the latest of each identical message.
                !self.collapse
                    || !self
                        .entries
                        .iter()
                        .skip(index + 1)
                        .any(|later| later.same_message(entry))
            })
            .map(|(index, _)| index)
            .collect();
        if visible.is_empty() {
            crate::ui_kit::empty_state(
                ui,
                if query.is_empty() {
                    Text::EmptyConsole
                } else {
                    Text::NoResults
                }
                .plain(),
                None,
            );
            return None;
        }
        let detail_height = (ui.available_height() * 0.55).max(ROW_HEIGHT * 3.0);
        let list_height = if self.selected.is_some() {
            (ui.available_height() - detail_height - SPACE_XS).max(ROW_HEIGHT)
        } else {
            ui.available_height()
        };
        let stripe = crate::ui_kit::list_stripe(ui);
        ui.scope(|ui| {
            // The virtual scroll stride and the actual dense rows must agree.
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical()
                .id_salt("console_list")
                .max_height(list_height)
                .min_scrolled_height(0.0)
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show_rows(ui, ROW_HEIGHT, visible.len(), |ui, rows| {
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                        for row in rows {
                            let index = visible[row];
                            let entry = &self.entries[index];
                            let repeats = if self.collapse {
                                self.entries
                                    .iter()
                                    .filter(|other| other.same_message(entry))
                                    .map(|other| other.repeats)
                                    .sum()
                            } else {
                                entry.repeats
                            };
                            let mut line = format!(
                                "{}  [{}] {}",
                                entry.level.icon(),
                                entry.source,
                                entry.summary()
                            );
                            if repeats > 1 {
                                line.push_str(&format!("  ×{repeats}"));
                            }
                            let selected = self.selected == Some(index);
                            let response = crate::ui_kit::striped_row(
                                ui,
                                (!selected && row % 2 == 1).then_some(stripe),
                                |ui| {
                                    ui.add(
                                        egui::Button::selectable(
                                            selected,
                                            RichText::new(line).color(
                                                if entry.level == Level::Info {
                                                    ui.visuals().text_color()
                                                } else {
                                                    entry.level.color(ui)
                                                },
                                            ),
                                        )
                                        .min_size(egui::vec2(0.0, ROW_HEIGHT))
                                        .truncate(),
                                    )
                                },
                            );
                            if response.clicked() {
                                self.selected = Some(index);
                                ui.ctx().request_repaint();
                            }
                            if response.double_clicked() {
                                if let Some(location) = &entry.location {
                                    request = Some(Request::OpenSource(location.clone()));
                                }
                            }
                            crate::editor_theme::paint_focus_ring(ui, &response);
                            if let Some(location) = &entry.location {
                                response.on_hover_text(Text::ConsoleOpenSourceRow.plain().replace(
                                    "{location}",
                                    &format!("{}:{}", location.path, location.line),
                                ));
                            }
                        }
                    });
                });
        });
        if let Some(entry) = self.selected.and_then(|index| self.entries.get(index)) {
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("console_detail")
                .max_height(detail_height)
                .min_scrolled_height(0.0)
                .show(ui, |ui| {
                    let mut text = entry.text.as_str();
                    if let Some(location) = &entry.location {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{}:{}", location.path, location.line));
                            if crate::ui_kit::button(ui, Text::ConsoleOpenSource.plain())
                                .on_hover_text(Text::ConsoleOpenSourceHint.plain())
                                .clicked()
                            {
                                request = Some(Request::OpenSource(location.clone()));
                            }
                            #[cfg(any(target_os = "linux", windows))]
                            if let Some(fault) = &entry.fault {
                                let draft =
                                    crate::ui_kit::button(ui, Text::ConsoleDraftInAgent.plain());
                                crate::editor_theme::paint_focus_ring(ui, &draft);
                                if draft.clicked() {
                                    request = Some(Request::DraftInAgent(fault.as_ref().clone()));
                                }
                            }
                        });
                    }
                    ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .align(egui::Align2::LEFT_TOP)
                            .desired_rows(1)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .interactive(true),
                    );
                });
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripes_follow_filtered_row_order_and_yield_to_selection() {
        let mut console = Console::default();
        console.push(Level::Info, "Editor", "Opened");
        console.push(Level::Warning, "Editor", "Hidden warning");
        console.push(Level::Error, "Editor", "Visible error");
        console.push(Level::Info, "Editor", "Saved");
        console.hide[Level::Warning.index()] = true;

        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let render = |console: &mut Console| {
            let mut stripe = egui::Color32::TRANSPARENT;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                stripe = crate::ui_kit::list_stripe(ui);
                console.ui(ui);
            });
            output.textures_delta.clear();
            let stripes = output.shapes.iter().filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == stripe => Some(rect.rect),
                _ => None,
            });
            let error = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text.contains("Visible error") => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                _ => None,
            });
            (stripes.collect::<Vec<_>>(), error.unwrap())
        };
        let (stripes, error) = render(&mut console);
        assert_eq!(stripes.len(), 1);
        assert!(stripes[0].contains(error));
        console.selected = Some(2);
        assert!(render(&mut console).0.is_empty());
    }

    /// Double-clicking a script error asks to open its file at its line.
    #[test]
    fn double_clicking_a_script_error_opens_its_location() {
        let mut console = Console::default();
        console.push_entry(Entry {
            level: Level::Error,
            source: "Script",
            text: "attempt to call a nil value".into(),
            location: Some(Location {
                path: "mover".into(),
                line: 12,
                asset: None,
            }),
            fault: None,
            show_in_status: true,
            repeats: 1,
        });
        let ctx = egui::Context::default();
        let mut request = None;
        let mut row = egui::Pos2::ZERO;
        for events in [vec![], vec![], vec!["click"], vec!["click"]] {
            let pointer = |pressed| egui::Event::PointerButton {
                pos: row,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let events = events
                .into_iter()
                .flat_map(|_| {
                    [
                        egui::Event::PointerMoved(row),
                        pointer(true),
                        pointer(false),
                    ]
                })
                .collect();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    time: Some(0.0),
                    ..Default::default()
                },
                |ui| {
                    if let Some(found) = console.ui(ui) {
                        request = Some(found);
                    }
                },
            );
            output.textures_delta.clear();
            row = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text)
                        if text.galley.job.text.contains("attempt to call") =>
                    {
                        Some(text.pos + text.galley.size() / 2.0)
                    }
                    _ => None,
                })
                .unwrap_or(row);
        }
        match request {
            Some(Request::OpenSource(location)) => {
                assert_eq!((location.path.as_str(), location.line), ("mover", 12));
            }
            _ => panic!("double-click must request the script location"),
        }
    }

    #[test]
    fn identical_script_logs_and_faults_keep_their_own_console_rows() {
        let mut console = Console::default();
        let source = ProjectSource {
            asset_id: "walk".into(),
            source: "Assets/Walk.lua".into(),
            accepted_hash: "f".repeat(64),
        };
        let message = "attempt to call a nil value";
        let location = Location {
            path: source.source.clone(),
            line: 23,
            asset: Some((source.asset_id.clone(), source.accepted_hash.clone())),
        };
        let origin = ScriptFaultOrigin {
            document_epoch: 4,
            scene_id: "basalt",
            source: &source,
            line: location.line,
        };
        let ordinary = Entry {
            level: Level::Error,
            source: "Script",
            text: message.into(),
            location: Some(location.clone()),
            fault: None,
            show_in_status: true,
            repeats: 1,
        };
        let observe_fault = |console: &mut Console, origin| {
            console.observe_at(
                "script_error",
                "Script",
                Level::Error,
                message,
                Some(location.clone()),
                Some(origin),
            )
        };
        console.push_entry(ordinary.clone());
        assert!(observe_fault(&mut console, origin));
        assert!(!observe_fault(&mut console, origin));
        console.push_entry(ordinary);
        assert!(observe_fault(
            &mut console,
            ScriptFaultOrigin {
                document_epoch: 5,
                ..origin
            }
        ));

        let rows: Vec<_> = console.entries().collect();
        assert_eq!(rows.len(), 4);
        assert!(rows[0].fault.is_none() && rows[2].fault.is_none());
        let captured = rows[1].fault.as_deref().unwrap();
        assert!(captured.origin() == origin);
        assert_eq!(captured.message, message);
        assert_eq!(rows[3].fault.as_deref().unwrap().document_epoch, 5);
        assert!(!rows[1].same_message(rows[2]));
        assert!(!rows[1].same_message(rows[3]));
    }

    #[test]
    fn observed_messages_are_logged_once_and_repeats_count_up() {
        let mut console = Console::default();
        assert!(console.observe("notice", "Editor", Level::Info, "Saved"));
        assert!(
            !console.observe("notice", "Editor", Level::Info, "Saved"),
            "unchanged"
        );
        assert!(
            !console.observe("notice", "Editor", Level::Info, ""),
            "cleared"
        );
        assert!(
            console.observe("notice", "Editor", Level::Info, "Saved"),
            "shown again"
        );
        assert_eq!(console.entries().count(), 1);
        assert_eq!(console.latest().unwrap().repeats, 2);
        console.observe("script", "Script", Level::Error, "boom");
        assert_eq!(console.count(Level::Error), 1);
        assert_eq!(console.count(Level::Info), 1);
        engine_log(log::Level::Warn, "adapter lost".into());
        console.drain_engine_log();
        assert_eq!(console.latest().unwrap().source, "Engine");
        assert_eq!(console.count(Level::Warning), 1);
        console.clear();
        assert_eq!(console.entries().count(), 0);
        assert_eq!(console.count(Level::Error), 0);
    }
}
