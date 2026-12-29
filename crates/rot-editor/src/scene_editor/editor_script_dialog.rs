//! The arguments dialog: **Tools → <command>…** asks for the values a script
//! declares in `arguments`, then runs it (UX-STANDARDS §5 Dialog, §7). The
//! fields are the Inspector's Script property widgets.
use super::super::component_declared_properties::{self, Edits, References};
use super::{Arguments, ComponentWorkspace, EditorScriptContext};
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_behavior::PropertyHints;
use rot_scene::PropertyValue;

pub(super) struct Draft {
    file: String,
    title: String,
    values: Arguments,
    /// The range or options each argument declares.
    hints: PropertyHints,
    /// Frames until focus moves to the first field. The dialog must first
    /// be the top modal layer, so no panel behind it takes the focus.
    focus: u8,
    /// Cancel and Run from the last frame. Enter on either is its click.
    buttons: Option<(egui::Id, egui::Id)>,
}

impl Draft {
    pub(super) fn new(
        file: String,
        title: String,
        values: Arguments,
        hints: PropertyHints,
    ) -> Self {
        Self {
            file,
            title,
            values,
            hints,
            focus: 2,
            buttons: None,
        }
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn editor_script_dialog_open(&self) -> bool {
        self.editor_scripts.dialog.is_some()
    }

    pub(in crate::scene_editor) fn show_editor_script_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.editor_scripts.dialog.take() else {
            return;
        };
        let modal = egui::Modal::new(egui::Id::unique("editor-script-arguments"));
        let top = ctx.memory(|memory| memory.top_modal_layer() == Some(modal.area.layer()));
        // An open reference picker takes Enter and Escape first.
        let keys = top && !egui::Popup::is_any_open(ctx);
        if keys
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            ctx.request_repaint();
            return;
        }
        let focused = ctx.memory(|memory| memory.focused());
        let on_button = focused.is_some_and(|id| {
            draft
                .buttons
                .is_some_and(|(cancel, run)| id == cancel || id == run)
        });
        let enter = keys && !on_button && ctx.input(|input| input.key_pressed(egui::Key::Enter));
        if enter && !ctx.text_edit_focused() {
            // A focused checkbox or picker would take Enter as its own click.
            ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        }
        if draft.focus == 2 {
            ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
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
        let response = modal
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(260.0, 440.0));
                ui.heading(&draft.title);
                ui.add_space(ui_kit::tokens::SPACE_S);
                if draft.focus == 1 {
                    ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::Next));
                }
                let height = (ctx.content_rect().height() - 160.0).max(120.0);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        let mut edits = Edits {
                            changed: false,
                            reveal: None,
                            sound: None,
                            dropped: Vec::new(),
                        };
                        // Room for the whole number while it is being typed.
                        ui.spacing_mut().interact_size.x = 64.0;
                        for (name, value) in &mut draft.values {
                            ui.push_id(("argument", name.as_str()), |ui| {
                                component_declared_properties::field(
                                    ui,
                                    name,
                                    value,
                                    draft.hints.get(name),
                                    &references,
                                    &mut edits,
                                );
                            });
                        }
                    });
                ui.add_space(ui_kit::tokens::SPACE_S);
                buttons(ui)
            });
        draft.focus = draft.focus.saturating_sub(1);
        if draft.focus > 0 {
            ctx.request_repaint();
        }
        let (cancel, run) = response.inner;
        draft.buttons = Some((cancel.id, run.id));
        if cancel.clicked() {
            return;
        }
        if run.clicked() || enter {
            let arguments: Arguments = draft
                .values
                .into_iter()
                .map(|(name, value)| (name, clamp(value)))
                .collect();
            self.editor_scripts
                .remembered
                .insert(draft.file.clone(), arguments.clone());
            self.queue_editor_script(draft.file, arguments, EditorScriptContext::default(), ctx);
            return;
        }
        self.editor_scripts.dialog = Some(draft);
    }

    #[cfg(test)]
    pub(super) fn editor_script_dialog_buttons(&self) -> Option<(egui::Id, egui::Id)> {
        self.editor_scripts.dialog.as_ref()?.buttons
    }

    #[cfg(test)]
    pub(super) fn editor_script_dialog_values(&self) -> Option<&Arguments> {
        Some(&self.editor_scripts.dialog.as_ref()?.values)
    }
}

/// Cancel, then the primary Run, at the bottom right. Tab reaches them in
/// that order.
fn buttons(ui: &mut egui::Ui) -> (egui::Response, egui::Response) {
    let width = |ui: &egui::Ui, text: Text| {
        let galley = ui.painter().layout_no_wrap(
            text.plain().to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            egui::Color32::PLACEHOLDER,
        );
        (galley.size().x + 2.0 * ui.spacing().button_padding.x).max(ui_kit::tokens::MIN_HIT)
    };
    ui.horizontal(|ui| {
        let used = width(ui, Text::ComponentCancel)
            + width(ui, Text::EditorScriptRun)
            + ui.spacing().item_spacing.x;
        ui.add_space((ui.available_width() - used).max(0.0));
        let cancel = ui_kit::button(ui, Text::ComponentCancel.plain());
        let run = editor_theme::primary_button(ui, Text::EditorScriptRun.plain());
        (cancel, run)
    })
    .inner
}

/// Hold a dialog value to the Script property limits, so the run accepts it.
pub(super) fn clamp(value: PropertyValue) -> PropertyValue {
    let text = |mut text: String| {
        let mut end = text.len().min(rot_scene::MAX_PROPERTY_TEXT_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text
    };
    let id = |id: Option<String>| id.filter(|id| rot_scene::validate_id(id).is_ok());
    match value {
        PropertyValue::Number(number) if !number.is_finite() => PropertyValue::Number(0.0),
        PropertyValue::Vec3(vector) => {
            PropertyValue::Vec3(vector.map(|axis| if axis.is_finite() { axis } else { 0.0 }))
        }
        PropertyValue::Text(value) => PropertyValue::Text(text(value)),
        PropertyValue::TextList(entries) => PropertyValue::TextList(
            entries
                .into_iter()
                .take(rot_scene::MAX_PROPERTY_LIST_ENTRIES)
                .map(text)
                .collect(),
        ),
        PropertyValue::NumberList(entries) => PropertyValue::NumberList(
            entries
                .into_iter()
                .take(rot_scene::MAX_PROPERTY_LIST_ENTRIES)
                .map(|entry| if entry.is_finite() { entry } else { 0.0 })
                .collect(),
        ),
        PropertyValue::ObjectList(entries) => PropertyValue::ObjectList(
            entries
                .into_iter()
                .take(rot_scene::MAX_PROPERTY_LIST_ENTRIES)
                .map(id)
                .collect(),
        ),
        PropertyValue::AssetList(entries) => PropertyValue::AssetList(
            entries
                .into_iter()
                .take(rot_scene::MAX_PROPERTY_LIST_ENTRIES)
                .map(id)
                .collect(),
        ),
        PropertyValue::PrefabList(entries) => PropertyValue::PrefabList(
            entries
                .into_iter()
                .take(rot_scene::MAX_PROPERTY_LIST_ENTRIES)
                .map(id)
                .collect(),
        ),
        PropertyValue::SceneList(entries) => PropertyValue::SceneList(
            entries
                .into_iter()
                .take(rot_scene::MAX_PROPERTY_LIST_ENTRIES)
                .map(|file| file.filter(|file| rot_scene::validate_scene_file(file).is_ok()))
                .collect(),
        ),
        PropertyValue::ObjectRef(value) => PropertyValue::ObjectRef(id(value)),
        PropertyValue::AssetRef(value) => PropertyValue::AssetRef(id(value)),
        PropertyValue::PrefabRef(value) => PropertyValue::PrefabRef(id(value)),
        PropertyValue::SceneRef(value) => PropertyValue::SceneRef(
            value.filter(|file| rot_scene::validate_scene_file(file).is_ok()),
        ),
        PropertyValue::SoundRef(mut sound) => {
            sound.asset_id = id(sound.asset_id);
            PropertyValue::SoundRef(sound)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_held_to_the_property_limits() {
        let long = "é".repeat(rot_scene::MAX_PROPERTY_TEXT_BYTES);
        let PropertyValue::Text(clamped) = clamp(PropertyValue::Text(long)) else {
            panic!("text stays text");
        };
        assert!(clamped.len() <= rot_scene::MAX_PROPERTY_TEXT_BYTES);
        assert!(PropertyValue::Text(clamped).validate().is_ok());
        let list = vec!["x".to_owned(); rot_scene::MAX_PROPERTY_LIST_ENTRIES + 3];
        assert!(clamp(PropertyValue::TextList(list)).validate().is_ok());
        assert_eq!(
            clamp(PropertyValue::Number(f64::INFINITY)),
            PropertyValue::Number(0.0)
        );
        assert_eq!(
            clamp(PropertyValue::ObjectRef(Some("not an id!".into()))),
            PropertyValue::ObjectRef(None)
        );
    }
}
