use super::*;
use crate::behavior_tree::{BoardWrite, Value as BoardValue};
use rot_scene::behavior_tree::{BehaviorTree, BlackboardType, MAX_TEXT_BYTES};

/// `Object:component("BehaviorTree")`: the tree's blackboard. A value set
/// here is read by the tree later in the same tick.
pub(super) struct BehaviorTreeHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl BehaviorTreeHandle {
    /// The component as the scene had it at callback start.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<&'a BehaviorTree> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::BehaviorTree(tree) if component.id == self.id => Some(tree),
                    _ => None,
                })
        });
        found
            .flatten()
            .ok_or_else(|| mlua::Error::runtime("BehaviorTree is unavailable"))
    }

    fn key(
        &self,
        tree: &BehaviorTree,
        name: &str,
        method: &str,
    ) -> mlua::Result<(usize, BlackboardType)> {
        tree.blackboard
            .iter()
            .position(|entry| entry.name == name)
            .map(|index| (index, tree.blackboard[index].kind))
            .ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "BehaviorTree:{method}: the blackboard has no key {name}"
                ))
            })
    }
}

fn to_lua(lua: &Lua, snapshot: &CallbackSnapshot, value: &BoardValue) -> mlua::Result<Value> {
    Ok(match value {
        BoardValue::Number(value) => Value::Number(*value),
        BoardValue::Boolean(value) => Value::Boolean(*value),
        BoardValue::Text(text) => Value::String(lua.create_string(text.as_bytes())?),
        BoardValue::Vector(value) => Value::Table(lua.create_sequence_from(value.to_array())?),
        BoardValue::Object(row) => match snapshot.lookup.scene.objects.get(*row) {
            Some(object) => Value::UserData(lua.create_userdata(ObjectHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: object.id.clone(),
            })?),
            None => Value::Nil,
        },
    })
}

fn from_lua(
    snapshot: &CallbackSnapshot,
    name: &str,
    kind: BlackboardType,
    value: Value,
) -> mlua::Result<Option<BoardValue>> {
    let wrong = || {
        mlua::Error::runtime(format!(
            "BehaviorTree:set: key {name} needs a {} value or nil",
            kind.name()
        ))
    };
    Ok(Some(match (kind, value) {
        (_, Value::Nil) => return Ok(None),
        (BlackboardType::Number, Value::Number(value)) if value.is_finite() => {
            BoardValue::Number(value)
        }
        (BlackboardType::Number, Value::Integer(value)) => BoardValue::Number(value as f64),
        (BlackboardType::Boolean, Value::Boolean(value)) => BoardValue::Boolean(value),
        (BlackboardType::Text, Value::String(text)) => {
            let text = text.to_str()?;
            if text.len() > MAX_TEXT_BYTES {
                return Err(mlua::Error::runtime(format!(
                    "BehaviorTree:set: text is at most {MAX_TEXT_BYTES} bytes"
                )));
            }
            BoardValue::Text(text.as_ref().into())
        }
        (BlackboardType::Vector, Value::Table(table)) => BoardValue::Vector(
            glam::DVec3::from_array(read_physics_vec3(&table, "BehaviorTree:set")?),
        ),
        (BlackboardType::Object, Value::UserData(object)) => {
            let object = object.borrow::<ObjectHandle>().map_err(|_| wrong())?;
            let row = object.index_in(snapshot).ok_or_else(|| {
                mlua::Error::runtime("BehaviorTree:set: the object is not in this Play session")
            })?;
            BoardValue::Object(row)
        }
        _ => return Err(wrong()),
    }))
}

impl UserData for BehaviorTreeHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("get", |lua, handle, name: LuaString| {
            let snapshot = current_callback(lua)?;
            let tree = handle.read(&snapshot)?;
            let (key, kind) = handle.key(tree, &name.to_str()?, "get")?;
            // Inside the tree's own Script Task or Script Check: the board
            // as the tree's walk has it.
            let walking = match &*snapshot.tree_board.borrow() {
                Some((id, board)) if *id == handle.id => Some(board[key].clone()),
                _ => None,
            };
            if let Some(value) = walking {
                return match value {
                    Some(value) => to_lua(lua, &snapshot, &value),
                    None => Ok(Value::Nil),
                };
            }
            let written = snapshot
                .writes
                .borrow()
                .blackboard
                .iter()
                .rev()
                .find(|write| write.component == handle.id && write.key == key)
                .map(|write| write.value.clone());
            let value = written.unwrap_or_else(|| match snapshot.blackboards.get(&handle.id) {
                Some(board) => board[key].clone(),
                // A tree that is not running reads its authored values.
                None => tree.blackboard[key].value.as_ref().and_then(|value| {
                    BoardValue::from_authored(value, kind, |id| {
                        snapshot.lookup.ids.get(id).copied()
                    })
                }),
            });
            match value {
                Some(value) => to_lua(lua, &snapshot, &value),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("set", |lua, handle, (name, value): (LuaString, Value)| {
            let snapshot = current_callback(lua)?;
            let tree = handle.read(&snapshot)?;
            let name = name.to_str()?;
            let (key, kind) = handle.key(tree, &name, "set")?;
            let value = from_lua(&snapshot, &name, kind, value)?;
            if let Some((id, board)) = &mut *snapshot.tree_board.borrow_mut() {
                if *id != handle.id {
                    return Err(mlua::Error::runtime(
                        "BehaviorTree:set: a Script Task or Script Check sets only its own tree",
                    ));
                }
                board[key] = value;
                return Ok(());
            }
            snapshot.writes.borrow_mut().blackboard.push(BoardWrite {
                component: handle.id.clone(),
                key,
                value,
            });
            snapshot.writes_dirty.set(true);
            Ok(())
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
                && matches!(component.kind, Component::BehaviorTree(_))
        })
        .map(|component| {
            lua.create_userdata(BehaviorTreeHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
