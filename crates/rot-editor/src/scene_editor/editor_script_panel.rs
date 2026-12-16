//! The Script Panels pane: an `Editor/` script that declares
//! `panel = { buttons = { "Refresh" } }` is a tool the creator keeps open
//! beside the scene, as Unity's EditorWindow or Unreal's Editor Utility
//! Widgets. The pane shows the chosen script's argument fields, its buttons
//! and the lines its last successful run reported.
//!
//! The pane only draws data. A button queues a run, which starts at the next
//! frame like every other script command, with the same Undo step and
//! rollback. Report text is displayed as plain text and never evaluated.
use super::super::component_declared_properties::{self, Edits, References};
use super::{dialog, Arguments, ComponentWorkspace, EditorScriptContext, EditorScripts, Run};
use crate::console::Level;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_behavior::{EditorScriptReportKind, EditorScriptReportLine};
use std::collections::HashMap;

/// What the pane remembers for this session.
#[derive(Default)]
pub(super) struct Panel {
    /// The chosen script's file in `Editor/`.
    choice: Option<String>,
    /// Each panel script's last report, by file.
    reports: HashMap<String, Report>,
    /// Successful runs so far, which a panel drawing reads to tell that the
    /// report changed.
    runs: u64,
    /// The last frame the pane was drawn. A gap means it has just been
    /// shown, which rereads the folder.
    shown_frame: Option<u64>,
    /// The ids of the controls drawn last frame, by label, for tests.
    #[cfg(test)]
    pub(super) drawn: HashMap<String, egui::Id>,
    /// The report lines drawn last frame, in order, for tests: a heading,
    /// row, separator or progress bar by kind, other lines by their text.
    #[cfg(test)]
    pub(super) order: Vec<String>,
}

#[derive(Default)]
struct Report {
    lines: Vec<EditorScriptReportLine>,
    /// Why the last run failed. The lines are those of the last success.
    error: Option<String>,
}

impl Panel {
    /// A successful run's report replaces the last one.
    pub(super) fn succeeded(&mut self, file: &str, lines: Vec<EditorScriptReportLine>) {
        self.runs += 1;
        self.reports
            .insert(file.to_owned(), Report { lines, error: None });
    }

    /// The count of successful runs and this file's last report lines.
    pub(super) fn report_lines(&self, file: &str) -> (u64, &[EditorScriptReportLine]) {
        let lines = self
            .reports
            .get(file)
            .map_or(&[][..], |report| report.lines.as_slice());
        (self.runs, lines)
    }

    /// A failed run keeps the last report and shows why it failed.
    pub(super) fn failed(&mut self, file: &str, message: String) {
        self.reports.entry(file.to_owned()).or_default().error = Some(message);
    }

    /// Show this script in the pane, as a shortcut of a panel script does.
    pub(super) fn choose(&mut self, file: &str) {
        self.choice = Some(file.to_owned());
    }

    #[cfg(test)]
    pub(super) fn choice(&self) -> Option<&str> {
        self.choice.as_deref()
    }

    #[cfg(test)]
    pub(super) fn report(&self, file: &str) -> Option<(Vec<String>, Option<&str>)> {
        let report = self.reports.get(file)?;
        Some((
            report.lines.iter().map(|line| line.text.clone()).collect(),
            report.error.as_deref(),
        ))
    }
}

impl EditorScripts {
    /// Files that declare `panel`, with their names, in folder order.
    fn panels(&self) -> Vec<(String, String)> {
        self.listed()
            .filter(|(_, declaration)| declaration.panel.is_some())
            .map(|(entry, declaration)| (entry.file.clone(), declaration.name.clone()))
            .collect()
    }

    /// After a rescan: a script that is gone, or no longer declares a
    /// panel, is no longer the choice and its report is dropped.
    pub(super) fn forget_missing_panels(&mut self) {
        let panels = self.panels();
        let present = |file: &String| panels.iter().any(|(listed, _)| listed == file);
        if self
            .panel
            .choice
            .as_ref()
            .is_some_and(|file| !present(file))
        {
            self.panel.choice = None;
        }
        self.panel.reports.retain(|file, _| present(file));
    }
}

impl ComponentWorkspace {
    /// Window → Script Panels. `blocked` disables the controls while a
    /// modal or a transform drag owns the editor.
    pub(in crate::scene_editor) fn script_panels_pane(&mut self, ui: &mut egui::Ui, blocked: bool) {
        let frame = ui.ctx().cumulative_frame_nr();
        let opened = self
            .editor_scripts
            .panel
            .shown_frame
            .is_none_or(|shown| frame > shown + 1);
        self.editor_scripts.panel.shown_frame = Some(frame);
        if opened {
            self.load_editor_scripts();
        }
        #[cfg(test)]
        self.editor_scripts.panel.drawn.clear();
        let panels = self.editor_scripts.panels();
        if panels.is_empty() {
            ui_kit::empty_state(ui, Text::ScriptPanelsEmpty.plain(), None);
            return;
        }
        let file = match &self.editor_scripts.panel.choice {
            Some(file) => file.clone(),
            None => panels[0].0.clone(),
        };
        self.editor_scripts.panel.choice = Some(file.clone());
        let Some((_, declaration)) = self.editor_scripts.by_file(&file) else {
            return;
        };
        let name = declaration.name.clone();
        let buttons = declaration
            .panel
            .as_ref()
            .map(|panel| panel.buttons.clone())
            .unwrap_or_default();
        let mut values = self.editor_scripts.arguments(&file, declaration);
        let hints = declaration.argument_hints.clone();
        let drawing = declaration.panel_draw;

        egui::ComboBox::from_id_salt("script-panels-choice")
            .selected_text(&name)
            .width(ui.available_width().min(280.0))
            .show_ui(ui, |ui| {
                for (listed, listed_name) in &panels {
                    if ui.selectable_label(*listed == file, listed_name).clicked() {
                        self.editor_scripts.panel.choice = Some(listed.clone());
                    }
                }
            });
        ui.add_space(ui_kit::tokens::SPACE_S);

        let pressed = ui
            .add_enabled_ui(!blocked, |ui| {
                self.panel_fields(ui, &mut values, &hints);
                self.panel_buttons(ui, &name, &buttons)
            })
            .inner;
        if !values.is_empty() {
            self.editor_scripts.remembered.insert(file.clone(), values);
        }
        if let Some(button) = pressed {
            self.queue_panel_run(file.clone(), button, ui.ctx());
        }
        if let Some(drawing) = drawing {
            ui.add_space(ui_kit::tokens::SPACE_S);
            self.panel_drawing(ui, &file, &name, drawing);
        }

        ui.add_space(ui_kit::tokens::SPACE_S);
        ui.separator();
        if let Some(id) = self.panel_report(ui, &file) {
            self.select_reported_object(id);
        }
    }

    /// The script's `arguments`, drawn with the Inspector's Script property
    /// widgets.
    fn panel_fields(
        &self,
        ui: &mut egui::Ui,
        values: &mut Arguments,
        hints: &rot_behavior::PropertyHints,
    ) {
        if values.is_empty() {
            return;
        }
        let references = References {
            revision: self.session.revision(),
            audio: &self.audio_settings,
            objects: &self.session.scene().objects,
            assets: self.assets.as_ref(),
            prefabs: &self.prefab_files,
            materials: &self.material_files,
            scenes: self.scene_files.files(),
        };
        let mut edits = Edits {
            changed: false,
            reveal: None,
            sound: None,
            dropped: Vec::new(),
        };
        ui.spacing_mut().interact_size.x = 64.0;
        for (name, value) in values.iter_mut() {
            ui.push_id(("script-panel-argument", name.as_str()), |ui| {
                component_declared_properties::field(
                    ui,
                    name,
                    value,
                    hints.get(name),
                    &references,
                    &mut edits,
                );
            });
        }
        ui.add_space(ui_kit::tokens::SPACE_XS);
    }

    /// One button per declared label, disabled with the reason scripts
    /// cannot run. Returns the pressed label.
    fn panel_buttons(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        buttons: &[String],
    ) -> Option<String> {
        let block = self.editor_script_block();
        let tip = Text::ScriptPanelsRunTip.plain().replace("{name}", name);
        let mut pressed = None;
        ui.horizontal_wrapped(|ui| {
            for label in buttons {
                let response = ui
                    .add_enabled_ui(block.is_none(), |ui| ui_kit::button(ui, label))
                    .inner;
                #[cfg(test)]
                self.editor_scripts
                    .panel
                    .drawn
                    .insert(label.clone(), response.id);
                let response = match block {
                    Some(reason) => response.on_disabled_hover_text(reason),
                    None => response.on_hover_text(&tip),
                };
                if response.clicked() {
                    pressed = Some(label.clone());
                }
            }
        });
        pressed
    }

    /// The last report as plain text, never evaluated. A line from
    /// `editor.report_object` is a link; returns the id of a clicked one.
    fn panel_report(&mut self, ui: &mut egui::Ui, file: &str) -> Option<String> {
        let mut clicked = None;
        let Some(report) = self.editor_scripts.panel.reports.get(file) else {
            ui.weak(Text::ScriptPanelsNoReport.plain());
            return None;
        };
        #[cfg(test)]
        let mut drawn = Vec::new();
        egui::ScrollArea::vertical()
            .id_salt("script-panels-report")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = ui_kit::tokens::SPACE_XXS;
                if let Some(error) = &report.error {
                    ui_kit::status_warning(ui, error);
                }
                for (index, line) in report.lines.iter().enumerate() {
                    ui.push_id(("script-panel-line", index), |ui| {
                        match (&line.kind, &line.object) {
                            (EditorScriptReportKind::Heading, _) => {
                                ui.add_space(ui_kit::tokens::SPACE_XS);
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(line.text.as_str()).strong(),
                                    )
                                    .selectable(true),
                                );
                                #[cfg(test)]
                                drawn.push((format!("heading:{}", line.text), ui.scope_id()));
                            }
                            (EditorScriptReportKind::Row { value }, _) => {
                                ui.horizontal(|ui| {
                                    // The labels form a left-aligned column.
                                    let label = ui.available_width() * 0.38;
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(label, ui.spacing().interact_size.y),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_min_width(label);
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(line.text.as_str()).weak(),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                    ui.add(egui::Label::new(value.as_str()).selectable(true));
                                });
                                #[cfg(test)]
                                drawn.push((format!("row:{}={value}", line.text), ui.scope_id()));
                            }
                            (EditorScriptReportKind::Separator, _) => {
                                ui.separator();
                                #[cfg(test)]
                                drawn.push(("separator".into(), ui.scope_id()));
                            }
                            (EditorScriptReportKind::Progress { fraction }, _) => {
                                let response =
                                    ui.add(egui::ProgressBar::new(*fraction as f32).text(format!(
                                        "{} {:.0}%",
                                        line.text,
                                        fraction * 100.0
                                    )));
                                #[cfg(test)]
                                drawn.push((format!("progress:{}", line.text), response.id));
                                let _ = response;
                            }
                            (EditorScriptReportKind::Text, Some(id)) => {
                                let response = ui.link(&line.text).on_hover_text(
                                    Text::ScriptPanelsSelect.plain().replace("{id}", id),
                                );
                                #[cfg(test)]
                                drawn.push((line.text.clone(), response.id));
                                if response.clicked() {
                                    clicked = Some(id.clone());
                                }
                            }
                            (EditorScriptReportKind::Text, None) => {
                                ui.add(egui::Label::new(line.text.as_str()).selectable(true));
                                #[cfg(test)]
                                drawn.push((format!("text:{}", line.text), ui.scope_id()));
                            }
                        }
                    });
                }
            });
        #[cfg(test)]
        {
            self.editor_scripts.panel.order =
                drawn.iter().map(|(label, _)| label.clone()).collect();
            self.editor_scripts.panel.drawn.extend(drawn);
        }
        clicked
    }

    fn queue_panel_run(&mut self, file: String, button: String, ctx: &egui::Context) {
        let Some((_, declaration)) = self.editor_scripts.by_file(&file) else {
            return;
        };
        let arguments: Arguments = self
            .editor_scripts
            .arguments(&file, declaration)
            .into_iter()
            .map(|(name, value)| (name, dialog::clamp(value)))
            .collect();
        self.editor_scripts.queued = Some(Run {
            file,
            arguments,
            context: EditorScriptContext {
                object: None,
                button: Some(button),
            },
            panel: true,
            handle: None,
        });
        ctx.request_repaint();
    }

    /// A report row names an object: select it, or say it is gone.
    fn select_reported_object(&mut self, id: String) {
        if self
            .session
            .scene()
            .objects
            .iter()
            .any(|object| object.id == id)
        {
            self.select(Some(id));
        } else {
            self.console.push(
                Level::Warning,
                Text::EditorScriptSource.plain(),
                Text::ScriptPanelsGone.plain().replace("{id}", &id),
            );
        }
    }
}

#[cfg(test)]
#[path = "editor_script_panel_tests.rs"]
mod tests;
