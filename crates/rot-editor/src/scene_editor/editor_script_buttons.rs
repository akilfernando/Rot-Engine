//! Inspector buttons from editor scripts: a script that declares
//! `inspector = { script = "door.lua", buttons = { "Open" } }` puts a row of
//! buttons under the fields of every Script using `door.lua`. A click runs
//! the script with that object as `context.object`.
use super::EditorScripts;
use crate::{strings::Text, ui_kit};
use eframe::egui;

/// What the Inspector needs to draw the buttons this frame.
pub(in crate::scene_editor) struct Buttons<'a> {
    scripts: &'a EditorScripts,
    /// Why the buttons are disabled, or None when scripts can run.
    blocked: Option<&'a str>,
}

impl<'a> Buttons<'a> {
    pub(in crate::scene_editor) fn new(
        scripts: &'a EditorScripts,
        blocked: Option<&'a str>,
    ) -> Self {
        Self { scripts, blocked }
    }

    /// The scripts, for their Inspector drawings.
    pub(in crate::scene_editor) fn scripts(&self) -> &'a EditorScripts {
        self.scripts
    }
}

/// A button the creator clicked.
pub(in crate::scene_editor) struct Click {
    pub(super) file: String,
    pub(super) object: String,
    pub(super) button: String,
}

/// Whether `inspector.script` names the Script file at `source`, a path in
/// the project such as `Assets/Doors/door.lua`.
pub(in crate::scene_editor) fn names(script: &str, source: &str) -> bool {
    source == script
        || source
            .strip_suffix(script)
            .is_some_and(|folder| folder.ends_with('/'))
}

/// Draw the rows for a Script whose file is at `source` on `object`.
pub(in crate::scene_editor) fn show(
    ui: &mut egui::Ui,
    buttons: &Buttons<'_>,
    source: &str,
    object: &str,
) -> Option<Click> {
    let mut click = None;
    for (entry, declaration) in buttons.scripts.listed() {
        // A script with only an Inspector drawing has no buttons.
        let Some(inspector) = declaration
            .inspector
            .as_ref()
            .filter(|inspector| !inspector.buttons.is_empty() && names(&inspector.script, source))
        else {
            continue;
        };
        let tip = Text::EditorScriptButtonTip
            .plain()
            .replace("{name}", &declaration.name);
        ui.push_id(("editor-script-buttons", &entry.file), |ui| {
            ui_kit::property_row(ui, &declaration.name, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for label in &inspector.buttons {
                        let response = ui
                            .add_enabled_ui(buttons.blocked.is_none(), |ui| {
                                ui_kit::button(ui, label)
                            })
                            .inner;
                        #[cfg(test)]
                        if inspector.buttons.first() == Some(label) {
                            crate::scene_editor::component_field::remember_test_field(
                                ui,
                                Text::EditorScriptButtonTip,
                                response.id,
                            );
                        }
                        let response = match buttons.blocked {
                            Some(reason) => response.on_disabled_hover_text(reason),
                            None => response.on_hover_text(&tip),
                        };
                        if response.clicked() {
                            click = Some(Click {
                                file: entry.file.clone(),
                                object: object.to_owned(),
                                button: label.clone(),
                            });
                        }
                    }
                });
            });
        });
    }
    click
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_script_name_matches_the_file_or_a_path_ending_in_it() {
        use super::names;
        assert!(names("door.lua", "door.lua"));
        assert!(names("door.lua", "Assets/door.lua"));
        assert!(names("Doors/door.lua", "Assets/Doors/door.lua"));
        assert!(!names("door.lua", "Assets/backdoor.lua"));
        assert!(!names("door.lua", "Assets/door.lua.bak"));
    }
}
