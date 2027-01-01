use super::*;
use rot_scene::game_ui::{UiInputContentType, UiInputLineType, UiOverride};

#[path = "lua_game_ui_dropdown.rs"]
mod dropdown;
#[path = "lua_game_ui_rect.rs"]
mod rect;

struct UiHandle {
    session: Weak<ObjectSession>,
    owner: String,
    id: String,
}

impl UiHandle {
    fn kind<'a>(&self, snapshot: &'a CallbackSnapshot) -> Option<&'a Component> {
        if !snapshot.owns(&self.session) {
            return None;
        }
        let owner = *snapshot.lookup.ids.get(&self.owner)?;
        snapshot.lookup.scene.objects[owner]
            .components
            .iter()
            .find(|component| component.id == self.id)
            .map(|component| &component.kind)
    }

    fn change(&self, snapshot: &CallbackSnapshot, apply: impl FnOnce(&mut UiOverride)) {
        let mut writes = snapshot.writes.borrow_mut();
        apply(writes.ui.entry(self.id.clone()).or_default());
        snapshot.writes_dirty.set(true);
    }

    /// `color` on a Text or Image: its RGBA after the last tick, `nil` when
    /// the component is gone.
    fn color(&self, lua: &Lua) -> mlua::Result<Option<Table>> {
        let snapshot = current_callback(lua)?;
        let authored = match self.kind(&snapshot) {
            Some(Component::UiText(value)) => value.color,
            Some(Component::UiImage(value)) => value.color,
            _ => return Ok(None),
        };
        let rgba = snapshot
            .visual_overrides
            .ui
            .get(&self.id)
            .and_then(|entry| entry.color)
            .unwrap_or(authored);
        lua.create_sequence_from(rgba.map(f64::from)).map(Some)
    }

    fn set_color(&self, lua: &Lua, color: Table) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        let alpha = match self.kind(&snapshot) {
            Some(Component::UiText(value)) => value.color[3],
            Some(Component::UiImage(value)) => value.color[3],
            _ => {
                return Err(mlua::Error::runtime(
                    "set_color requires a live UI component",
                ))
            }
        };
        let staged = snapshot.writes.borrow();
        let alpha = staged
            .ui
            .get(&self.id)
            .and_then(|entry| entry.color)
            .or_else(|| {
                snapshot
                    .visual_overrides
                    .ui
                    .get(&self.id)
                    .and_then(|entry| entry.color)
            })
            .map_or(alpha, |color| color[3]);
        drop(staged);
        let color = read_color4(&color, alpha)?;
        self.change(&snapshot, |entry| entry.color = Some(color));
        Ok(())
    }

    /// `set_screen_position(x, y)` on a Text or Image: centre its object on
    /// a pixel of the Game content, as `Camera:world_to_screen` returns.
    fn set_screen_position(&self, lua: &Lua, x: Value, y: Value) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        if !matches!(
            self.kind(&snapshot),
            Some(Component::UiText(_) | Component::UiImage(_))
        ) {
            return Err(mlua::Error::runtime(
                "set_screen_position requires a live UI Text or Image component",
            ));
        }
        let number = |value: &Value| {
            match value {
                Value::Integer(value) => Some(*value as f64),
                Value::Number(value) => Some(*value),
                _ => None,
            }
            .filter(|value| value.is_finite() && value.abs() <= 1.0e6)
        };
        let (Some(x), Some(y)) = (number(&x), number(&y)) else {
            return Err(mlua::Error::runtime(
                "set_screen_position requires pixel coordinates x, y within 1000000",
            ));
        };
        self.change(&snapshot, |entry| {
            entry.position = Some([x as f32, y as f32])
        });
        Ok(())
    }
}

pub(super) fn component(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    kind: &[u8],
    requested: Option<LuaString>,
) -> mlua::Result<Option<AnyUserData>> {
    let object = &snapshot.lookup.scene.objects[owner];
    let requested = requested.as_ref().map(LuaString::to_str).transpose()?;

    let component = object.components.iter().find(|component| {
        requested
            .as_ref()
            .is_none_or(|id| id.as_ref() == component.id)
            && matches!(
                (kind, &component.kind),
                (b"UiText", Component::UiText(_))
                    | (b"UiImage", Component::UiImage(_))
                    | (b"UiButton", Component::UiButton(_))
                    | (b"UiSlider", Component::UiSlider(_))
                    | (b"UiToggle", Component::UiToggle(_))
                    | (b"UiInputField", Component::UiInputField(_))
                    | (b"UiLayout", Component::UiLayout(_))
                    | (b"UiDropdown", Component::UiDropdown(_))
                    | (b"UiRect", Component::UiRect(_))
            )
    });
    component
        .map(|component| {
            let handle = UiHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                owner: object.id.clone(),
                id: component.id.clone(),
            };
            match kind {
                b"UiText" => lua.create_userdata(UiTextHandle(handle)),
                b"UiImage" => lua.create_userdata(UiImageHandle(handle)),
                b"UiSlider" => lua.create_userdata(UiSliderHandle(handle)),
                b"UiToggle" => lua.create_userdata(UiToggleHandle(handle)),
                b"UiInputField" => lua.create_userdata(UiInputFieldHandle(handle)),
                b"UiLayout" => lua.create_userdata(UiLayoutHandle(handle)),
                b"UiDropdown" => lua.create_userdata(dropdown::UiDropdownHandle(handle)),
                b"UiRect" => lua.create_userdata(rect::UiRectHandle(handle)),
                _ => lua.create_userdata(UiButtonHandle(handle)),
            }
        })
        .transpose()
}

pub(super) struct UiButtonHandle(UiHandle);
impl UserData for UiButtonHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("interactable", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(Component::UiButton(button)) = handle.0.kind(&snapshot) else {
                return Err(mlua::Error::runtime("Button is unavailable"));
            };
            Ok(snapshot
                .visual_overrides
                .ui
                .get(&handle.0.id)
                .and_then(|change| change.interactable)
                .unwrap_or(button.interactable))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_interactable", |lua, handle, interactable: bool| {
            let snapshot = current_callback(lua)?;
            if !matches!(handle.0.kind(&snapshot), Some(Component::UiButton(_))) {
                return Err(mlua::Error::runtime("Button is unavailable"));
            }
            handle
                .0
                .change(&snapshot, |entry| entry.interactable = Some(interactable));
            Ok(())
        });
    }
}

pub(super) struct UiSliderHandle(UiHandle);

impl UiSliderHandle {
    fn slider<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> mlua::Result<&'a rot_scene::game_ui::UiSlider> {
        match self.0.kind(snapshot) {
            Some(Component::UiSlider(slider)) => Ok(slider),
            _ => Err(mlua::Error::runtime("Slider is unavailable")),
        }
    }

    /// A value staged in this callback, else the Play value, else the authored one.
    fn current<T>(
        &self,
        snapshot: &CallbackSnapshot,
        field: impl Fn(&UiOverride) -> Option<T>,
    ) -> Option<T> {
        let staged = snapshot.writes.borrow();
        staged.ui.get(&self.0.id).and_then(&field).or_else(|| {
            snapshot
                .visual_overrides
                .ui
                .get(&self.0.id)
                .and_then(&field)
        })
    }
}

impl UserData for UiSliderHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("value", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let slider = handle.slider(&snapshot)?;
            let value = handle
                .current(&snapshot, |entry| entry.value)
                .unwrap_or(slider.value);
            Ok(f64::from(slider.clamp(value)))
        });
        fields.add_field_method_get("min_value", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(f64::from(handle.slider(&snapshot)?.min_value))
        });
        fields.add_field_method_get("max_value", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(f64::from(handle.slider(&snapshot)?.max_value))
        });
        fields.add_field_method_get("interactable", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let slider = handle.slider(&snapshot)?;
            Ok(handle
                .current(&snapshot, |entry| entry.interactable)
                .unwrap_or(slider.interactable))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_value", |lua, handle, value: f64| {
            let snapshot = current_callback(lua)?;
            let slider = handle.slider(&snapshot)?;
            if !value.is_finite() {
                return Err(mlua::Error::runtime("Slider value must be a finite number"));
            }
            let value = slider.clamp(value as f32);
            handle
                .0
                .change(&snapshot, |entry| entry.value = Some(value));
            Ok(())
        });
        methods.add_method("set_interactable", |lua, handle, interactable: bool| {
            let snapshot = current_callback(lua)?;
            handle.slider(&snapshot)?;
            handle
                .0
                .change(&snapshot, |entry| entry.interactable = Some(interactable));
            Ok(())
        });
    }
}

pub(super) struct UiToggleHandle(UiHandle);

impl UiToggleHandle {
    fn toggle<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> mlua::Result<&'a rot_scene::game_ui::UiToggle> {
        match self.0.kind(snapshot) {
            Some(Component::UiToggle(toggle)) => Ok(toggle),
            _ => Err(mlua::Error::runtime("Toggle is unavailable")),
        }
    }

    /// A value staged in this callback, else the Play value, else the authored one.
    fn current<T>(
        &self,
        snapshot: &CallbackSnapshot,
        field: impl Fn(&UiOverride) -> Option<T>,
    ) -> Option<T> {
        let staged = snapshot.writes.borrow();
        staged.ui.get(&self.0.id).and_then(&field).or_else(|| {
            snapshot
                .visual_overrides
                .ui
                .get(&self.0.id)
                .and_then(&field)
        })
    }
}

impl UserData for UiToggleHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("group", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.toggle(&snapshot)?.group.clone())
        });
        fields.add_field_method_get("is_on", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let toggle = handle.toggle(&snapshot)?;
            Ok(handle
                .current(&snapshot, |entry| entry.value)
                .map_or(toggle.is_on, |value| value >= 0.5))
        });
        fields.add_field_method_get("interactable", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let toggle = handle.toggle(&snapshot)?;
            Ok(handle
                .current(&snapshot, |entry| entry.interactable)
                .unwrap_or(toggle.interactable))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_on", |lua, handle, on: bool| {
            let snapshot = current_callback(lua)?;
            let group = handle.toggle(&snapshot)?.group.as_str();
            // As a click: in a group, the one that is on stays on, and
            // turning one on turns the others off.
            if !group.is_empty() {
                if !on {
                    return Ok(());
                }
                let mut writes = snapshot.writes.borrow_mut();
                stage_group_off(&snapshot, &mut writes, &handle.0.id, group);
            }
            let value = f32::from(u8::from(on));
            handle
                .0
                .change(&snapshot, |entry| entry.value = Some(value));
            Ok(())
        });
        methods.add_method("set_interactable", |lua, handle, interactable: bool| {
            let snapshot = current_callback(lua)?;
            handle.toggle(&snapshot)?;
            handle
                .0
                .change(&snapshot, |entry| entry.interactable = Some(interactable));
            Ok(())
        });
    }
}

pub(super) struct UiInputFieldHandle(UiHandle);

impl UiInputFieldHandle {
    fn field<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> mlua::Result<&'a rot_scene::game_ui::UiInputField> {
        match self.0.kind(snapshot) {
            Some(Component::UiInputField(field)) => Ok(field),
            _ => Err(mlua::Error::runtime("Input Field is unavailable")),
        }
    }

    /// A value staged in this callback, else the Play value.
    fn current<T>(
        &self,
        snapshot: &CallbackSnapshot,
        field: impl Fn(&UiOverride) -> Option<T>,
    ) -> Option<T> {
        let staged = snapshot.writes.borrow();
        staged.ui.get(&self.0.id).and_then(&field).or_else(|| {
            snapshot
                .visual_overrides
                .ui
                .get(&self.0.id)
                .and_then(&field)
        })
    }
}

impl UserData for UiInputFieldHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("text", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let field = handle.field(&snapshot)?;
            let text = handle.current(&snapshot, |entry| entry.text.clone());
            lua.create_string(text.as_deref().unwrap_or(&field.text))
        });
        fields.add_field_method_get("max_length", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.field(&snapshot)?.max_length)
        });
        fields.add_field_method_get("line_type", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(match handle.field(&snapshot)?.line_type {
                UiInputLineType::SingleLine => "single_line",
                UiInputLineType::MultiLineSubmit => "multi_line_submit",
                UiInputLineType::MultiLineNewline => "multi_line_newline",
            })
        });
        fields.add_field_method_get("content_type", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(match handle.field(&snapshot)?.content_type {
                UiInputContentType::Standard => "standard",
                UiInputContentType::Password => "password",
            })
        });
        fields.add_field_method_get("interactable", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let field = handle.field(&snapshot)?;
            Ok(handle
                .current(&snapshot, |entry| entry.interactable)
                .unwrap_or(field.interactable))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_text", |lua, handle, text: LuaString| {
            let snapshot = current_callback(lua)?;
            let field = handle.field(&snapshot)?;
            let text = text.to_str()?;
            if !field.accepts(text.as_ref()) {
                let message = if field.allows_newlines() {
                    "Input Field text exceeds max_length or contains a control other than LF"
                } else {
                    "Input Field text must be one line within max_length without controls"
                };
                return Err(mlua::Error::runtime(message));
            }
            let current = handle.current(&snapshot, |entry| entry.text.clone());
            if current.as_deref().unwrap_or(&field.text) != text.as_ref() {
                snapshot.write_input_text(&handle.0.id, text.as_ref(), true);
            } else {
                handle.0.change(&snapshot, |entry| {
                    entry.text = Some(Arc::from(text.as_ref()))
                });
            }
            Ok(())
        });
        methods.add_method("set_interactable", |lua, handle, interactable: bool| {
            let snapshot = current_callback(lua)?;
            handle.field(&snapshot)?;
            handle
                .0
                .change(&snapshot, |entry| entry.interactable = Some(interactable));
            Ok(())
        });
    }
}

pub(super) struct UiLayoutHandle(UiHandle);

impl UiLayoutHandle {
    fn check(&self, snapshot: &CallbackSnapshot) -> mlua::Result<()> {
        match self.0.kind(snapshot) {
            Some(Component::UiLayout(_)) => Ok(()),
            _ => Err(mlua::Error::runtime("Layout Group is unavailable")),
        }
    }
}

impl UserData for UiLayoutHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        // From 0 at the start to 1 at the end: staged, else the Play
        // position, else the start.
        fields.add_field_method_get("scroll", |lua, handle| {
            let snapshot = current_callback(lua)?;
            handle.check(&snapshot)?;
            let staged = snapshot
                .writes
                .borrow()
                .ui
                .get(&handle.0.id)
                .and_then(|entry| entry.value);
            Ok(f64::from(
                staged
                    .or_else(|| {
                        snapshot
                            .visual_overrides
                            .ui
                            .get(&handle.0.id)
                            .and_then(|entry| entry.value)
                    })
                    .unwrap_or(0.0),
            ))
        });
        fields.add_field_method_set("scroll", |lua, handle, position: f64| {
            let snapshot = current_callback(lua)?;
            handle.check(&snapshot)?;
            if !position.is_finite() {
                return Err(mlua::Error::runtime(
                    "Layout Group scroll must be a finite number",
                ));
            }
            let position = position.clamp(0.0, 1.0) as f32;
            handle
                .0
                .change(&snapshot, |entry| entry.value = Some(position));
            Ok(())
        });
    }
}

pub(super) struct UiTextHandle(UiHandle);

impl UserData for UiTextHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("text", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(Component::UiText(value)) = handle.0.kind(&snapshot) else {
                return Ok(None);
            };
            let text = snapshot
                .visual_overrides
                .ui
                .get(&handle.0.id)
                .and_then(|entry| entry.text.as_deref())
                .unwrap_or(&value.text);
            lua.create_string(text).map(Some)
        });
        fields.add_field_method_get("rich_text", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(Component::UiText(value)) = handle.0.kind(&snapshot) else {
                return Ok(None);
            };
            Ok(Some(
                snapshot
                    .visual_overrides
                    .ui
                    .get(&handle.0.id)
                    .and_then(|entry| entry.rich_text)
                    .unwrap_or(value.rich_text),
            ))
        });
        fields.add_field_method_get("color", |lua, handle| handle.0.color(lua));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_rich_text", |lua, handle, rich: bool| {
            let snapshot = current_callback(lua)?;
            if !matches!(handle.0.kind(&snapshot), Some(Component::UiText(_))) {
                return Err(mlua::Error::runtime(
                    "set_rich_text requires a live UI Text component",
                ));
            }
            handle
                .0
                .change(&snapshot, |entry| entry.rich_text = Some(rich));
            Ok(())
        });
        methods.add_method("set_text", |lua, handle, text: LuaString| {
            let snapshot = current_callback(lua)?;
            if !matches!(handle.0.kind(&snapshot), Some(Component::UiText(_))) {
                return Err(mlua::Error::runtime(
                    "set_text requires a live UI Text component",
                ));
            }
            let text = text.to_str()?;
            if !rot_scene::game_ui::valid_text(text.as_ref()) {
                return Err(mlua::Error::runtime(
                    "UI Text accepts up to 16 KiB of UTF-8 text without NUL",
                ));
            }
            handle.0.change(&snapshot, |entry| {
                entry.text = Some(Arc::from(text.as_ref()));
                entry.values = None;
            });
            Ok(())
        });
        methods.add_method("set_values", |lua, handle, values: Option<Table>| {
            let values = crate::lua_locale::format_values(values)?;
            let snapshot = current_callback(lua)?;
            let Some(Component::UiText(text)) = handle.0.kind(&snapshot) else {
                return Err(mlua::Error::runtime(
                    "set_values requires a live UI Text component",
                ));
            };
            if text.key.is_empty() {
                return Err(mlua::Error::runtime(
                    "set_values requires a Text with a Localization Key",
                ));
            }
            let key = text.key.clone();
            let template = snapshot.scene.locale_text(&key);
            let language = snapshot.scene.locale_language();
            let values = Arc::new(values);
            handle.0.change(&snapshot, |entry| {
                entry.values = Some(Arc::clone(&values));
                entry.text = None;
            });
            drop(snapshot);
            if let Some(template) = template.filter(|_| !values.is_empty()) {
                let done = rot_scene::localization::format::format(&template, &values, &language);
                crate::lua_locale::report(lua, &key, &language, &done.problems)?;
            }
            Ok(())
        });
        methods.add_method("set_color", |lua, handle, color: Table| {
            handle.0.set_color(lua, color)
        });
        methods.add_method(
            "set_screen_position",
            |lua, handle, (x, y): (Value, Value)| handle.0.set_screen_position(lua, x, y),
        );
    }
}

pub(super) struct UiImageHandle(UiHandle);

impl UserData for UiImageHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("fill", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let Some(Component::UiImage(value)) = handle.0.kind(&snapshot) else {
                return Ok(None);
            };
            Ok(Some(
                snapshot
                    .visual_overrides
                    .ui
                    .get(&handle.0.id)
                    .and_then(|entry| entry.fill)
                    .unwrap_or(value.fill),
            ))
        });
        fields.add_field_method_get("color", |lua, handle| handle.0.color(lua));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_fill", |lua, handle, fill: f64| {
            let snapshot = current_callback(lua)?;
            if !matches!(handle.0.kind(&snapshot), Some(Component::UiImage(_))) {
                return Err(mlua::Error::runtime(
                    "set_fill requires a live UI Image component",
                ));
            }
            if !(0.0..=1.0).contains(&fill) {
                return Err(mlua::Error::runtime(
                    "UI Image fill must be between 0 and 1",
                ));
            }
            handle
                .0
                .change(&snapshot, |entry| entry.fill = Some(fill as f32));
            Ok(())
        });
        methods.add_method("set_color", |lua, handle, color: Table| {
            handle.0.set_color(lua, color)
        });
        methods.add_method(
            "set_screen_position",
            |lua, handle, (x, y): (Value, Value)| handle.0.set_screen_position(lua, x, y),
        );
    }
}

#[cfg(test)]
pub(super) fn documentation_handle(lua: &Lua, kind: &str) -> mlua::Result<AnyUserData> {
    let handle = UiHandle {
        session: Weak::new(),
        owner: String::new(),
        id: String::new(),
    };
    match kind {
        "UiText" => lua.create_userdata(UiTextHandle(handle)),
        "UiImage" => lua.create_userdata(UiImageHandle(handle)),
        "UiButton" => lua.create_userdata(UiButtonHandle(handle)),
        "UiSlider" => lua.create_userdata(UiSliderHandle(handle)),
        "UiToggle" => lua.create_userdata(UiToggleHandle(handle)),
        "UiInputField" => lua.create_userdata(UiInputFieldHandle(handle)),
        "UiLayout" => lua.create_userdata(UiLayoutHandle(handle)),
        "UiDropdown" => lua.create_userdata(dropdown::UiDropdownHandle(handle)),
        "UiRect" => lua.create_userdata(rect::UiRectHandle(handle)),
        _ => unreachable!("unsupported UI documentation kind"),
    }
}
