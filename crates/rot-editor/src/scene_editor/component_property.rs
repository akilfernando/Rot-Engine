use super::ComponentWorkspace;
use crate::scene_editor::component_field;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode, ScriptSourceKind};
use rot_scene::PropertyValue;

#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum Kind {
    Number,
    Bool,
    Vec3,
}

#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum AddChoice {
    Value(Kind),
    SoundCue,
}

pub(in crate::scene_editor) fn add_menu(
    ui: &mut egui::Ui,
    values_enabled: bool,
    cues_enabled: bool,
) -> Option<(AddChoice, egui::Id)> {
    let trigger = ui.add_enabled(
        values_enabled || cues_enabled,
        egui::Button::new(Text::ScriptAddProperty.plain()),
    );
    editor_theme::paint_focus_ring(ui, &trigger);
    if trigger.gained_focus() {
        trigger.scroll_to_me(None);
    }
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::ScriptAddProperty, trigger.id);
    let popup = egui::Popup::menu(&trigger).width(trigger.rect.width());
    let popup_id = popup.get_id();
    if !trigger.enabled() {
        egui::Popup::close_id(ui.ctx(), popup_id);
        return None;
    }
    let escape = popup.is_open() && ui.input(|input| input.key_pressed(egui::Key::Escape));
    let mut selected = None;
    popup.show(|ui| {
        for (label, choice, enabled) in [
            (Text::Number, AddChoice::Value(Kind::Number), values_enabled),
            (Text::Boolean, AddChoice::Value(Kind::Bool), values_enabled),
            (
                Text::ScriptVector3,
                AddChoice::Value(Kind::Vec3),
                values_enabled,
            ),
            (Text::ScriptSoundCue, AddChoice::SoundCue, cues_enabled),
        ] {
            let item = ui.add_enabled(enabled, egui::Button::new(label.plain()));
            editor_theme::paint_focus_ring(ui, &item);
            if item.clicked() {
                selected = Some(choice);
                ui.close();
            }
        }
    });
    if escape && !egui::Popup::is_id_open(ui.ctx(), popup_id) {
        trigger.request_focus();
    }
    selected.map(|choice| (choice, trigger.id))
}

impl Kind {
    pub(in crate::scene_editor) fn label(self) -> Text {
        match self {
            Self::Number => Text::ScriptNumberProperties,
            Self::Bool => Text::ScriptBooleanProperties,
            Self::Vec3 => Text::ScriptVectorProperties,
        }
    }

    pub(in crate::scene_editor) fn action(self, existing: bool) -> Text {
        match (self, existing) {
            (Self::Number, false) => Text::ScriptNumberAdd,
            (Self::Number, true) => Text::ScriptNumberEdit,
            (Self::Bool, false) => Text::ScriptBooleanAdd,
            (Self::Bool, true) => Text::ScriptBooleanEdit,
            (Self::Vec3, false) => Text::ScriptVectorAdd,
            (Self::Vec3, true) => Text::ScriptVectorEdit,
        }
    }

    pub(in crate::scene_editor) fn matches(self, value: &PropertyValue) -> bool {
        matches!(
            (self, value),
            (Self::Number, PropertyValue::Number(_))
                | (Self::Bool, PropertyValue::Bool(_))
                | (Self::Vec3, PropertyValue::Vec3(_))
        )
    }
}

pub(in crate::scene_editor) struct Request {
    pub component: String,
    pub name: Option<String>,
    pub kind: Kind,
}

pub(super) struct Draft {
    object: String,
    component: String,
    revision: u64,
    original: Option<String>,
    name: String,
    value: DraftValue,
    focus: bool,
    error: Option<String>,
}

#[derive(Clone, PartialEq)]
enum DraftValue {
    Number(String),
    Bool(bool),
    Vec3([String; 3]),
}

impl DraftValue {
    fn kind(&self) -> Kind {
        match self {
            Self::Number(_) => Kind::Number,
            Self::Bool(_) => Kind::Bool,
            Self::Vec3(_) => Kind::Vec3,
        }
    }
}

/// Change exactly one property without overwriting another property type.
pub(super) fn edit(
    object: &mut ObjectNode,
    component_id: &str,
    name: &str,
    kind: Kind,
    value: Option<PropertyValue>,
) -> Result<(), String> {
    debug_assert!(value.as_ref().is_none_or(|value| kind.matches(value)));
    rot_scene::validate_id(name).map_err(|error| error.to_string())?;
    let Some(Component::Script {
        binding,
        source_kind: Some(ScriptSourceKind::Asset),
        ..
    }) = object
        .components
        .iter_mut()
        .find(|component| component.id == component_id)
        .map(|component| &mut component.kind)
    else {
        return Err(Text::ScriptPropertySelectFileBacked.plain().into());
    };
    let prior = binding.properties.get(name);
    if prior.is_some_and(|value| !kind.matches(value)) {
        return Err(Text::ScriptPropertyNameTypeConflict
            .plain()
            .replace("{name}", &format!("{name:?}")));
    }
    if let Some(value) = value {
        value.validate().map_err(|error| error.to_string())?;
        if prior.is_none() && binding.properties.len() == rot_scene::MAX_PROPERTIES {
            return Err(Text::ScriptPropertyLimit
                .plain()
                .replace("{limit}", &rot_scene::MAX_PROPERTIES.to_string()));
        }
        binding.properties.insert(name.into(), value);
    } else {
        binding.properties.remove(name);
    }
    Ok(())
}

impl ComponentWorkspace {
    pub(super) fn begin_script_property(&mut self, request: Request) {
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return;
        }
        let Some(object) = self
            .inspected_index
            .map(|index| &self.session.scene().objects[index])
        else {
            return;
        };
        let Some(properties) = object
            .components
            .iter()
            .find(|item| item.id == request.component)
            .and_then(super::component_sound::sound_script)
        else {
            return;
        };
        let existing = request.name.as_ref().and_then(|name| properties.get(name));
        let value = match (request.kind, existing) {
            (Kind::Number, Some(PropertyValue::Number(value))) => {
                DraftValue::Number(value.to_string())
            }
            (Kind::Bool, Some(PropertyValue::Bool(value))) => DraftValue::Bool(*value),
            (Kind::Vec3, Some(PropertyValue::Vec3(value))) => {
                DraftValue::Vec3(value.map(|axis| axis.to_string()))
            }
            (Kind::Vec3, None) if request.name.is_none() => {
                DraftValue::Vec3(std::array::from_fn(|_| "0".into()))
            }
            (Kind::Number, None) if request.name.is_none() => DraftValue::Number("0".into()),
            (Kind::Bool, None) if request.name.is_none() => DraftValue::Bool(false),
            _ => return,
        };
        self.script_property = Some(Draft {
            object: object.id.clone(),
            component: request.component,
            revision: self.session.revision(),
            name: request.name.clone().unwrap_or_default(),
            original: request.name,
            value,
            focus: true,
            error: None,
        });
    }

    pub(super) fn defer_script_property_close(&mut self, ctx: &egui::Context) -> bool {
        let Some(draft) = self.script_property.as_mut() else {
            return false;
        };
        if !ctx.input(|input| input.viewport().close_requested()) {
            return false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        draft.error = Some(Text::ScriptPropertyClose.plain().into());
        true
    }

    pub(super) fn show_script_property(&mut self, ctx: &egui::Context) {
        let Some(mut draft) = self.script_property.take() else {
            return;
        };
        let creating = draft.original.is_none();
        let modal = egui::Modal::new(egui::Id::unique("script-property"));
        // Cancel the whole creation draft before a focused field handles Escape.
        if creating
            && ctx.memory(|memory| memory.top_modal_layer() == Some(modal.area.layer()))
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return;
        }
        let prior_name = draft.name.clone();
        let prior_value = draft.value.clone();
        let prior_focus = ctx.memory(|memory| memory.focused());
        let enter = !draft.focus && ctx.input(|input| input.key_pressed(egui::Key::Enter));
        let modal = modal
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 48.0).clamp(220.0, 410.0));
                ui.heading(draft.value.kind().action(!creating).plain());
                let label = ui.label(Text::ComponentName.plain());
                let name = component_field::text(ui, &mut draft.name, |edit| edit.char_limit(128))
                    .labelled_by(label.id);
                if std::mem::take(&mut draft.focus) {
                    name.request_focus();
                }
                let mut submit = prior_focus == Some(name.id) && name.lost_focus();
                match &mut draft.value {
                    DraftValue::Number(value) => {
                        let label = ui.label(Text::Value.plain());
                        let response =
                            component_field::text(ui, value, |edit| edit.char_limit(1024))
                                .labelled_by(label.id);
                        #[cfg(test)]
                        component_field::remember_test_field(ui, Text::Value, response.id);
                        submit |= prior_focus == Some(response.id) && response.lost_focus();
                    }
                    DraftValue::Vec3(values) => {
                        ui_kit::vector_row(ui, Text::Value.plain(), |ui, axis, width| {
                            let label = ui.label(["X", "Y", "Z"][axis]);
                            let response = component_field::text(ui, &mut values[axis], |edit| {
                                edit.char_limit(1024).desired_width(width)
                            })
                            .labelled_by(label.id);
                            submit |= prior_focus == Some(response.id) && response.lost_focus();
                        });
                    }
                    DraftValue::Bool(value) => {
                        ui.checkbox(value, Text::Value.plain());
                    }
                }
                if let Some(error) = &draft.error {
                    ui_kit::status_warning(ui, error);
                }
                ui.horizontal(|ui| {
                    let remove = !creating && ui.button(Text::Remove.plain()).clicked();
                    let done = ui
                        .button(
                            if creating {
                                Text::ComponentCancel
                            } else {
                                Text::ComponentCloseEditor
                            }
                            .plain(),
                        )
                        .clicked();
                    let create = creating
                        && (submit && enter
                            || editor_theme::primary_button(
                                ui,
                                draft.value.kind().action(false).plain(),
                            )
                            .clicked());
                    (remove, done, create)
                })
                .inner
            });
        let (remove, done, create) = modal.inner;
        let escape = modal.is_top_modal
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape || (creating && done) {
            return;
        }
        if create
            || remove
            || (!creating && (draft.name != prior_name || draft.value != prior_value))
        {
            match self.commit_script_property(&draft, remove) {
                Ok(()) => {
                    self.session.label_edit(draft.revision, draft.name.trim());
                    if creating || remove {
                        return;
                    }
                    // Read back the stored value so expressions such as +=1 cannot be reapplied
                    // when renaming this property or changing a different axis.
                    draft.name = draft.name.trim().to_owned();
                    draft.original = Some(draft.name.clone());
                    draft.revision = self.session.revision();
                    if let Some(value) = self
                        .session
                        .scene()
                        .objects
                        .iter()
                        .find(|object| object.id == draft.object)
                        .and_then(|object| {
                            object
                                .components
                                .iter()
                                .find(|item| item.id == draft.component)
                        })
                        .and_then(super::component_sound::sound_script)
                        .and_then(|properties| properties.get(&draft.name))
                    {
                        match value {
                            PropertyValue::Number(value) => {
                                draft.value = DraftValue::Number(value.to_string())
                            }
                            PropertyValue::Bool(value) => draft.value = DraftValue::Bool(*value),
                            PropertyValue::Vec3(value) => {
                                draft.value = DraftValue::Vec3(value.map(|axis| axis.to_string()))
                            }
                            _ => {}
                        }
                    }
                    draft.error = None;
                }
                Err(error) => {
                    if !creating {
                        draft.name = prior_name;
                        draft.value = prior_value;
                    }
                    draft.error = Some(error);
                }
            }
            ctx.request_repaint();
        }
        if !done {
            self.script_property = Some(draft);
        }
    }

    fn commit_script_property(&mut self, draft: &Draft, remove: bool) -> Result<(), String> {
        if draft.revision != self.session.revision() || self.ai_transition_pending() {
            return Err(Text::ScriptPropertyStale.plain().into());
        }
        let mut object = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == draft.object)
            .ok_or(Text::ScriptPropertyObjectUnavailable.plain())?
            .clone();
        let properties = object
            .components
            .iter()
            .find(|component| component.id == draft.component)
            .and_then(super::component_sound::sound_script)
            .ok_or(Text::ComponentScriptUnavailable.plain())?;
        let name = draft.name.trim();
        if !remove && draft.original.as_deref() != Some(name) && properties.contains_key(name) {
            return Err(Text::ScriptPropertyNameInUse
                .plain()
                .replace("{name}", &format!("{name:?}")));
        }
        let current = draft
            .original
            .as_ref()
            .and_then(|name| properties.get(name))
            .cloned();
        let kind = draft.value.kind();
        if let Some(original) = &draft.original {
            if remove || original != name {
                edit(&mut object, &draft.component, original, kind, None)?;
            }
        }
        if !remove {
            let value = match &draft.value {
                DraftValue::Number(input) => {
                    let prior = match current {
                        Some(PropertyValue::Number(value)) => Some(value),
                        _ => None,
                    };
                    PropertyValue::Number(
                        parse_number(input, prior).ok_or(Text::ScriptNumberInvalid.plain())?,
                    )
                }
                DraftValue::Vec3(values) => {
                    let prior = match current {
                        Some(PropertyValue::Vec3(value)) => value.map(Some),
                        _ => [None; 3],
                    };
                    let [Some(x), Some(y), Some(z)] =
                        std::array::from_fn(|axis| parse_number(&values[axis], prior[axis]))
                    else {
                        return Err(Text::ScriptVectorInvalid.plain().into());
                    };
                    PropertyValue::Vec3([x, y, z])
                }
                DraftValue::Bool(value) => PropertyValue::Bool(*value),
            };
            edit(&mut object, &draft.component, name, kind, Some(value))?;
        }
        let revision = self
            .session
            .put_object(draft.revision, object)
            .map_err(|error| error.to_string())?;
        if revision != draft.revision {
            self.refresh();
        }
        Ok(())
    }
}

fn parse_number(input: &str, current: Option<f64>) -> Option<f64> {
    input
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .or_else(|| ui_kit::eval_number(input, current))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use serde_json::json;

    #[test]
    fn script_vec3_draft_keyboard_shares_guarded_binding_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        for (index, object) in scene.objects.iter_mut().take(2).enumerate() {
            object.components.push(
                serde_json::from_value(json!({
                    "id":format!("drive-{index}"),"enabled":true,"type":"script","source_kind":"asset",
                    "binding":{"object_id":object.id,"enabled":true,"source_id":"shared-drive",
                        "properties":{"flag":{"type":"bool","value":false}}}
                }))
                .unwrap(),
            );
        }
        scene.save_new(&path).unwrap();
        let owner = scene.objects[0].id.clone();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.select(Some(owner.clone()));

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let frame = |editor: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960., 640.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.show_script_property(ui.ctx());
                },
            )
            .textures_delta
            .clear();
        };
        let key_with = |key, modifiers| {
            [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
        };
        let key = |key| key_with(key, egui::Modifiers::NONE).into();
        let type_text = |text: &str| vec![egui::Event::Text(text.into())];
        let begin = |editor: &mut ComponentWorkspace, name: Option<&str>| {
            editor.begin_script_property(Request {
                component: "drive-0".into(),
                name: name.map(str::to_owned),
                kind: Kind::Vec3,
            })
        };
        let vector = |editor: &ComponentWorkspace| {
            super::super::component_sound::sound_script(
                editor.session.scene().objects[0].components.last().unwrap(),
            )
            .unwrap()
            .get("offset")
            .cloned()
        };

        begin(&mut editor, None);
        frame(&mut editor, vec![]);
        frame(&mut editor, type_text("offset"));
        for input in ["-1.5", "2", "3.25"] {
            frame(&mut editor, key(egui::Key::Tab));
            frame(
                &mut editor,
                key_with(egui::Key::A, egui::Modifiers::COMMAND).into(),
            );
            frame(&mut editor, type_text(input));
        }
        frame(&mut editor, key(egui::Key::Enter));
        assert!(
            editor.script_property.is_none(),
            "{:?}",
            editor
                .script_property
                .as_ref()
                .and_then(|draft| draft.error.as_deref())
        );
        assert_eq!(vector(&editor), Some(PropertyValue::Vec3([-1.5, 2., 3.25])));
        assert_eq!(editor.session.revision(), 1);

        begin(&mut editor, Some("offset"));
        frame(&mut editor, vec![]);
        frame(&mut editor, key(egui::Key::Tab));
        frame(
            &mut editor,
            key_with(egui::Key::A, egui::Modifiers::COMMAND).into(),
        );
        frame(&mut editor, type_text("1e9999"));
        frame(&mut editor, key(egui::Key::Enter));
        assert!(editor.script_property.as_ref().unwrap().error.is_some());
        assert_eq!(editor.session.revision(), 1);
        frame(&mut editor, key(egui::Key::Escape));
        assert!(editor.script_property.is_none());

        let request = |revision: u64, name: &str, value| {
            json!({
                "expected_session_token":"session","expected_revision":revision.to_string(),"edits":[
                    {"operation":"set_script_vec3","object_id":owner,"component_id":"drive-0","name":name,"value":value}
                ]
            })
        };
        for (revision, name, value, code) in [
            (0, "offset", json!([0, 0, 0]), "stale_revision"),
            (1, "flag", json!(null), "invalid_arguments"),
            (1, "offset", json!([1, 2]), "invalid_arguments"),
            (1, "offset", json!([1, 2, true]), "invalid_arguments"),
        ] {
            let reply = editor.ai_command(
                "session",
                "scene_components_edit",
                &request(revision, name, value),
            );
            assert_eq!(reply["error"]["code"], code, "{reply}");
        }
        let reply = editor.ai_command(
            "session",
            "scene_components_edit",
            &request(1, "offset", json!([0, 0, 0])),
        );
        assert_eq!(reply["result"]["revision"], "2", "{reply}");
        assert_eq!(vector(&editor), Some(PropertyValue::Vec3([0.; 3])));
        let no_op = editor.ai_command(
            "session",
            "scene_components_edit",
            &request(2, "offset", json!([0, 0, 0])),
        );
        assert_eq!(no_op["result"]["changed"], false, "{no_op}");
        let removed = editor.ai_command(
            "session",
            "scene_components_edit",
            &request(2, "offset", json!(null)),
        );
        assert_eq!(removed["result"]["revision"], "3", "{removed}");
        assert_eq!(vector(&editor), None);
        editor.command(crate::workspace::Action::Undo);
        assert_eq!(vector(&editor), Some(PropertyValue::Vec3([0.; 3])));
        assert!(editor.save());
        let reopened =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        assert_eq!(vector(&reopened), Some(PropertyValue::Vec3([0.; 3])));
        assert_eq!(reopened.session.scene().objects[1], scene.objects[1]);
    }
}
