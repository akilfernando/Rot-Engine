//! Layout and keyboard interaction for the Visual Script dialog.

use super::{script_ui, Editor, Outcome};
use crate::ui_kit::tokens::{CONTROL_HEIGHT, SPACE_M, SPACE_XS, TEXT_DIALOG_TITLE, TEXT_TITLE};
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;

#[derive(Clone, Copy)]
enum Choice {
    Save,
    Cancel,
    Discard,
    OpenInCodeEditor,
    Reload,
}

impl Editor {
    pub(in crate::scene_editor) fn show(&mut self, ctx: &egui::Context) -> Option<Outcome> {
        let checked = self.check();
        let validation = checked.as_ref().and_then(|(_, error)| error.as_deref());
        let can_save = checked.is_some() && validation.is_none();
        // A focused field takes Enter to commit its text, and a focused
        // button takes Enter to press itself.
        let enter = self.opened
            && !egui::Popup::is_any_open(ctx)
            && ctx.memory(|memory| memory.focused().is_none())
            && ctx.input(|input| input.modifiers.is_none() && input.key_pressed(egui::Key::Enter));
        let first_frame = !std::mem::replace(&mut self.opened, true);
        let confirm = self.confirm;

        let frame = editor_theme::dialog_frame(ctx);
        let usable = ctx.content_rect().shrink(SPACE_M).size() - frame.total_margin().sum();
        let response = egui::Modal::new(egui::Id::unique("visual_script_editor"))
            .frame(frame)
            .show(ctx, |ui| {
                if self.saving {
                    ui.disable();
                }

                let width = usable.x.min(1120.0);
                ui.set_width(width);
                ui.set_max_height(usable.y);
                let top = ui.cursor().top();
                let title = ui.add(
                    egui::Label::new(
                        egui::RichText::new(&self.file).font(ui_kit::semibold(TEXT_DIALOG_TITLE)),
                    )
                    .wrap(),
                );
                #[cfg(test)]
                super::remember(ui, "title", title.id);
                let _ = title;
                ui.add_space(SPACE_XS);

                let message = self.save_error.as_deref().or(validation);
                if let Some(message) = message.filter(|_| !confirm) {
                    let color = ui_kit::colors(ui).error;
                    wrapped_message(
                        ui,
                        "validation",
                        usable.y * 0.2,
                        egui::RichText::new(message).color(color),
                    );
                }

                // The footer fits on one row at the supported window sizes.
                let body_height = usable.y - (ui.cursor().top() - top) - 2.0 * CONTROL_HEIGHT;
                if confirm {
                    let question = Text::VisualScriptSaveChanges
                        .plain()
                        .replace("{file}", &self.file);
                    wrapped_message(
                        ui,
                        "confirm",
                        body_height,
                        egui::RichText::new(question).font(ui_kit::semibold(TEXT_TITLE)),
                    );
                } else {
                    match &mut self.draft {
                        Ok(draft) => {
                            let scroll = egui::ScrollArea::both()
                                .id_salt("fields")
                                .max_width(width)
                                .max_height(body_height)
                                .auto_shrink([false, true])
                                .animated(false);
                            let scroll = if first_frame {
                                scroll.scroll_offset(egui::Vec2::ZERO)
                            } else {
                                scroll
                            };
                            let body = ui_kit::visible_scrollbar(ui, scroll, |ui| {
                                script_ui(
                                    ui,
                                    draft,
                                    first_frame,
                                    &self.inputs,
                                    &self.games,
                                    &self.owners,
                                );
                                reveal_focus(ui, &mut self.body_focus);
                            });
                            #[cfg(test)]
                            ui.data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::unique("visual-script-test").with("body"),
                                    (
                                        body.inner_rect,
                                        body.content_size,
                                        body.state.clamped_offset(),
                                    ),
                                );
                            });
                            let _ = body;
                        }
                        Err(error) => {
                            let title = Text::VisualScriptCannotOpen
                                .plain()
                                .replace("{file}", &self.file);
                            let color = ui_kit::colors(ui).error;
                            wrapped_message(
                                ui,
                                "parse-error",
                                body_height,
                                egui::RichText::new(format!("{title}\n{error}")).color(color),
                            );
                        }
                    }
                }
                footer(
                    ui,
                    self.draft.is_ok(),
                    can_save,
                    self.save_error.is_some(),
                    confirm,
                )
            });

        if self.saving {
            return None;
        }
        let escape = response.is_top_modal
            && !response.any_popup_open
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let choice = if escape {
            Some(Choice::Cancel)
        } else {
            response.inner.or(enter.then_some(if self.draft.is_ok() {
                Choice::Save
            } else {
                Choice::OpenInCodeEditor
            }))
        };
        let outcome = match choice? {
            Choice::Cancel if confirm => {
                self.confirm = false;
                return None;
            }
            Choice::Cancel => return self.request_close(),
            Choice::Discard => Outcome::Close,
            Choice::Reload => Outcome::Reload,
            Choice::OpenInCodeEditor => Outcome::OpenInCodeEditor,
            Choice::Save => {
                let (json, error) = checked?;
                if error.is_some() {
                    return None;
                }
                Outcome::Save(json)
            }
        };
        self.confirm = false;
        self.save_error = None;
        Some(outcome)
    }
}

fn wrapped_message(ui: &mut egui::Ui, id: &str, height: f32, text: egui::RichText) {
    ui_kit::visible_scrollbar(
        ui,
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(height)
            .auto_shrink([false, true]),
        |ui| {
            let response = ui.add(egui::Label::new(text).wrap().selectable(false));
            #[cfg(test)]
            super::remember(ui, id, response.id);
            let _ = response;
        },
    );
}

fn footer(
    ui: &mut egui::Ui,
    editable: bool,
    can_save: bool,
    has_save_error: bool,
    confirm: bool,
) -> Option<Choice> {
    let primary = if editable {
        (Choice::Save, Text::LabelSave)
    } else {
        (Choice::OpenInCodeEditor, Text::AssetOpenCodeEditor)
    };
    let cancel = (Choice::Cancel, Text::ComponentCancel);
    let actions: &[(Choice, Text)] = if confirm {
        &[
            (Choice::Discard, Text::VisualScriptDiscard),
            cancel,
            primary,
        ]
    } else if has_save_error {
        &[(Choice::Reload, Text::VisualScriptReload), cancel, primary]
    } else {
        &[cancel, primary]
    };
    let labels: Vec<_> = actions.iter().map(|(_, label)| label.plain()).collect();
    ui_kit::dialog_footer(ui, &labels, |ui| {
        let mut chosen = None;
        for &(choice, text) in actions {
            let button = ui
                .push_id(text.plain(), |ui| match choice {
                    Choice::Save => {
                        ui.add_enabled_ui(can_save, |ui| {
                            editor_theme::primary_button(ui, text.plain())
                        })
                        .inner
                    }
                    Choice::OpenInCodeEditor => editor_theme::primary_button(ui, text.plain()),
                    _ => ui_kit::button(ui, text.plain()),
                })
                .inner;
            #[cfg(test)]
            super::remember(
                ui,
                match choice {
                    Choice::Save => "save",
                    Choice::Cancel => "cancel",
                    Choice::Discard => "discard",
                    Choice::OpenInCodeEditor => "open-in-code-editor",
                    Choice::Reload => "reload",
                },
                button.id,
            );
            if button.clicked() {
                chosen = Some(choice);
            }
        }
        chosen
    })
}

fn reveal_focus(ui: &egui::Ui, previous: &mut Option<egui::Id>) {
    // Once the fields have drawn, egui has resolved forward Tab and can give
    // us the current rectangle even for a widget beyond both viewport edges.
    let focused = ui.memory(|memory| memory.focused());
    if focused == std::mem::replace(previous, focused) {
        return;
    }
    let Some(response) = focused.and_then(|id| ui.ctx().read_response(id)) else {
        return;
    };
    // Popups use their own layer. The footer is outside this scroll area
    // and its buttons always have a full hit area.
    if response.layer_id == ui.layer_id() && !response.interact_rect.contains_rect(response.rect) {
        ui.scroll_to_rect(response.rect, None);
    }
}
