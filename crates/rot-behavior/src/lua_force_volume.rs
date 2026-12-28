use super::*;
use crate::physics::force_volume::VolumeCommand;
use rot_scene::force_volume::ForceVolume;

/// `Object:component("ForceVolume")`: switch a volume on and off and change
/// its Force and Drag for this Play. Changes apply at this tick's physics
/// step and last for the Play session; `host.save.objects` keeps them.
pub(super) struct ForceVolumeHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl ForceVolumeHandle {
    /// The component as the scene had it at callback start.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<(bool, &'a ForceVolume)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::ForceVolume(volume) if component.id == self.id => {
                        Some((component.enabled, volume))
                    }
                    _ => None,
                })
        });
        found.flatten().ok_or_else(|| {
            component_edits::unavailable(
                snapshot,
                self,
                "ForceVolume requires a volume from the current Play session",
            )
        })
    }

    /// The values now: changes staged earlier this tick, then those set
    /// earlier this Play, then the authored ones.
    fn current(&self, snapshot: &CallbackSnapshot) -> mlua::Result<(bool, [f32; 3], f32)> {
        let (enabled, volume) = self.read(snapshot)?;
        let mut now = match snapshot.physics.as_ref() {
            Some(physics) => {
                let values = physics
                    .borrow()
                    .force_volume_values(&self.id, enabled, volume);
                (values.enabled, values.force, values.drag)
            }
            None => (enabled, volume.force, volume.drag),
        };
        for (id, command) in &snapshot.writes.borrow().force_volumes {
            if *id != self.id {
                continue;
            }
            match *command {
                VolumeCommand::Enabled(on) => now.0 = on,
                VolumeCommand::Force(force) => now.1 = force,
                VolumeCommand::Drag(drag) => now.2 = drag,
            }
        }
        Ok(now)
    }

    fn stage(&self, lua: &Lua, command: VolumeCommand) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.read(&snapshot)?;
        snapshot
            .writes
            .borrow_mut()
            .force_volumes
            .push((self.id.clone(), command));
        snapshot.writes_dirty.set(true);
        Ok(())
    }

    fn authored<T>(lua: &Lua, handle: &Self, read: impl Fn(&ForceVolume) -> T) -> mlua::Result<T> {
        let snapshot = current_callback(lua)?;
        Ok(read(handle.read(&snapshot)?.1))
    }
}

impl UserData for ForceVolumeHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.current(&snapshot)?.0)
        });
        fields.add_field_method_get("force", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let force = handle.current(&snapshot)?.1;
            lua.create_sequence_from(force.map(f64::from))
        });
        fields.add_field_method_get("drag", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(f64::from(handle.current(&snapshot)?.2))
        });
        fields.add_field_method_get("size", |lua, handle| {
            let size = Self::authored(lua, handle, |volume| volume.size)?;
            lua.create_sequence_from(size.map(f64::from))
        });
        fields.add_field_method_get("force_is_acceleration", |lua, handle| {
            Self::authored(lua, handle, |volume| volume.force_is_acceleration)
        });
        fields.add_field_method_get("falloff", |lua, handle| {
            Self::authored(lua, handle, |volume| f64::from(volume.falloff))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_enabled", |lua, handle, on: bool| {
            handle.stage(lua, VolumeCommand::Enabled(on))
        });
        methods.add_method("set_force", |lua, handle, (x, y, z): (f64, f64, f64)| {
            let most = f64::from(ForceVolume::MAX_FORCE);
            if ![x, y, z].iter().all(|axis| (-most..=most).contains(axis)) {
                return Err(mlua::Error::runtime(format!(
                    "ForceVolume:set_force requires three numbers from -{most} to {most}"
                )));
            }
            handle.stage(lua, VolumeCommand::Force([x as f32, y as f32, z as f32]))
        });
        methods.add_method("set_drag", |lua, handle, drag: f64| {
            let most = f64::from(ForceVolume::MAX_DRAG);
            if !(0.0..=most).contains(&drag) {
                return Err(mlua::Error::runtime(format!(
                    "ForceVolume:set_drag requires a number from 0 to {most}"
                )));
            }
            handle.stage(lua, VolumeCommand::Drag(drag as f32))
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
                && matches!(component.kind, Component::ForceVolume(_))
        })
        .map(|component| {
            lua.create_userdata(ForceVolumeHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}

#[cfg(test)]
pub(super) fn handle_for_docs() -> ForceVolumeHandle {
    ForceVolumeHandle {
        session: Weak::new(),
        id: String::new(),
        owner: String::new(),
    }
}
