//! The globals a Script environment holds, read from a real one, for the
//! Lua completion files and their coverage test.
use mlua::{Lua, Table, Value};

use crate::lua_component::ComponentEngineCache;

/// Each global of a fresh Script environment, sorted by name, with the
/// sorted member names of a library table (empty for a function).
pub fn sandbox_globals() -> mlua::Result<Vec<(String, Vec<String>)>> {
    let lua = Lua::new();
    let cache = ComponentEngineCache::new(&lua)?;
    let environment = cache.new_environment(&lua)?;
    let mut globals = Vec::new();
    for pair in environment.pairs::<String, Value>() {
        let (name, value) = pair?;
        let members = match value {
            Value::Table(table) => members(&table)?,
            _ => Vec::new(),
        };
        globals.push((name, members));
    }
    globals.sort();
    Ok(globals)
}

/// A library is a read-only proxy; its members are in the `__index` table.
fn members(table: &Table) -> mlua::Result<Vec<String>> {
    let backing = match table.metatable() {
        Some(meta) => meta.raw_get::<Table>("__index")?,
        None => table.clone(),
    };
    let mut names = Vec::new();
    for pair in backing.pairs::<String, Value>() {
        names.push(pair?.0);
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_sandbox_lists_its_libraries_and_their_members() {
        let globals = super::sandbox_globals().unwrap();
        let find = |name: &str| {
            globals
                .iter()
                .find(|(global, _)| global == name)
                .map(|(_, members)| members.clone())
                .unwrap_or_else(|| panic!("{name} missing from {globals:?}"))
        };
        assert_eq!(find("vec3").len(), crate::lua_vector::VEC3_FUNCTIONS.len());
        assert_eq!(
            find("euler").len(),
            crate::lua_vector::EULER_FUNCTIONS.len()
        );
        assert!(find("math").contains(&"sqrt".to_owned()));
        assert!(find("pairs").is_empty());
        assert!(!globals.iter().any(|(name, _)| name == "io" || name == "os"));
    }
}
