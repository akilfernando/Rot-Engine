//! `object:component("UiDropdown")`: its value, options, interactable flag
//! and the requests that open and close its list.
use super::*;
use rot_scene::game_ui::{UiDropdown, UiDropdownOption};

pub(in crate::lua_component) struct UiDropdownHandle(pub(super) UiHandle);

impl UiDropdownHandle {
    fn dropdown<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<&'a UiDropdown> {
        match self.0.kind(snapshot) {
            Some(Component::UiDropdown(dropdown)) => Ok(dropdown),
            _ => Err(mlua::Error::runtime("Dropdown is unavailable")),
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

    /// The options now: staged, else a script's from earlier, else authored.
    fn options(&self, snapshot: &CallbackSnapshot) -> mlua::Result<Arc<[UiDropdownOption]>> {
        let dropdown = self.dropdown(snapshot)?;
        Ok(self
            .current(snapshot, |entry| entry.options.clone())
            .unwrap_or_else(|| dropdown.options.clone().into()))
    }

    /// The chosen option from 0, kept within the options.
    fn value(&self, snapshot: &CallbackSnapshot) -> mlua::Result<u32> {
        let dropdown = self.dropdown(snapshot)?;
        let count = self.options(snapshot)?.len() as u32;
        let value = self
            .current(snapshot, |entry| entry.value)
            .map_or(dropdown.value, |value| value.max(0.0) as u32);
        Ok(value.min(count.saturating_sub(1)))
    }

    /// Ask the host to open or close this Dropdown's list.
    fn request(&self, lua: &Lua, open: bool) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.dropdown(&snapshot)?;
        snapshot.writes.borrow_mut().ui_controls.dropdown = Some((self.0.owner.clone(), open));
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

/// An option from Lua: a string, or a table with `text` and an optional `key`.
fn read_option(value: Value) -> mlua::Result<UiDropdownOption> {
    let option = match value {
        Value::String(text) => UiDropdownOption {
            text: text.to_str()?.to_string(),
            key: String::new(),
        },
        Value::Table(table) => UiDropdownOption {
            text: table
                .get::<Option<LuaString>>("text")?
                .map(|text| text.to_str().map(|text| text.to_string()))
                .transpose()?
                .unwrap_or_default(),
            key: table
                .get::<Option<LuaString>>("key")?
                .map(|key| key.to_str().map(|key| key.to_string()))
                .transpose()?
                .unwrap_or_default(),
        },
        _ => {
            return Err(mlua::Error::runtime(
                "Dropdown options are strings or tables with text and key",
            ))
        }
    };
    if !option.is_valid() {
        return Err(mlua::Error::runtime(
            "A Dropdown option is one line of at most 256 characters, with a key of at most 128 bytes",
        ));
    }
    Ok(option)
}

impl UserData for UiDropdownHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        // Counted from 1, as Lua lists are: `options[value]` is the choice.
        // 0 while it has no options.
        fields.add_field_method_get("value", |lua, handle| {
            let snapshot = current_callback(lua)?;
            if handle.options(&snapshot)?.is_empty() {
                return Ok(0);
            }
            Ok(handle.value(&snapshot)? + 1)
        });
        fields.add_field_method_get("options", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let options = handle.options(&snapshot)?;
            drop(snapshot);
            lua.create_sequence_from(options.iter().map(|option| option.text.clone()))
        });
        fields.add_field_method_get("interactable", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let dropdown = handle.dropdown(&snapshot)?;
            Ok(handle
                .current(&snapshot, |entry| entry.interactable)
                .unwrap_or(dropdown.interactable))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_value", |lua, handle, index: i64| {
            let snapshot = current_callback(lua)?;
            let count = handle.options(&snapshot)?.len() as i64;
            if !(1..=count).contains(&index) {
                return Err(mlua::Error::runtime(format!(
                    "Dropdown value must be an option from 1 to {count}"
                )));
            }
            let value = (index - 1) as f32;
            handle
                .0
                .change(&snapshot, |entry| entry.value = Some(value));
            Ok(())
        });
        methods.add_method("set_options", |lua, handle, list: Table| {
            let snapshot = current_callback(lua)?;
            let current = handle.value(&snapshot)?;
            let options = list
                .sequence_values::<Value>()
                .map(|value| read_option(value?))
                .collect::<mlua::Result<Vec<_>>>()?;
            if options.len() > UiDropdown::MAX_OPTIONS {
                return Err(mlua::Error::runtime(format!(
                    "A Dropdown holds at most {} options",
                    UiDropdown::MAX_OPTIONS
                )));
            }
            // The choice stays where it was, or moves to the last option.
            let value = current.min((options.len() as u32).saturating_sub(1)) as f32;
            handle.0.change(&snapshot, |entry| {
                entry.options = Some(options.into());
                entry.value = Some(value);
            });
            Ok(())
        });
        methods.add_method("set_interactable", |lua, handle, interactable: bool| {
            let snapshot = current_callback(lua)?;
            handle.dropdown(&snapshot)?;
            handle
                .0
                .change(&snapshot, |entry| entry.interactable = Some(interactable));
            Ok(())
        });
        methods.add_method("show", |lua, handle, ()| handle.request(lua, true));
        methods.add_method("hide", |lua, handle, ()| handle.request(lua, false));
    }
}
