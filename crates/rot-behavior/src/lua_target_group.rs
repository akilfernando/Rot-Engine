use super::*;
use crate::target_group::{apply, GroupCommand};
use rot_scene::target_group::{GroupMember, MAX_MEMBERS, MAX_RADIUS, MAX_WEIGHT};

/// `Object:component("TargetGroup")`: the objects a group stands for.
/// `add` and `remove` change the list for this Play session; the group's
/// object moves by the new list from the next tick.
pub(super) struct TargetGroupHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

impl TargetGroupHandle {
    /// The group's object index and authored members at callback start.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<(usize, &'a [GroupMember])> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::TargetGroup(group) if component.id == self.id => {
                        Some((owner, group.members.as_slice()))
                    }
                    _ => None,
                })
        });
        found.flatten().ok_or_else(|| {
            mlua::Error::runtime("TargetGroup requires a group from the current Play session")
        })
    }

    /// The members now: the list as the tick began, with this tick's
    /// changes made so far.
    fn current(&self, snapshot: &CallbackSnapshot) -> mlua::Result<Vec<GroupMember>> {
        let (_, authored) = self.read(snapshot)?;
        let mut list = snapshot
            .target_groups
            .get(self.id.as_str())
            .cloned()
            .unwrap_or_else(|| authored.to_vec());
        for (id, command) in &snapshot.writes.borrow().target_groups {
            if *id == self.id {
                apply(&mut list, command);
            }
        }
        Ok(list)
    }

    fn stage(&self, snapshot: &CallbackSnapshot, command: GroupCommand) {
        snapshot
            .writes
            .borrow_mut()
            .target_groups
            .push((self.id.clone(), command));
        snapshot.writes_dirty.set(true);
    }
}

/// The ID of an object in this scene named by an Object or an object ID.
fn object_id(snapshot: &CallbackSnapshot, value: &Value, method: &str) -> mlua::Result<String> {
    let missing = || {
        mlua::Error::runtime(format!(
            "TargetGroup:{method} needs an object in this scene"
        ))
    };
    let index = match value {
        Value::UserData(data) => data
            .borrow::<ObjectHandle>()?
            .index_in(snapshot)
            .ok_or_else(missing)?,
        Value::String(id) => snapshot
            .lookup
            .ids
            .get(id.to_str()?.as_ref())
            .copied()
            .ok_or_else(missing)?,
        _ => {
            return Err(mlua::Error::runtime(format!(
                "TargetGroup:{method} takes an Object or an object ID"
            )))
        }
    };
    Ok(snapshot.lookup.scene.objects[index].id.clone())
}

impl UserData for TargetGroupHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method(
            "add",
            |lua, handle, (object, weight, radius): (Value, Option<f64>, Option<f64>)| {
                let snapshot = current_callback(lua)?;
                let id = object_id(&snapshot, &object, "add")?;
                if id == handle.owner {
                    return Err(mlua::Error::runtime(
                        "TargetGroup:add can't add the group's own object",
                    ));
                }
                let (weight, radius) = (weight.unwrap_or(1.0), radius.unwrap_or(1.0));
                if !GroupMember::values_valid(weight as f32, radius as f32)
                    || !weight.is_finite()
                    || !radius.is_finite()
                {
                    return Err(mlua::Error::runtime(format!(
                        "TargetGroup:add takes a weight from 0 to {MAX_WEIGHT} and a radius from 0 to {MAX_RADIUS}"
                    )));
                }
                let list = handle.current(&snapshot)?;
                if list.len() >= MAX_MEMBERS && !list.iter().any(|kept| kept.object == id) {
                    return Err(mlua::Error::runtime(format!(
                        "TargetGroup:add: a group has at most {MAX_MEMBERS} members"
                    )));
                }
                handle.stage(
                    &snapshot,
                    GroupCommand::Add(GroupMember {
                        object: id,
                        weight: weight as f32,
                        radius: radius as f32,
                    }),
                );
                Ok(())
            },
        );
        methods.add_method("remove", |lua, handle, object: Value| {
            let snapshot = current_callback(lua)?;
            let id = match &object {
                // A member destroyed since can still be taken off by its ID.
                Value::String(id) => id.to_str()?.to_string(),
                _ => object_id(&snapshot, &object, "remove")?,
            };
            let was = handle
                .current(&snapshot)?
                .iter()
                .any(|kept| kept.object == id);
            if was {
                handle.stage(&snapshot, GroupCommand::Remove(id));
            }
            Ok(was)
        });
        methods.add_method("members", |lua, handle, ()| {
            let snapshot = current_callback(lua)?;
            let list = lua.create_table()?;
            for member in handle.current(&snapshot)? {
                let entry = lua.create_table()?;
                entry.set("id", member.object.as_str())?;
                entry.set("weight", f64::from(member.weight))?;
                entry.set("radius", f64::from(member.radius))?;
                list.push(entry)?;
            }
            Ok(list)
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
                && matches!(component.kind, Component::TargetGroup(_))
        })
        .map(|component| {
            lua.create_userdata(TargetGroupHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}

#[cfg(test)]
pub(super) fn handle_for_docs() -> TargetGroupHandle {
    TargetGroupHandle {
        session: Weak::new(),
        id: String::new(),
        owner: String::new(),
    }
}
