//! `on_joint_break`, and what a Joint handle says about breaking.
use super::*;
use crate::physics::joint_break::JointBreakEvent;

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
