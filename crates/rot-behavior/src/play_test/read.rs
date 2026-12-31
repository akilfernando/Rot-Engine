//! What a test reads of its game: objects, Game Variables and the scene. It
//! runs between two ticks, so every value is a committed one.
use std::rc::Rc;

use mlua::{FromLuaMulti, IntoLuaMulti, Lua, MetaMethod, MultiValue, Table, UserData, Value};
use mlua::{UserDataFields, UserDataMethods};
use rot_assets::runtime_fields::{RuntimeField, RUNTIME_FIELDS};
use rot_scene::game_variables::GameValue;
use rot_scene::StateValue;

use super::script::Shared;
use super::Game;
use crate::component_runtime::Reading;
use crate::editor_script::truncate;

/// Longest name shown back in a message.
const MAX_NAME_BYTES: usize = 128;
/// Most object IDs a message lists.
const MAX_LISTED: usize = 5;

/// Register `t:name(...)`; `call` gets what follows `t`.
pub(super) fn method<A: FromLuaMulti, R: IntoLuaMulti>(
    lua: &Lua,
    t: &Table,
    shared: &Rc<Shared>,
    name: &'static str,
    call: impl Fn(&Lua, &Rc<Shared>, A) -> mlua::Result<R> + 'static,
) -> mlua::Result<()> {
    let shared = Rc::clone(shared);
    t.raw_set(
        name,
        lua.create_function(move |lua, mut args: MultiValue| {
            shared.check_self(lua, &args.pop_front().unwrap_or(Value::Nil), name)?;
            call(lua, &shared, A::from_lua_multi(args, lua)?)
        })?,
    )
}

/// An object of the game, by ID, in the scene it was read in.
pub(super) struct TestObject {
    shared: Rc<Shared>,
    id: String,
    /// As it was called when the test read it, for messages.
    name: String,
    visit: u64,
}

impl PartialEq for TestObject {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.visit == other.visit
    }
}

impl TestObject {
    pub(super) fn describe(&self) -> String {
        format!("object {}", quoted(&self.name))
    }

    /// Read the game while the object is in it.
    fn read<T>(
        &self,
        lua: &Lua,
        read: impl FnOnce(&mut Game, &str) -> Result<T, String>,
    ) -> mlua::Result<T> {
        self.shared.game(lua, |game| {
            let name = quoted(&self.name);
            if game.visit != self.visit {
                return Err(format!(
                    "{name} was read before the game changed scenes; call t:object again"
                ));
            }
            if game.runtime.object_enabled(&self.id).is_none() {
                return Err(format!("{name} is no longer in the scene"));
            }
            read(game, &self.id)
        })
    }
}

const OBJECT_FIELDS: &str =
    "id, name, position, enabled, text, state(field), get(component, field)";

impl UserData for TestObject {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("id", |lua, object| {
            object.read(lua, |_, id| Ok(id.to_owned()))
        });
        fields.add_field_method_get("name", |lua, object| {
            object.read(lua, |game, id| {
                let objects = game.runtime.component_scene().map(|scene| &scene.objects);
                Ok(objects
                    .and_then(|objects| objects.iter().find(|object| object.id == id))
                    .map(|object| object.name.clone()))
            })
        });
        fields.add_field_method_get("position", |lua, object| {
            object.read(lua, |game, id| Ok(game.runtime.object_world_position(id)))
        });
        fields.add_field_method_get("enabled", |lua, object| {
            object.read(lua, |game, id| Ok(game.runtime.object_enabled(id)))
        });
        fields.add_field_method_get("text", |lua, object| {
            object.read(lua, |game, id| Ok(game.runtime.shown_text(id)))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("state", |lua, object, field: Value| {
            let field =
                object
                    .shared
                    .text(lua, &field, "object:state needs the name of a field")?;
            let value = object.read(lua, |game, id| state(game, id, &field))?;
            match value {
                StateValue::Number(value) => Ok(Value::Number(value)),
                StateValue::Bool(value) => Ok(Value::Boolean(value)),
                StateValue::Text(value) => lua.create_string(value).map(Value::String),
                StateValue::Vec3(value) => lua.create_sequence_from(value).map(Value::Table),
            }
        });
        methods.add_method("get", |lua, object, (component, field): (Value, Value)| {
            let needs =
                "object:get needs a component and a field, such as (\"Light\", \"intensity\")";
            let component = object.shared.text(lua, &component, needs)?;
            let field = object.shared.text(lua, &field, needs)?;
            let entry =
                entry(&component, &field).map_err(|message| object.shared.misuse(lua, message))?;
            let value = object.read(lua, |game, id| {
                game.engine
                    .read_component_field(&game.runtime, id, entry.lua_kind, entry.read)
                    .map_err(|error| error.message)
            })?;
            match value {
                None => Ok(Value::Nil),
                Some(Reading::Bool(value)) => Ok(Value::Boolean(value)),
                Some(Reading::Number(value)) => Ok(Value::Number(value)),
                Some(Reading::Text(value)) => lua.create_string(value).map(Value::String),
                Some(Reading::Numbers(value)) => lua.create_sequence_from(value).map(Value::Table),
            }
        });
        // Reached only for a name that is none of the above.
        methods.add_meta_method(
            MetaMethod::Index,
            |lua, object, key: Value| -> mlua::Result<()> {
                let key = truncate(key.to_string()?, MAX_NAME_BYTES);
                Err(object.shared.misuse(
                    lua,
                    format!("an object has no {key}; it has {OBJECT_FIELDS}"),
                ))
            },
        );
        methods.add_meta_method(
            MetaMethod::NewIndex,
            |lua, object, _: (Value, Value)| -> mlua::Result<()> {
                Err(object.shared.misuse(
                    lua,
                    "a test cannot change an object; it plays with input only",
                ))
            },
        );
        methods.add_meta_method(MetaMethod::Eq, |_, object, other: mlua::AnyUserData| {
            Ok(other.borrow::<Self>().is_ok_and(|other| *object == *other))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, object, ()| Ok(object.describe()));
    }
}

pub(super) fn quoted(text: &str) -> String {
    format!("{:?}", truncate(text.to_owned(), MAX_NAME_BYTES))
}

/// A field of the state of the scripts on an object.
fn state(game: &Game, id: &str, field: &str) -> Result<StateValue, String> {
    let authoring = game.runtime.authoring_snapshot();
    let report = game.runtime.state_report();
    let states: Vec<_> = report
        .iter()
        .filter(|(binding, _)| authoring.bindings[**binding].object_id() == Some(id))
        .map(|(_, fields)| fields)
        .collect();
    let mut found = states.iter().filter_map(|fields| fields.get(field));
    match (found.next(), found.next()) {
        (Some(value), None) => Ok(value.clone()),
        (Some(_), Some(_)) => Err(format!(
            "more than one script on this object has a state field {}",
            quoted(field)
        )),
        (None, _) => {
            let names: Vec<_> = states
                .iter()
                .flat_map(|fields| fields.keys().map(String::as_str))
                .collect();
            Err(if names.is_empty() {
                "no script on this object has state fields".to_owned()
            } else {
                format!(
                    "no state field {}; this object has {}",
                    quoted(field),
                    names.join(", ")
                )
            })
        }
    }
}

/// The readable field a test names: the component as the Inspector or Lua
/// names it, the field as Lua or the scene file does.
fn entry(component: &str, field: &str) -> Result<&'static RuntimeField, String> {
    let fields: Vec<_> = RUNTIME_FIELDS
        .iter()
        .filter(|entry| {
            [entry.lua_kind, entry.component_title, entry.component].contains(&component)
        })
        .collect();
    if fields.is_empty() {
        let mut names: Vec<_> = RUNTIME_FIELDS.iter().map(|entry| entry.lua_kind).collect();
        names.dedup();
        return Err(format!(
            "a test cannot read a component {}; it can read {}",
            quoted(component),
            names.join(", ")
        ));
    }
    let found = fields
        .iter()
        .find(|entry| entry.read == field || entry.field == field);
    found.copied().ok_or_else(|| {
        let names: Vec<_> = fields.iter().map(|entry| entry.read).collect();
        format!(
            "{component} has no field {} a test can read; it has {}",
            quoted(field),
            names.join(", ")
        )
    })
}

/// Add the reading calls to `t`.
pub(super) fn register(lua: &Lua, t: &Table, shared: &Rc<Shared>) -> mlua::Result<()> {
    method(lua, t, shared, "object", |lua, shared, name: Value| {
        let name = shared.text(lua, &name, "t:object needs the name of an object")?;
        let found = shared.game(lua, |game| {
            let ids = named(game, &name);
            if ids.len() > 1 {
                let listed: Vec<_> = ids.iter().take(MAX_LISTED).map(|id| quoted(id)).collect();
                let more = if ids.len() > MAX_LISTED { ", ..." } else { "" };
                return Err(format!(
                    "{} objects are named {}; pick one with t:object_by_id: {}{more}",
                    ids.len(),
                    quoted(&name),
                    listed.join(", ")
                ));
            }
            Ok(ids.first().map(|id| ((*id).to_owned(), game.visit)))
        })?;
        Ok(found.map(|(id, visit)| TestObject {
            shared: Rc::clone(shared),
            id,
            name,
            visit,
        }))
    })?;
    method(lua, t, shared, "object_by_id", |lua, shared, id: Value| {
        let id = shared.text(lua, &id, "t:object_by_id needs the ID of an object")?;
        shared.game(lua, |game| {
            let objects = game.runtime.component_scene().map(|scene| &scene.objects);
            let object = objects.and_then(|objects| objects.iter().find(|object| object.id == id));
            Ok(object.map(|object| TestObject {
                shared: Rc::clone(shared),
                id: id.clone(),
                name: object.name.clone(),
                visit: game.visit,
            }))
        })
    })?;
    method(lua, t, shared, "count", |lua, shared, name: Value| {
        let name = shared.text(lua, &name, "t:count needs the name of an object")?;
        shared.game(lua, |game| Ok(named(game, &name).len()))
    })?;
    method(lua, t, shared, "variable", |lua, shared, name: Value| {
        let name = shared.text(lua, &name, "t:variable needs the name of a Game Variable")?;
        let value = shared.game(lua, |game| {
            game.runtime.game_variable(&name).cloned().ok_or_else(|| {
                format!(
                    "Game Variable {} does not exist; add it in Project Settings › Game Variables",
                    quoted(&name)
                )
            })
        })?;
        match value {
            GameValue::Boolean(value) => Ok(Value::Boolean(value)),
            GameValue::Number(value) => Ok(Value::Number(value)),
            GameValue::Text(value) => lua.create_string(value).map(Value::String),
        }
    })?;
    method(lua, t, shared, "scene", |lua, shared, ()| {
        shared.game(lua, |game| Ok(game.runtime.scene_file().to_owned()))
    })
}

/// The IDs of the objects with this name, in scene order.
fn named<'a>(game: &'a Game, name: &str) -> Vec<&'a str> {
    let objects = game.runtime.component_scene().map(|scene| &scene.objects);
    objects
        .into_iter()
        .flatten()
        .filter(|object| object.name == name)
        .map(|object| object.id.as_str())
        .collect()
}
