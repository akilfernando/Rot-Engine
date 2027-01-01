//! The command palette (Ctrl+K): search every registered command and run it
//! (UX-STANDARDS §7, S-09).
use crate::strings::Text;
use crate::workspace::{Action, Workspace};
use eframe::egui;

/// A palette row the creator chose: a registered command, or a project
/// editor script by its index in the Tools menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    Action(Action),
    Tool(usize),
}

/// The project's editor scripts as the palette lists them: Tools names
/// and, at the same index, the keys shown beside each.
pub(super) struct Tools<'a> {
    pub names: &'a [String],
    pub shortcuts: &'a [String],
}

#[derive(Default)]
pub(super) struct Palette {
    query: String,
    selected: usize,
    opened: bool,
}

/// Commands whose label or stored name contains every word of the query.
pub(super) fn matches(query: &str) -> Vec<Action> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    Action::ALL
        .into_iter()
        .filter(|action| *action != Action::CommandPalette)
        .filter(|action| {
            let haystack = format!("{} {}", palette_label(*action), action.name()).to_lowercase();
            words.iter().all(|word| haystack.contains(word))
        })
        .collect()
}

/// Editor scripts whose "Tools: <name>" row contains every word of the query.
pub(super) fn matching_tools(query: &str, tools: &[String]) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    tools
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            let haystack = tool_label(name).to_lowercase();
            words.iter().all(|word| haystack.contains(word))
        })
        .map(|(index, _)| index)
        .collect()
}

fn tool_label(name: &str) -> String {
    Text::PaletteTool.plain().replace("{name}", name)
}

/// What the palette shows: menu labels that only make sense inside their
/// menu ("Default", "Cube") use the full command name instead.
pub(super) fn palette_label(action: Action) -> String {
    use Action::*;
    match action {
        #[cfg(any(target_os = "linux", windows))]
        ToggleAgent => action.name().to_owned(),
        LayoutDefault
        | LayoutSideBySide
        | ToggleHierarchy
        | ToggleInspector
        | ToggleAssets
        | ToggleConsole
        | ToggleProfiler
        | ToggleTimeline
        | ToggleScriptPanels
        | ToggleAudioMixer
        | ToggleAnimator
        | ToggleBehaviorTree
        | ToggleVersionControl
        | ToggleFrameDebugger
        | CreateCube
        | CreateSphere
        | CreateCapsule
        | CreateTriangularPrism
        | CreateCylinder
        | CreatePlane
        | CreateWater
        | CreateTerrain
        | CreateDecal
        | CreateRoad
        | CreateLight
        | CreateDirectionalLight
        | CreateSpotLight
        | CreateAreaLight
        | Front
        | Back
        | Left
        | Right
        | Top
        | Bottom
        | Isometric
        | FreeView => {
            let name = action.name();
            let mut chars = name.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
        _ => action.label().to_owned(),
    }
}

impl Palette {
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        workspace: &Workspace,
        tools: Tools<'_>,
        tools_enabled: bool,
        available: impl Fn(Action) -> bool,
        enabled: impl Fn(Action) -> bool,
    ) -> (Option<Run>, bool) {
        let mut found: Vec<Run> = matches(&self.query)
            .into_iter()
            .filter(|&action| available(action))
            .map(Run::Action)
            .collect();
        found.extend(
            matching_tools(&self.query, tools.names)
                .into_iter()
                .map(Run::Tool),
        );
        let enabled = |run: Run| match run {
            Run::Action(action) => enabled(action),
            Run::Tool(_) => tools_enabled,
        };
        self.selected = self.selected.min(found.len().saturating_sub(1));
        let (up, down, enter, escape) = ctx.input_mut(|input| {
            (
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            )
        });
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        if down && self.selected + 1 < found.len() {
            self.selected += 1;
        }
        let mut chosen = enter.then(|| found.get(self.selected).copied()).flatten();
        let width = (ctx.content_rect().width() - 48.0).clamp(240.0, 560.0);
        egui::Area::new(egui::Id::unique("rot_command_palette"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 72.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(width);
                    let search = ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .hint_text(Text::SearchCommands.plain())
                            .desired_width(f32::INFINITY),
                    );
                    if !self.opened {
                        search.request_focus();
                        self.opened = true;
                    }
                    if search.changed() {
                        self.selected = 0;
                    }
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            ui.with_layout(
                                egui::Layout::top_down_justified(egui::Align::Min),
                                |ui| {
                                    for (index, run) in found.iter().enumerate() {
                                        let (label, shortcut) = match *run {
                                            Run::Action(action) => (
                                                palette_label(action),
                                                workspace.shortcut_hint(action),
                                            ),
                                            Run::Tool(tool) => (
                                                tool_label(&tools.names[tool]),
                                                tools
                                                    .shortcuts
                                                    .get(tool)
                                                    .cloned()
                                                    .unwrap_or_default(),
                                            ),
                                        };
                                        let row = ui.add_enabled(
                                            enabled(*run),
                                            egui::Button::selectable(index == self.selected, label)
                                                .shortcut_text(shortcut),
                                        );
                                        if index == self.selected && (up || down) {
                                            row.scroll_to_me(None);
                                        }
                                        if row.clicked() {
                                            chosen = Some(*run);
                                        }
                                    }
                                    if found.is_empty() {
                                        ui.weak(crate::strings::Text::NoMatchingCommands.plain());
                                    }
                                },
                            );
                        });
                });
            });
        let chosen = chosen.filter(|&run| enabled(run));
        (chosen, !escape && chosen.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_finds_commands_by_any_word() {
        let all = matches("");
        for action in Action::ALL {
            assert!(
                action == Action::CommandPalette || all.contains(&action),
                "{action:?} missing from palette"
            );
        }
        assert!(matches("und").contains(&Action::Undo));
        assert!(matches("view iso").contains(&Action::Isometric));
    }

    #[test]
    fn palette_lists_editor_scripts_as_tools_rows() {
        let tools = ["Scatter Copies".to_owned(), "Align to Grid".to_owned()];
        assert_eq!(matching_tools("", &tools), [0, 1]);
        assert_eq!(matching_tools("tools scatter", &tools), [0]);
        assert_eq!(matching_tools("grid", &tools), [1]);
        assert!(matching_tools("undo", &tools).is_empty());
        assert_eq!(tool_label(&tools[0]), "Tools: Scatter Copies");
    }
}
