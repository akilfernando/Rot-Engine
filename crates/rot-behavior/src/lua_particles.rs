use super::*;
use crate::net_share::Limit;
use crate::particles::{Action, Command, MAX_EMIT_COUNT, MAX_PARTICLE_COMMANDS};

pub(super) struct ParticleHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl ParticleHandle {
    fn validate(&self, snapshot: &CallbackSnapshot) -> mlua::Result<()> {
        let exists = snapshot.owns(&self.session)
            && snapshot.lookup.ids.get(&self.owner).is_some_and(|&owner| {
                snapshot.lookup.scene.objects[owner]
                    .components
                    .iter()
                    .any(|component| {
                        component.id == self.id
                            && matches!(component.kind, Component::ParticleSystem(_))
                    })
            });
        if exists {
            Ok(())
        } else {
            Err(component_edits::unavailable(
                snapshot,
                self,
                "ParticleSystem is unavailable",
            ))
        }
    }

    fn change(&self, lua: &Lua, action: Action) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.validate(&snapshot)?;
        let mut writes = snapshot.writes.borrow_mut();
        if snapshot
            .shares
            .used(Limit::Particles, writes.particles.len())
            >= MAX_PARTICLE_COMMANDS
        {
            return Err(mlua::Error::runtime(
                "too many ParticleSystem commands in this tick",
            ));
        }
        snapshot.shares.note(Limit::Particles, 1);
        writes.particles.push(Command {
            id: self.id.clone(),
            action,
        });
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for ParticleHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("is_playing", |lua, handle| {
            let snapshot = current_callback(lua)?;
            handle.validate(&snapshot)?;
            Ok(snapshot
                .playing_particles
                .as_ref()
                .is_some_and(|playing| playing.contains(&handle.id)))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("play", |lua, handle, ()| handle.change(lua, Action::Play));
        methods.add_method("stop", |lua, handle, ()| handle.change(lua, Action::Stop));
        methods.add_method("emit", |lua, handle, count: u32| {
            if count > MAX_EMIT_COUNT {
                return Err(mlua::Error::runtime(format!(
                    "ParticleSystem emit count must be between 0 and {MAX_EMIT_COUNT}"
                )));
            }
            handle.change(lua, Action::Emit(count))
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
                && matches!(component.kind, Component::ParticleSystem(_))
        })
        .map(|component| {
            lua.create_userdata(ParticleHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
