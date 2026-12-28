use super::*;
use crate::navigation::AreaCommand;
use rot_scene::navigation::NavArea;

/// `Object:component("NavArea")`: turn an area on and off, or change its
/// cost or whether it is blocked, for this Play. Changes apply at the end
/// of the tick; agents on a path find their route again from then on.
pub(super) struct NavAreaHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

/// One of the three values a script can change.
#[derive(Clone, Copy)]
enum Field {
    Enabled,
    Cost,
    Blocked,
}

impl NavAreaHandle {
    /// The component as the scene had it at callback start.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<(bool, &'a NavArea)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::NavArea(area) if component.id == self.id => {
                        Some((component.enabled, area))
                    }
                    _ => None,
                })
        });
        found.flatten().ok_or_else(|| {
            mlua::Error::runtime("NavArea requires an area from the current Play session")
        })
    }

    /// The value now: a change staged this tick, then one committed earlier
    /// this Play, then the authored value.
    fn value(&self, snapshot: &CallbackSnapshot, field: Field) -> mlua::Result<AreaCommand> {
        let (enabled, area) = self.read(snapshot)?;
        let staged = snapshot
            .writes
            .borrow()
            .nav_area_commands
            .iter()
            .rev()
            .filter(|(id, _)| *id == self.id)
            .map(|(_, command)| *command)
            .find(|command| {
                matches!(
                    (field, command),
                    (Field::Enabled, AreaCommand::Enabled(_))
                        | (Field::Cost, AreaCommand::Cost(_))
                        | (Field::Blocked, AreaCommand::Blocked(_))
                )
            });
        if let Some(staged) = staged {
            return Ok(staged);
        }
        let state = snapshot
            .nav_queries
            .area_states
            .get(&self.id)
            .copied()
            .unwrap_or_default();
        Ok(match field {
            Field::Enabled => AreaCommand::Enabled(state.enabled.unwrap_or(enabled)),
            Field::Cost => AreaCommand::Cost(state.cost.unwrap_or(area.cost)),
            Field::Blocked => AreaCommand::Blocked(state.blocked.unwrap_or(area.blocked)),
        })
    }

    fn stage(&self, lua: &Lua, command: AreaCommand) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.read(&snapshot)?;
        snapshot
            .writes
            .borrow_mut()
            .nav_area_commands
            .push((self.id.clone(), command));
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for NavAreaHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            match handle.value(&snapshot, Field::Enabled)? {
                AreaCommand::Enabled(on) => Ok(on),
                _ => unreachable!("an enabled value"),
            }
        });
        fields.add_field_method_get("cost", |lua, handle| {
            let snapshot = current_callback(lua)?;
            match handle.value(&snapshot, Field::Cost)? {
                AreaCommand::Cost(cost) => Ok(f64::from(cost)),
                _ => unreachable!("a cost value"),
            }
        });
        fields.add_field_method_get("blocked", |lua, handle| {
            let snapshot = current_callback(lua)?;
            match handle.value(&snapshot, Field::Blocked)? {
                AreaCommand::Blocked(blocked) => Ok(blocked),
                _ => unreachable!("a blocked value"),
            }
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_enabled", |lua, handle, on: bool| {
            handle.stage(lua, AreaCommand::Enabled(on))
        });
        methods.add_method("set_cost", |lua, handle, cost: f64| {
            let (low, high) = (f64::from(NavArea::MIN_COST), f64::from(NavArea::MAX_COST));
            if !(low..=high).contains(&cost) {
                return Err(mlua::Error::runtime(format!(
                    "NavArea:set_cost requires a number from {low} to {high}"
                )));
            }
            handle.stage(lua, AreaCommand::Cost(cost as f32))
        });
        methods.add_method("set_blocked", |lua, handle, blocked: bool| {
            handle.stage(lua, AreaCommand::Blocked(blocked))
        });
    }
}

pub(super) fn component(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
) -> mlua::Result<Option<mlua::AnyUserData>> {
    let object = &snapshot.lookup.scene.objects[owner];
    let requested = id.as_ref().map(LuaString::to_str).transpose()?;
    object
        .components
        .iter()
        .find(|component| {
            requested
                .as_ref()
                .is_none_or(|id| id.as_ref() == component.id)
                && matches!(component.kind, Component::NavArea(_))
        })
        .map(|component| {
            lua.create_userdata(NavAreaHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}

/// `Object:component("NavObstacle")`: turn an obstacle on and off for this
/// Play. Navigation reads the change in the same tick, as it does an area's,
/// and agents whose route it changes find another.
pub(super) struct NavObstacleHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl NavObstacleHandle {
    /// Whether the obstacle is on: a change staged this tick, then one
    /// committed earlier this Play, then the component's own Enabled.
    fn enabled(&self, snapshot: &CallbackSnapshot) -> mlua::Result<bool> {
        let authored = snapshot
            .owns(&self.session)
            .then(|| {
                let owner = *snapshot.lookup.ids.get(&self.owner)?;
                snapshot.lookup.scene.objects[owner]
                    .components
                    .iter()
                    .find(|component| {
                        component.id == self.id
                            && matches!(component.kind, Component::NavObstacle(_))
                    })
                    .map(|component| component.enabled)
            })
            .flatten()
            .ok_or_else(|| {
                component_edits::unavailable(
                    snapshot,
                    self,
                    "NavObstacle requires an obstacle from the current Play session",
                )
            })?;
        let staged = snapshot
            .writes
            .borrow()
            .nav_area_commands
            .iter()
            .rev()
            .find_map(|(id, command)| match command {
                AreaCommand::Enabled(on) if *id == self.id => Some(*on),
                _ => None,
            });
        Ok(staged
            .or_else(|| {
                snapshot
                    .nav_queries
                    .area_states
                    .get(&self.id)
                    .and_then(|state| state.enabled)
            })
            .unwrap_or(authored))
    }
}

impl UserData for NavObstacleHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            handle.enabled(&snapshot)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_enabled", |lua, handle, on: bool| {
            let snapshot = current_callback(lua)?;
            handle.enabled(&snapshot)?;
            snapshot
                .writes
                .borrow_mut()
                .nav_area_commands
                .push((handle.id.clone(), AreaCommand::Enabled(on)));
            snapshot.writes_dirty.set(true);
            Ok(())
        });
    }
}

pub(super) fn obstacle(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
) -> mlua::Result<Option<mlua::AnyUserData>> {
    let object = &snapshot.lookup.scene.objects[owner];
    let requested = id.as_ref().map(LuaString::to_str).transpose()?;
    object
        .components
        .iter()
        .find(|component| {
            requested
                .as_ref()
                .is_none_or(|id| id.as_ref() == component.id)
                && matches!(component.kind, Component::NavObstacle(_))
        })
        .map(|component| {
            lua.create_userdata(NavObstacleHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}

#[cfg(test)]
pub(super) fn obstacle_for_docs() -> NavObstacleHandle {
    NavObstacleHandle {
        session: Weak::new(),
        id: String::new(),
        owner: String::new(),
    }
}

#[cfg(test)]
pub(super) fn handle_for_docs() -> NavAreaHandle {
    NavAreaHandle {
        session: Weak::new(),
        id: String::new(),
        owner: String::new(),
    }
}
