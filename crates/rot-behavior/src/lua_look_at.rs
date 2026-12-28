use super::*;
use rot_scene::look_at::LookAt;

/// `Object:component("LookAt")`: the weight the turn is blended with, and
/// the object the bone turns toward.
pub(super) struct LookAtHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl LookAtHandle {
    /// The component as the scene had it at callback start, with its bone.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<(usize, &'a LookAt)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::LookAt(look) if component.id == self.id => Some((owner, look)),
                    _ => None,
                })
        });
        found
            .flatten()
            .ok_or_else(|| component_edits::unavailable(snapshot, self, "LookAt is unavailable"))
    }

    /// The target in force: this tick's write, a committed script target,
    /// or the authored one.
    fn target(&self, snapshot: &CallbackSnapshot, look: &LookAt) -> Option<String> {
        if let Some(write) = snapshot
            .writes
            .borrow()
            .look_at
            .get(&self.id)
            .and_then(|write| write.target.clone())
        {
            return write.map(|(id, _)| id);
        }
        match snapshot.look_at.targets.get(&self.id) {
            Some(set) => set.clone(),
            None => look.target.clone(),
        }
    }
}

impl UserData for LookAtHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("weight", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let authored = handle.read(&snapshot)?.1.weight;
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
                    "LookAt weight must be between 0 and 1",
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
            let (_, look) = handle.read(&snapshot)?;
            handle
                .target(&snapshot, look)
                .filter(|id| snapshot.lookup.ids.contains_key(id))
                .map(|id| {
                    lua.create_userdata(ObjectHandle {
                        session: Rc::downgrade(&snapshot.lookup.session),
                        id,
                    })
                })
                .transpose()
        });
        fields.add_field_method_set("target", |lua, handle, target: Value| {
            let snapshot = current_callback(lua)?;
            let (bone, look) = handle.read(&snapshot)?;
            let index = match &target {
                Value::Nil => None,
                Value::UserData(data) => Some(
                    data.borrow::<ObjectHandle>()?
                        .index_in(&snapshot)
                        .ok_or_else(|| {
                            mlua::Error::runtime("LookAt target is not in this scene")
                        })?,
                ),
                Value::String(id) => Some(
                    snapshot
                        .lookup
                        .ids
                        .get(id.to_str()?.as_ref())
                        .copied()
                        .ok_or_else(|| {
                            mlua::Error::runtime("LookAt target is not in this scene")
                        })?,
                ),
                _ => {
                    return Err(mlua::Error::runtime(
                        "LookAt target must be an Object, an object ID or nil",
                    ))
                }
            };
            let neck = snapshot.lookup.parents[bone].filter(|_| look.parent_share > 0.0);
            if index.is_some_and(|index| index == bone || Some(index) == neck) {
                return Err(mlua::Error::runtime(
                    "LookAt target cannot be the bone it turns",
                ));
            }
            let target =
                index.map(|index| (snapshot.lookup.scene.objects[index].id.clone(), index));
            snapshot
                .writes
                .borrow_mut()
                .look_at
                .entry(handle.id.clone())
                .or_default()
                .target = Some(target);
            snapshot.writes_dirty.set(true);
            Ok(())
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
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
                && matches!(component.kind, Component::LookAt(_))
        })
        .map(|component| {
            lua.create_userdata(LookAtHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
