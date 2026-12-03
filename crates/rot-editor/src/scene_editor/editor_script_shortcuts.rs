//! Keyboard shortcuts that editor scripts declare with
//! `shortcut = "Ctrl+Alt+G"`. They live only in the scan result, never in
//! preferences. After each scan and each change to the built-in bindings
//! they are resolved again: a built-in binding always wins, and between two
//! scripts the first file by name wins. A losing script still runs from
//! Tools, and the Console says once what holds its keys.
//!
//! A pressed shortcut does what choosing the command from Tools does: it
//! queues the run, or opens the arguments dialog. A panel script that is
//! not in Tools opens Script Panels on itself.
use super::super::Pane;
use super::{ComponentWorkspace, EditorScripts, FOLDER};
use crate::console::Level;
use crate::strings::Text;
use crate::workspace::{Action, Binding, ScriptShortcutRow};
use eframe::egui;
use std::collections::HashSet;

/// A key with the modifiers the editor reads, as the built-in bindings
/// store them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Keys {
    pub key: egui::Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Keys {
    pub(super) fn of(shortcut: rot_behavior::EditorScriptShortcut) -> Option<Self> {
        Some(Self {
            key: egui::Key::from_name(shortcut.key)?,
            ctrl: shortcut.ctrl,
            alt: shortcut.alt,
            shift: shortcut.shift,
        })
    }

    fn held_by(self, binding: &Binding) -> bool {
        binding.key == Some(self.key)
            && binding.ctrl == self.ctrl
            && binding.alt == self.alt
            && binding.shift == self.shift
    }

    /// Consume a press of exactly these keys this frame. Key repeat does
    /// not run a script again.
    fn consume_press(self, ctx: &egui::Context) -> bool {
        ctx.input_mut(|input| {
            let mut consumed = false;
            input.events.retain(|event| {
                let matches = matches!(
                    event,
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if *key == self.key
                        && modifiers.ctrl == self.ctrl
                        && modifiers.alt == self.alt
                        && modifiers.shift == self.shift
                );
                consumed |= matches;
                !matches
            });
            consumed
        })
    }
}

/// What holds a script's keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Holder {
    Command(Action),
    /// An earlier script, by its index in the list resolved.
    Script(usize),
}

/// Resolve script shortcuts, given in file order, against the built-in
/// bindings. `None` means the script holds its keys.
pub(super) fn resolve(bindings: &[Binding], scripts: &[Keys]) -> Vec<Option<Holder>> {
    scripts
        .iter()
        .enumerate()
        .map(|(index, keys)| {
            bindings
                .iter()
                .find(|binding| keys.held_by(binding))
                .map(|binding| Holder::Command(binding.action))
                .or_else(|| {
                    scripts[..index]
                        .iter()
                        .position(|earlier| earlier == keys)
                        .map(Holder::Script)
                })
        })
        .collect()
}

struct Resolved {
    file: String,
    keys: Keys,
    text: String,
    holds: bool,
}

#[derive(Default)]
pub(super) struct Shortcuts {
    /// Scripts that declare a shortcut, in file order.
    resolved: Vec<Resolved>,
    /// A scan happened since the last resolution.
    pub(super) stale: bool,
    /// The built-in bindings last resolved against.
    bindings: Vec<Binding>,
    /// Losing (file, keys) pairs already reported.
    warned: HashSet<(String, String)>,
}

impl Shortcuts {
    pub(super) fn forget_warnings(&mut self) {
        self.warned.clear();
    }
}

impl EditorScripts {
    /// Resolve again after a scan or a change to the built-in bindings.
    /// Returns the settings page rows when they changed, and Console
    /// warnings for scripts that newly lost their keys.
    fn resolve_shortcuts(
        &mut self,
        bindings: &[Binding],
    ) -> Option<(Vec<ScriptShortcutRow>, Vec<String>)> {
        if !self.shortcuts.stale && self.shortcuts.bindings == bindings {
            return None;
        }
        let declared: Vec<_> = self
            .listed()
            .filter_map(|(entry, declaration)| {
                let shortcut = declaration.shortcut?;
                Some((
                    entry.file.clone(),
                    declaration.name.clone(),
                    shortcut.to_string(),
                    Keys::of(shortcut)?,
                ))
            })
            .collect();
        let keys: Vec<Keys> = declared.iter().map(|(.., keys)| *keys).collect();
        let holders = resolve(bindings, &keys);
        let mut rows = Vec::with_capacity(declared.len());
        let mut warnings = Vec::new();
        let mut losing = HashSet::new();
        self.shortcuts.resolved.clear();
        for ((file, name, text, keys), holder) in declared.iter().zip(&holders) {
            let holder = holder.map(|holder| match holder {
                Holder::Command(action) => action.label().trim_end_matches('…').to_owned(),
                Holder::Script(index) => {
                    format!("{} ({FOLDER}/{})", declared[index].1, declared[index].0)
                }
            });
            if let Some(holder) = &holder {
                let pair = (file.clone(), text.clone());
                if !self.shortcuts.warned.contains(&pair) {
                    warnings.push(
                        Text::EditorScriptShortcutTaken
                            .plain()
                            .replace("{file}", &format!("{FOLDER}/{file}"))
                            .replace("{keys}", text)
                            .replace("{holder}", holder)
                            .replace("{name}", name),
                    );
                }
                losing.insert(pair);
            }
            self.shortcuts.resolved.push(Resolved {
                file: file.clone(),
                keys: *keys,
                text: text.clone(),
                holds: holder.is_none(),
            });
            rows.push(ScriptShortcutRow {
                file: file.clone(),
                name: name.clone(),
                keys: text.clone(),
                holder,
            });
        }
        // A script that wins its keys back is reported again if it loses them.
        self.shortcuts.warned = losing;
        self.shortcuts.stale = false;
        self.shortcuts.bindings = bindings.to_vec();
        Some((rows, warnings))
    }

    /// The keys beside each Tools entry, in Tools order: empty for a script
    /// without a shortcut or whose keys another command holds.
    pub(in crate::scene_editor) fn tool_shortcuts(&self) -> Vec<String> {
        self.tools()
            .map(|(entry, _)| {
                self.shortcuts
                    .resolved
                    .iter()
                    .find(|resolved| resolved.holds && resolved.file == entry.file)
                    .map(|resolved| resolved.text.clone())
                    .unwrap_or_default()
            })
            .collect()
    }
}

impl ComponentWorkspace {
    /// Resolve script shortcuts if needed, then run the one pressed. Called
    /// where the built-in bindings are handled, after them, with the same
    /// `blocked`.
    pub(in crate::scene_editor) fn editor_script_shortcuts(
        &mut self,
        ctx: &egui::Context,
        blocked: bool,
    ) {
        if let Some((rows, warnings)) = self
            .editor_scripts
            .resolve_shortcuts(&self.workspace.prefs.bindings)
        {
            self.workspace.script_shortcuts = rows;
            for warning in warnings {
                self.console
                    .push(Level::Warning, Text::EditorScriptSource.plain(), warning);
            }
        }
        if blocked
            || self.editor_scripts.shortcuts.resolved.is_empty()
            || !self.workspace.script_shortcuts_live(ctx)
        {
            return;
        }
        let pressed = self
            .editor_scripts
            .shortcuts
            .resolved
            .iter()
            .find(|resolved| resolved.holds && resolved.keys.consume_press(ctx))
            .map(|resolved| resolved.file.clone());
        if let Some(file) = pressed {
            self.press_editor_script_shortcut(&file, ctx);
        }
    }

    /// Do what choosing the script from Tools does. When runs are refused,
    /// say why in the Console, as the disabled menu item does.
    fn press_editor_script_shortcut(&mut self, file: &str, ctx: &egui::Context) {
        let tool = self
            .editor_scripts
            .tools()
            .position(|(entry, _)| entry.file == file);
        match tool {
            Some(index) if self.editor_scripts_runnable() => self.choose_editor_script(index, ctx),
            Some(_) => {
                let reason = self
                    .editor_script_block()
                    .unwrap_or(Text::EditorScriptUnavailable.plain());
                self.console
                    .push(Level::Warning, Text::EditorScriptSource.plain(), reason);
            }
            None => {
                self.editor_scripts.panel.choose(file);
                self.show_pane(Pane::ScriptPanels, true);
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
#[path = "editor_script_shortcuts_tests.rs"]
mod tests;
