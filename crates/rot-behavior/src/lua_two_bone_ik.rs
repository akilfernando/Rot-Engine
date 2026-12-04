use super::*;
use rot_scene::two_bone_ik::TwoBoneIk;

/// `Object:component("TwoBoneIk")`: the weight a script blends the reach
/// with, and the object it reaches for.
pub(super) struct TwoBoneIkHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl TwoBoneIkHandle {
    /// The component as the scene had it at callback start.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<&'a TwoBoneIk> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::TwoBoneIk(ik) if component.id == self.id => Some(ik),
                    _ => None,
                })
        });
        found
            .flatten()
            .ok_or_else(|| mlua::Error::runtime("TwoBoneIk is unavailable"))
    }
}

impl UserData for TwoBoneIkHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("weight", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let authored = handle.read(&snapshot)?.weight;
            let written = snapshot
                .writes
                .borrow()
                .two_bone_ik_weights
                .get(&handle.id)
                .copied();
            Ok(f64::from(written.unwrap_or_else(|| {
                snapshot
                    .two_bone_ik_weights
                    .get(&handle.id)
                    .copied()
                    .unwrap_or(authored)
            })))
        });
        fields.add_field_method_set("weight", |lua, handle, weight: f64| {
            let snapshot = current_callback(lua)?;
            handle.read(&snapshot)?;
            if !(0.0..=1.0).contains(&weight) {
                return Err(mlua::Error::runtime(
                    "TwoBoneIk weight must be between 0 and 1",
                ));
            }
            snapshot
                .writes
                .borrow_mut()
                .two_bone_ik_weights
                .insert(handle.id.clone(), weight as f32);
            snapshot.writes_dirty.set(true);
            Ok(())
        });
        fields.add_field_method_get("target", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let target = handle.read(&snapshot)?.target.clone();
            target
                .filter(|id| snapshot.lookup.ids.contains_key(id))
                .map(|id| {
                    lua.create_userdata(ObjectHandle {
                        session: Rc::downgrade(&snapshot.lookup.session),
                        id,
                    })
                })
                .transpose()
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
                && matches!(component.kind, Component::TwoBoneIk(_))
        })
        .map(|component| {
            lua.create_userdata(TwoBoneIkHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
