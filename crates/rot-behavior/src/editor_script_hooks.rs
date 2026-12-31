//! What an editor script declares to run when an asset is imported, and
//! before and after a build. Neither function is given the `editor` table.
//! The editor runs them only in a project a person allowed them for.
use mlua::Value;

/// The functions a file declares besides its command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditorScriptHooks {
    /// `import = function(asset) ... end`.
    pub import: bool,
    /// `build = { before = function(build) ... end }`.
    pub before_build: bool,
    /// `build = { after = function(build) ... end }`.
    pub after_build: bool,
}

impl EditorScriptHooks {
    pub fn any(self) -> bool {
        self != Self::default()
    }
}

/// Read a script module's `import` and `build` without calling them.
pub(crate) fn hooks(module: &mlua::Table) -> mlua::Result<EditorScriptHooks> {
    let import = match module.raw_get::<Value>("import")? {
        Value::Nil => false,
        Value::Function(_) => true,
        _ => {
            return Err(mlua::Error::runtime(
                "import needs a function such as function(asset) ... end",
            ))
        }
    };
    let mut hooks = EditorScriptHooks {
        import,
        ..Default::default()
    };
    let build = match module.raw_get::<Value>("build")? {
        Value::Nil => return Ok(hooks),
        Value::Table(build) => build,
        _ => return Err(build_shape()),
    };
    // A misspelled name would otherwise be a check that never runs.
    for pair in build.pairs::<Value, Value>() {
        let (name, value) = pair?;
        let Value::String(name) = &name else {
            return Err(build_shape());
        };
        let declared = match &*name.as_bytes() {
            b"before" => &mut hooks.before_build,
            b"after" => &mut hooks.after_build,
            _ => return Err(build_shape()),
        };
        if !matches!(value, Value::Function(_)) {
            return Err(build_shape());
        }
        *declared = true;
    }
    if !hooks.before_build && !hooks.after_build {
        return Err(build_shape());
    }
    Ok(hooks)
}

fn build_shape() -> mlua::Error {
    mlua::Error::runtime(
        "build needs a table with before = function(build) ... end, after = function(build) ... end, or both",
    )
}

#[cfg(test)]
#[path = "editor_script_hooks_tests.rs"]
mod tests;
