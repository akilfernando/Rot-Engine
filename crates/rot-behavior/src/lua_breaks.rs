//! `on_joint_break` and `on_break`, what a Joint handle says about breaking,
//! and `Object:component("Breakable")`.
use super::*;
use crate::physics::breakable::Hit;
use crate::physics::joint_break::JointBreakEvent;
use rot_scene::breakable::Breakable;

impl Module {
    pub(crate) fn handles_joint_break(&self) -> bool {
        self.on_joint_break.is_some()
    }

    /// `on_joint_break(transform, properties, info, host)`, where `info` is
    /// `{force, torque, joint, object, object_id}`: the load that broke the
    /// joint, the Joint, and the object at its other end, `nil` for a joint
    /// to the world or an object that is gone.
    pub(crate) fn invoke_joint_break(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        event: &JointBreakEvent,
        other: Option<&str>,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self
            .on_joint_break
            .as_ref()
            .expect("checked joint break callback");
        self.last_attempt = attempt;
        self.invoke_info(engine, callback, Profile::JointBreak, transform, || {
            let lua = &engine.lua;
            let session = Rc::downgrade(&current_callback(lua)?.lookup.session);
            let info = lua.create_table_with_capacity(0, 5)?;
            info.raw_set("force", event.force)?;
            info.raw_set("torque", event.torque)?;
            info.raw_set(
                "joint",
                lua.create_userdata(JointHandle {
                    session: session.clone(),
                    id: event.component_id.clone(),
                })?,
            )?;
            if let Some(other) = other {
                info.raw_set(
                    "object",
                    lua.create_userdata(ObjectHandle {
                        session,
                        id: other.to_owned(),
                    })?,
                )?;
                info.raw_set("object_id", other)?;
            }
            Ok(Value::Table(info))
        })
    }

    /// Call `callback(transform, properties, info, host)` and read back the
    /// pose it may have changed.
    fn invoke_info(
        &self,
        engine: &Engine,
        callback: &Function,
        kind: Profile,
        transform: &Transform,
        info: impl FnOnce() -> mlua::Result<Value>,
    ) -> Result<Transform, Diagnostic> {
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let pose = transform_table(&engine.lua, transform)?;
            let info = info()?;
            engine.profile_callback(kind, callback, Some(&self.source_hash), || {
                callback.call::<()>((&pose, &self.props, info, &self.host))
            })?;
            Ok(pose)
        };
        let output =
            invoke().map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        read_transform(&output)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }
}

/// `Joint.broken`.
pub(super) fn joint_fields<F: UserDataFields<JointHandle>>(fields: &mut F) {
    fields.add_field_method_get("broken", |lua, handle| {
        let snapshot = current_callback(lua)?;
        Ok(handle.slot(&snapshot).map(|_| {
            snapshot
                .physics
                .as_ref()
                .is_some_and(|physics| physics.borrow().joint_broken(&handle.id))
        }))
    });
}

impl Module {
    pub(crate) fn handles_break(&self) -> bool {
        self.on_break.is_some()
    }

    /// `on_break(transform, properties, contact, host)`, where `contact` is
    /// `{point, normal, impulse, object, object_id}`, or `nil` when a script
    /// broke the object.
    pub(crate) fn invoke_break(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        hit: Option<&Hit>,
        other: Option<&str>,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self.on_break.as_ref().expect("checked break callback");
        self.last_attempt = attempt;
        self.invoke_info(engine, callback, Profile::Break, transform, || {
            let Some(hit) = hit else {
                return Ok(Value::Nil);
            };
            let lua = &engine.lua;
            let info = lua.create_table_with_capacity(0, 5)?;
            info.raw_set("point", lua.create_sequence_from(hit.contact.point)?)?;
            info.raw_set("normal", lua.create_sequence_from(hit.contact.normal)?)?;
            info.raw_set("impulse", hit.contact.impulse)?;
            if let Some(other) = other {
                let session = Rc::downgrade(&current_callback(lua)?.lookup.session);
                info.raw_set(
                    "object",
                    lua.create_userdata(ObjectHandle {
                        session,
                        id: other.to_owned(),
                    })?,
                )?;
                info.raw_set("object_id", other)?;
            }
            Ok(Value::Table(info))
        })
    }
}

/// `Object:component("Breakable")`.
pub(crate) struct BreakableHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

#[cfg(test)]
pub(crate) fn breakable_for_docs() -> BreakableHandle {
    BreakableHandle {
        session: Weak::new(),
        id: String::new(),
        owner: String::new(),
    }
}

/// The object's Breakable, or the one named `id`.
pub(super) fn component(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
) -> mlua::Result<Option<AnyUserData>> {
    let object = &snapshot.lookup.scene.objects[owner];
    object
        .components
        .iter()
        .filter(|component| matches!(component.kind, Component::Breakable(_)))
        .find(|component| {
            id.as_ref()
                .is_none_or(|id| id.as_bytes() == component.id.as_bytes())
        })
        .map(|component| {
            lua.create_userdata(BreakableHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}

impl BreakableHandle {
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<(bool, &'a Breakable)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Breakable(breakable) if component.id == self.id => {
                        Some((component.enabled, breakable))
                    }
                    _ => None,
                })
        });
        found.flatten().ok_or_else(|| {
            mlua::Error::runtime("Breakable requires an object from the current Play session")
        })
    }

    /// Whether it can still break: on, whole, and not told to break yet.
    fn whole(&self, snapshot: &CallbackSnapshot) -> bool {
        // Physics starts after `on_start`.
        snapshot
            .physics
            .as_ref()
            .is_none_or(|physics| physics.borrow().can_break(&self.id))
            && !snapshot.writes.borrow().breaks.contains(&self.id)
    }
}

impl UserData for BreakableHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("strength", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(f64::from(handle.read(&snapshot)?.1.strength))
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.read(&snapshot)?.0)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("break_now", |lua, handle, ()| {
            let snapshot = current_callback(lua)?;
            handle.read(&snapshot)?;
            if !handle.whole(&snapshot) {
                return Ok(false);
            }
            snapshot.writes.borrow_mut().breaks.push(handle.id.clone());
            snapshot.writes_dirty.set(true);
            Ok(true)
        });
    }
}
