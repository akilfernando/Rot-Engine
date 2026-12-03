//! The read-only Editor Scripts group on the Keyboard Shortcuts page. Its
//! rows come from the project's `Editor/` scripts, never from preferences:
//! a script's keys are edited in its file.
use super::Workspace;
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui;

/// One script that declares a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptShortcutRow {
    pub file: String,
    pub name: String,
    /// The keys as the page writes them.
    pub keys: String,
    /// What holds the keys when the script lost them.
    pub holder: Option<String>,
}

impl Workspace {
    /// Script shortcuts follow the built-in bindings' rules: nothing while
    /// a key is being captured, Preferences are open, the window lacks
    /// focus or a text field has it.
    pub fn script_shortcuts_live(&self, ctx: &egui::Context) -> bool {
        self.capture.is_none()
            && !self.settings_open
            && ctx.input(|input| input.focused)
            && !ctx.text_edit_focused()
    }

    pub(super) fn script_shortcuts_group(&self, ui: &mut egui::Ui, query: &str) {
        let rows: Vec<_> = self
            .script_shortcuts
            .iter()
            .filter(|row| query.is_empty() || row.name.to_lowercase().contains(query))
            .collect();
        if rows.is_empty() {
            return;
        }
        ui.add_space(ui_kit::tokens::SPACE_S);
        ui.strong(Text::EditorScriptShortcutsGroup.plain());
        for row in rows {
            ui.push_id(("script-shortcut", row.file.as_str()), |ui| {
                ui_kit::property_row(ui, &row.name, |ui| {
                    ui.add_enabled(
                        false,
                        egui::Button::new(row.keys.as_str()).min_size(egui::vec2(140.0, 0.0)),
                    )
                    .on_disabled_hover_text(
                        Text::EditorScriptShortcutTip
                            .plain()
                            .replace("{file}", &row.file),
                    );
                    if let Some(holder) = &row.holder {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            Text::EditorScriptShortcutHeld
                                .plain()
                                .replace("{holder}", holder),
                        );
                    }
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Action, SettingsPage};
    use super::*;

    #[test]
    fn the_shortcuts_page_lists_script_shortcuts_read_only_with_what_holds_them() {
        let ctx = egui::Context::default();
        let mut w = Workspace::detached();
        w.open_settings(SettingsPage::Shortcuts);
        w.script_shortcuts = vec![
            ScriptShortcutRow {
                file: "scatter_copies.lua".into(),
                name: "Scatter Copies".into(),
                keys: "Ctrl+Alt+S".into(),
                holder: None,
            },
            ScriptShortcutRow {
                file: "save_keys.lua".into(),
                name: "Save Keys".into(),
                keys: "Ctrl+Shift+S".into(),
                holder: Some(Action::SaveAs.label().into()),
            },
        ];
        let frame = |w: &mut Workspace| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 20000.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::Frame::new().show(ui, |ui| w.shortcuts_page(ui));
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let texts = frame(&mut w);
        let taken = format!("Taken by {}", Action::SaveAs.label());
        for text in [
            "Editor Scripts",
            "Scatter Copies",
            "Ctrl+Alt+S",
            "Save Keys",
            "Ctrl+Shift+S",
            taken.as_str(),
        ] {
            assert!(texts.iter().any(|shown| shown == text), "{text}");
        }
        // The rows are read-only: preferences never store script keys.
        let bindings = w.prefs.bindings.clone();
        assert!(!w.prefs.json().to_string().contains("scatter"));
        assert_eq!(w.prefs.bindings, bindings);
        // Search filters the group like the commands above it.
        w.shortcut_query = "scatter".into();
        let filtered = frame(&mut w);
        assert!(filtered.iter().any(|shown| shown == "Scatter Copies"));
        assert!(!filtered.iter().any(|shown| shown == "Save Keys"));
        w.shortcut_query = "redo".into();
        assert!(!frame(&mut w).iter().any(|shown| shown == "Editor Scripts"));
    }
}
