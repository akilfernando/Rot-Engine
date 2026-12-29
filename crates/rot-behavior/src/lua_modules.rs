//! Project-local Lua modules. The runtime only uses packaged source text.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use mlua::{Function, Lua, LuaString, Table, Value};
use rot_scene::component_scene::ScriptFile;

use super::lua_component::ComponentEngineCache;

#[derive(Clone, Default)]
pub(super) struct ProjectModules {
    pub(super) files: BTreeMap<String, ScriptFile>,
    values: BTreeMap<String, Value>,
    dependencies: BTreeMap<String, BTreeSet<String>>,
    loading: Vec<String>,
}

impl ProjectModules {
    pub(super) fn invalidated(&self, path: &str) -> BTreeSet<String> {
        let mut affected = BTreeSet::from([path.to_owned()]);
        loop {
            let parents: Vec<_> = self
                .dependencies
                .iter()
                .filter(|(_, deps)| !deps.is_disjoint(&affected))
                .map(|(parent, _)| parent.clone())
                .collect();
            let len = affected.len();
            affected.extend(parents);
            if len == affected.len() {
                return affected;
            }
        }
    }

    pub(super) fn invalidate(&mut self, affected: &BTreeSet<String>) {
        self.values.retain(|key, _| !affected.contains(key));
        self.dependencies.retain(|key, _| !affected.contains(key));
    }
}

/// The project file a script names in `require`.
pub(super) fn module_path(name: &str) -> mlua::Result<String> {
    if name.len() > 245
        || name.contains(['\\', '\0', ':'])
        || name.ends_with(".lua")
        || name
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == ".." || part.starts_with(".rot-"))
    {
        return Err(mlua::Error::runtime(format!(
            "invalid Lua module path {name:?}; use a path relative to Assets without .lua"
        )));
    }
    Ok(format!("Assets/{name}.lua"))
}

pub(super) fn install_require(
    lua: &Lua,
    environment: &Table,
    caller: &str,
    session: &Rc<RefCell<ProjectModules>>,
    sandbox: &Rc<ComponentEngineCache>,
) -> mlua::Result<()> {
    let caller = caller.to_owned();
    let session = Rc::downgrade(session);
    let sandbox = Rc::downgrade(sandbox);
    let require: Function = lua.create_function(move |lua, name: LuaString| {
        let name = name.to_str()?;
        let name = name.as_ref();
        let path = module_path(name)?;
        let Some((session, sandbox)) = session.upgrade().zip(sandbox.upgrade()) else {
            return Err(mlua::Error::runtime(
                "Lua module belongs to a stopped Play session",
            ));
        };
        let text = {
            let mut state = session.borrow_mut();
            state
                .dependencies
                .entry(caller.clone())
                .or_default()
                .insert(path.clone());
            if let Some(value) = state.values.get(&path) {
                return Ok(value.clone());
            }
            if state.loading.contains(&path) {
                let chain = state.loading.join(" -> ");
                return Err(mlua::Error::runtime(format!(
                    "Lua module cycle: {chain} -> {path}"
                )));
            }
            let text = state
                .files
                .get(&path)
                .ok_or_else(|| mlua::Error::runtime(format!("Lua module {path} was not found")))?
                .text
                .clone();
            state.loading.push(path.clone());
            text
        };
        let result = (|| {
            let env = sandbox.new_environment(lua)?;
            install_require(lua, &env, &path, &session, &sandbox)?;
            lua.load(&text)
                .set_name(format!("@{path}"))
                .set_mode(super::ChunkMode::Text)
                .set_environment(env)
                .eval::<Value>()
        })();
        let mut state = session.borrow_mut();
        state.loading.pop();
        let value = result?;
        let value = if value.is_nil() {
            Value::Boolean(true)
        } else {
            value
        };
        state.values.insert(path, value.clone());
        Ok(value)
    })?;
    environment.raw_set("require", require)
}
