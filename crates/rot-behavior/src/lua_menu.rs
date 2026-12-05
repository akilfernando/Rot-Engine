use super::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct UiWrites {
    pub focus: Option<String>,
    pub paused: Option<bool>,
    pub menu_enabled: Option<bool>,
    pub start: bool,
    pub quit: bool,
    /// A Dropdown's object and whether its list should open or close.
    pub dropdown: Option<(String, bool)>,
}

impl UiWrites {
    pub fn is_empty(&self) -> bool {
        self.focus.is_none()
            && self.paused.is_none()
            && self.menu_enabled.is_none()
            && !self.start
            && !self.quit
            && self.dropdown.is_none()
    }

    pub fn commit(&self, runtime: &mut crate::Runtime, revision: u64) {
        if let Some(id) = &self.focus {
            runtime.ui_session.focus = Some((revision, id.clone()));
        }
        if let Some(paused) = self.paused {
            runtime.ui_session.paused = paused;
        }
        if let Some(enabled) = self.menu_enabled {
            runtime.ui_session.menu_enabled = enabled;
        }
        if let Some((owner, open)) = &self.dropdown {
            runtime.ui_session.dropdown = Some((revision, owner.clone(), *open));
        }
        runtime.ui_effect.start |= self.start;
        runtime.ui_effect.quit |= self.quit;
    }
}

pub(in crate::lua_component) fn namespace(lua: &Lua) -> mlua::Result<Table> {
    let backing = lua.create_table()?;
    backing.raw_set(
        "focus",
        lua.create_function(|lua, object: AnyUserData| {
            let snapshot = current_callback(lua)?;
            let object = object.borrow::<ObjectHandle>()?;
            let Some(index) = object.index_in(&snapshot) else {
                return Err(mlua::Error::runtime(
                    "ui.focus requires an Object from this Play session",
                ));
            };
            if !snapshot.lookup.scene.objects[index]
                .components
                .iter()
                .any(|component| {
                    matches!(
                        component.kind,
                        Component::UiButton(_)
                            | Component::UiSlider(_)
                            | Component::UiToggle(_)
                            | Component::UiInputField(_)
                            | Component::UiDropdown(_)
                    )
                })
            {
                return Err(mlua::Error::runtime(
                    "ui.focus requires an object with a Button",
                ));
            }
            change(lua, |state| state.focus = Some(object.id.clone()))
        })?,
    )?;
    backing.raw_set(
        "pause",
        lua.create_function(|lua, paused: bool| change(lua, |state| state.paused = Some(paused)))?,
    )?;
    backing.raw_set(
        "enable_menu",
        lua.create_function(|lua, enabled: bool| {
            change(lua, |state| state.menu_enabled = Some(enabled))
        })?,
    )?;
    backing.raw_set(
        "start",
        lua.create_function(|lua, ()| change(lua, |state| state.start = true))?,
    )?;
    backing.raw_set(
        "quit",
        lua.create_function(|lua, ()| change(lua, |state| state.quit = true))?,
    )?;
    read_only_table(lua, &backing)
}

fn change(lua: &Lua, update: impl FnOnce(&mut UiWrites)) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    update(&mut snapshot.writes.borrow_mut().ui_controls);
    snapshot.writes_dirty.set(true);
    Ok(())
}
