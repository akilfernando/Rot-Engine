use super::{provider_index, AgentPanel, Provider, NAME_CHARS};
use crate::{editor_theme, strings::Text, ui_kit as kit};
use eframe::egui;

pub(super) struct ModelDraft {
    provider: Provider,
    value: String,
    focused: bool,
}

impl AgentPanel {
    pub(super) fn model_override(&self, provider: Provider) -> Option<&str> {
        self.model_overrides
            .get(provider_index(provider))
            .and_then(Option::as_deref)
    }

    fn apply_model_override(&mut self, provider: Provider, value: &str) {
        if let Some(override_value) = self.model_overrides.get_mut(provider_index(provider)) {
            let value = value.trim();
            *override_value = (!value.is_empty()).then(|| value.to_owned());
        }
    }

    pub(super) fn open_model_dialog(&mut self, provider: Provider) {
        self.model_dialog = Some(ModelDraft {
            provider,
            value: self.model_override(provider).unwrap_or_default().to_owned(),
            focused: false,
        });
    }

    pub(in crate::scene_editor) fn model_dialog_open(&self) -> bool {
        self.model_dialog.is_some()
    }

    pub(in crate::scene_editor) fn show_model_dialog(
        &mut self,
        ctx: &egui::Context,
        available: bool,
    ) -> bool {
        let Some(mut draft) = self.model_dialog.take().filter(|_| available) else {
            return false;
        };
        let opening = !draft.focused;
        let edit_id = egui::Id::unique("agent_model_input");
        if opening {
            ctx.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(edit_id));
        }
        let modal = egui::Modal::new(egui::Id::unique("agent_model"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                let heading = Text::AgentModelTitle
                    .plain()
                    .replace("{provider}", draft.provider.label());
                kit::dialog_heading(ui, &heading);
                let label = ui.label(Text::Model.plain());
                let edit = ui
                    .add(
                        egui::TextEdit::singleline(&mut draft.value)
                            .id(edit_id)
                            .hint_text(Text::AgentModelDefault.plain())
                            .char_limit(NAME_CHARS),
                    )
                    .labelled_by(label.id)
                    .on_hover_text(Text::AgentModelDefaultHint.plain());
                if opening {
                    edit.request_focus();
                    draft.focused = true;
                }
                let enter = !opening
                    && (edit.has_focus() || edit.lost_focus())
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                let cancel = Text::ComponentCancel.plain();
                let apply = Text::AgentModelApply.plain();
                kit::dialog_footer(ui, &[cancel, apply], |ui| {
                    let cancel = kit::button(ui, cancel).clicked();
                    let apply = kit::primary_button(ui, apply).clicked();
                    (cancel, apply || enter)
                })
            });
        if modal.should_close() || modal.inner.0 {
            return true;
        }
        if modal.inner.1 {
            self.apply_model_override(draft.provider, &draft.value);
        } else {
            self.model_dialog = Some(draft);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_choices_are_local_to_each_provider() {
        let mut panel = AgentPanel::default();
        assert_eq!(panel.model_override(Provider::Codex), None);
        assert_eq!(panel.model_override(Provider::ClaudeCode), None);
        panel.apply_model_override(Provider::ClaudeCode, "  sonnet ");
        panel.apply_model_override(Provider::Codex, "gpt-example");
        assert_eq!(
            panel.model_override(Provider::ClaudeCode),
            cfg!(target_os = "linux").then_some("sonnet")
        );
        assert_eq!(panel.model_override(Provider::Codex), Some("gpt-example"));
        panel.apply_model_override(Provider::ClaudeCode, "  ");
        assert_eq!(panel.model_override(Provider::ClaudeCode), None);
        assert_eq!(panel.model_override(Provider::Codex), Some("gpt-example"));
        assert!(panel.take_request().is_none());
    }
}
